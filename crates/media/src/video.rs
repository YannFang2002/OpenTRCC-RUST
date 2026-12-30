use std::fs::{self, File};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use image::imageops;
use image::imageops::FilterType;
use opentrcc_core::BgraFrame;
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFMediaBuffer, IMFMediaType, IMFSample, IMFSourceReader, MF_MT_DEFAULT_STRIDE,
    MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READERF_ENDOFSTREAM, MF_VERSION, MFCreateAttributes,
    MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Video, MFSTARTUP_LITE, MFShutdown, MFStartup,
    MFVideoFormat_RGB32,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::core::PCWSTR;

use crate::{MediaError, SequenceMeta};

#[derive(Debug, Clone, Copy)]
pub struct VideoImportOptions {
    pub fps: u32,
    pub max_seconds: u32,
    pub max_width: u32,
    pub max_height: u32,
}

impl Default for VideoImportOptions {
    fn default() -> Self {
        Self {
            fps: 20,
            max_seconds: 30,
            max_width: 320,
            max_height: 240,
        }
    }
}

struct MediaFoundation;

impl MediaFoundation {
    fn start() -> Result<Self, MediaError> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .map_err(|e| MediaError::Decode(format!("初始化 COM 失败：{e}")))?;
        if let Err(e) = unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE) } {
            unsafe { CoUninitialize() };
            return Err(MediaError::Decode(format!("Media Foundation 初始化失败：{e}")));
        }
        Ok(Self)
    }
}

impl Drop for MediaFoundation {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

/// Decodes a video into a legacy-compatible JPEG frame sequence under
/// `<theme_directory>/assets/<name>.frames`.
pub fn import_video_sequence(
    video_path: &Path,
    theme_directory: &Path,
    options: VideoImportOptions,
) -> Result<PathBuf, MediaError> {
    if !video_path.is_file() {
        return Err(MediaError::Format(format!(
            "视频文件不存在：{}",
            video_path.display()
        )));
    }
    if options.fps == 0 || options.fps > 60 || options.max_seconds == 0 {
        return Err(MediaError::Format("视频导入的帧率或时长限制无效".into()));
    }
    if options.max_width == 0
        || options.max_height == 0
        || options.max_width > 1920
        || options.max_height > 1920
    {
        return Err(MediaError::Format("视频导入的目标尺寸无效".into()));
    }

    let name = sanitize_component(
        video_path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .filter(|stem| !stem.trim().is_empty())
            .unwrap_or("video"),
    );
    let assets = theme_directory.join("assets");
    fs::create_dir_all(&assets)?;
    let mut destination = assets.join(format!("{name}.frames"));
    let mut index = 1;
    while destination.exists() {
        index += 1;
        destination = assets.join(format!("{name}-{index}.frames"));
    }
    let temporary = tempfile::tempdir_in(&assets)?;
    extract_frames(&std::path::absolute(video_path)?, temporary.path(), options)?;
    fs::rename(temporary.path(), &destination)?;
    Ok(destination.join("meta.json"))
}

fn extract_frames(
    video_path: &Path,
    output_directory: &Path,
    options: VideoImportOptions,
) -> Result<(), MediaError> {
    let _mf = MediaFoundation::start()?;
    let wide: Vec<u16> = video_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let mut attributes: Option<IMFAttributes> = None;
    unsafe {
        MFCreateAttributes(&mut attributes, 2)
            .map_err(|error| MediaError::Decode(format!("创建视频读取属性失败：{error}")))?;
    }
    let attributes =
        attributes.ok_or_else(|| MediaError::Decode("Media Foundation 返回空属性对象".into()))?;
    unsafe {
        attributes
            .SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)
            .map_err(|error| MediaError::Decode(format!("启用视频色彩转换失败：{error}")))?;
    }
    let reader: IMFSourceReader = unsafe {
        MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), &attributes)
            .map_err(|error| MediaError::Decode(format!("打开视频失败：{error}")))?
    };

    let output_type: IMFMediaType = unsafe {
        MFCreateMediaType().map_err(|error| MediaError::Decode(format!("创建视频输出类型失败：{error}")))?
    };
    unsafe {
        output_type
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(|error| MediaError::Decode(format!("设置视频主类型失败：{error}")))?;
        output_type
            .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
            .map_err(|error| MediaError::Decode(format!("设置 RGB32 输出失败：{error}")))?;
        reader
            .SetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, None, &output_type)
            .map_err(|error| MediaError::Decode(format!("视频不支持 RGB32 解码：{error}")))?;
    }

    let current = unsafe {
        reader
            .GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32)
            .map_err(|error| MediaError::Decode(format!("读取视频输出类型失败：{error}")))?
    };
    let frame_size = unsafe {
        current
            .GetUINT64(&MF_MT_FRAME_SIZE)
            .map_err(|error| MediaError::Decode(format!("读取视频尺寸失败：{error}")))?
    };
    let source_width = (frame_size >> 32) as u32;
    let source_height = (frame_size & 0xFFFF_FFFF) as u32;
    if source_width == 0 || source_height == 0 || source_width > 16_384 || source_height > 16_384 {
        return Err(MediaError::Decode("视频尺寸无效或过大".into()));
    }
    let stride = unsafe {
        current
            .GetUINT32(&MF_MT_DEFAULT_STRIDE)
            .unwrap_or(source_width * 4)
    } as i32;
    let (target_width, target_height) =
        fit_size(source_width, source_height, options.max_width, options.max_height);

    let mut base_timestamp: Option<i64> = None;
    let mut written = 0u32;
    let max_duration = i64::from(options.max_seconds) * 10_000_000;
    loop {
        let mut actual_stream = 0u32;
        let mut flags = 0u32;
        let mut timestamp = 0i64;
        let mut sample: Option<IMFSample> = None;
        unsafe {
            reader
                .ReadSample(
                    MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                    0,
                    Some(&mut actual_stream),
                    Some(&mut flags),
                    Some(&mut timestamp),
                    Some(&mut sample),
                )
                .map_err(|error| MediaError::Decode(format!("读取视频帧失败：{error}")))?;
        }
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            break;
        }
        let Some(sample) = sample else {
            continue;
        };
        let base = *base_timestamp.get_or_insert(timestamp);
        let elapsed = timestamp.saturating_sub(base).max(0);
        if elapsed >= max_duration {
            break;
        }
        let index = (elapsed as u128 * u128::from(options.fps) / 10_000_000) as u32;
        if index < written {
            continue;
        }
        while written < index && written > 0 {
            fs::copy(
                output_directory.join(format!("frame-{:05}.jpg", written - 1)),
                output_directory.join(format!("frame-{written:05}.jpg")),
            )?;
            written += 1;
        }
        let bgra = read_sample_bgra(&sample, source_width, source_height, stride)?;
        let rgba = image::RgbaImage::from_raw(source_width, source_height, bgra.to_rgba())
            .ok_or_else(|| MediaError::Decode("视频帧缓冲区尺寸不匹配".into()))?;
        let resized = imageops::resize(&rgba, target_width, target_height, FilterType::Triangle);
        let rgb = image::DynamicImage::ImageRgba8(resized).to_rgb8();
        let frame_path = output_directory.join(format!("frame-{written:05}.jpg"));
        let file = File::create(&frame_path)?;
        let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(file, 85);
        encoder
            .encode_image(&rgb)
            .map_err(|error| MediaError::Decode(format!("写入视频帧失败：{error}")))?;
        written = written.saturating_add(1);
    }
    if written == 0 {
        return Err(MediaError::Decode(
            "视频没有产生任何帧，文件可能没有视频轨".into(),
        ));
    }
    let meta = SequenceMeta {
        fps: options.fps,
        width: target_width,
        height: target_height,
        count: written,
        source: video_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("video")
            .to_string(),
    };
    let json = serde_json::to_vec(&meta)
        .map_err(|error| MediaError::Format(format!("写入帧序列元数据失败：{error}")))?;
    fs::write(output_directory.join("meta.json"), json)?;
    Ok(())
}

fn read_sample_bgra(
    sample: &IMFSample,
    width: u32,
    height: u32,
    stride: i32,
) -> Result<BgraFrame, MediaError> {
    let buffer: IMFMediaBuffer = unsafe {
        sample
            .ConvertToContiguousBuffer()
            .map_err(|error| MediaError::Decode(format!("获取视频帧缓冲区失败：{error}")))?
    };
    let mut data = std::ptr::null_mut();
    let mut length = 0u32;
    unsafe {
        buffer
            .Lock(&mut data, None, Some(&mut length))
            .map_err(|error| MediaError::Decode(format!("锁定视频帧缓冲区失败：{error}")))?;
    }
    if data.is_null() {
        unsafe {
            let _ = buffer.Unlock();
        }
        return Err(MediaError::Decode("Media Foundation 返回空视频帧缓冲区".into()));
    }
    let row_bytes = width as usize * 4;
    let absolute_stride = stride.unsigned_abs() as usize;
    if absolute_stride < row_bytes {
        unsafe {
            let _ = buffer.Unlock();
        }
        return Err(MediaError::Decode(format!("视频行跨度无效：{stride}")));
    }
    let required = absolute_stride.saturating_mul(height as usize);
    if required > length as usize {
        unsafe {
            let _ = buffer.Unlock();
        }
        return Err(MediaError::Decode(format!(
            "视频帧缓冲区过短：需要 {required} 字节，实际 {length} 字节"
        )));
    }
    let mut pixels = vec![0u8; row_bytes * height as usize];
    unsafe {
        let base = data as *const u8;
        for row in 0..height as usize {
            let source_row = if stride < 0 {
                height as usize - 1 - row
            } else {
                row
            };
            let source = base.add(source_row * absolute_stride);
            let destination = pixels.as_mut_ptr().add(row * row_bytes);
            std::ptr::copy_nonoverlapping(source, destination, row_bytes);
        }
        let _ = buffer.Unlock();
    }
    BgraFrame::new(width, height)
        .map(|mut frame| {
            frame.pixels = pixels;
            frame
        })
        .ok_or_else(|| MediaError::Decode("无法分配视频帧".into()))
}

fn fit_size(width: u32, height: u32, max_width: u32, max_height: u32) -> (u32, u32) {
    let scale = (max_width as f64 / f64::from(width))
        .min(max_height as f64 / f64::from(height))
        .min(1.0);
    (
        (f64::from(width) * scale).round().max(2.0) as u32,
        (f64::from(height) * scale).round().max(2.0) as u32,
    )
}

fn sanitize_component(text: &str) -> String {
    let filtered: String = text
        .chars()
        .map(|character| {
            if r#"<>:"/\|?*"#.contains(character) || character.is_control() {
                '_'
            } else {
                character
            }
        })
        .collect();
    let trimmed = filtered.trim().trim_end_matches('.');
    if trimmed.is_empty() {
        "video".into()
    } else {
        trimmed.chars().take(80).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_size_preserves_aspect_ratio() {
        assert_eq!(fit_size(1920, 1080, 320, 240), (320, 180));
        assert_eq!(fit_size(100, 50, 320, 240), (100, 50));
    }

    #[test]
    fn sanitize_component_removes_path_characters() {
        assert_eq!(sanitize_component("a/b:c"), "a_b_c");
        assert_eq!(sanitize_component("..."), "video");
    }
}
