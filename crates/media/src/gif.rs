//! One running GIF decoder and a composited canvas. Memory does not scale
//! with the number of decoded frames. Only the delay table grows with length.
use crate::MediaError;
use ::gif::{ColorOutput, DecodeOptions, Decoder, DisposalMethod};
use opentrcc_core::{BackgroundFrameProvider, BgraFrame};
use std::{
    fs::File,
    path::{Path, PathBuf},
    time::Duration,
};

struct Disposal {
    area: [usize; 4],
    restore: Option<Vec<u8>>,
}
pub struct GifFrameProvider {
    path: PathBuf,
    decoder: Decoder<File>,
    ends: Vec<u64>,
    canvas: BgraFrame,
    scaled: Option<BgraFrame>,
    next: usize,
    dispose: Option<Disposal>,
}
fn decoder(path: &Path, metadata: bool) -> Result<Decoder<File>, MediaError> {
    let mut config = DecodeOptions::new();
    config.check_frame_consistency(true);
    config.set_color_output(ColorOutput::RGBA);
    config.skip_frame_decoding(metadata);
    config
        .read_info(File::open(path)?)
        .map_err(|e| MediaError::Format(format!("GIF 无法解码 · {e}")))
}
impl GifFrameProvider {
    pub fn open(path: &Path) -> Result<Self, MediaError> {
        let mut meta = decoder(path, true)?;
        let (w, h) = (meta.width() as u32, meta.height() as u32);
        if w == 0 || h == 0 || w * h > 16_777_216 {
            return Err(MediaError::Format("GIF 尺寸无效或过大".into()));
        }
        let mut ends = vec![];
        let mut time = 0u64;
        while let Some(frame) = meta
            .read_next_frame()
            .map_err(|e| MediaError::Format(e.to_string()))?
        {
            if ends.len() >= 250_000 {
                return Err(MediaError::Format("GIF 时间轴过长".into()));
            }
            time += u64::from(frame.delay.max(2)) * 10;
            ends.push(time);
        }
        if ends.is_empty() {
            return Err(MediaError::Format("GIF 没有可用帧".into()));
        }
        drop(meta);
        let (sw, sh) = scaled_size(w, h, 640, 480);
        let mut provider = Self {
            path: path.into(),
            decoder: decoder(path, false)?,
            ends,
            canvas: BgraFrame::new(w, h).unwrap(),
            scaled: if sw == w && sh == h {
                None
            } else {
                BgraFrame::new(sw, sh)
            },
            next: 0,
            dispose: None,
        };
        if provider.frame(Duration::ZERO).is_none() {
            return Err(MediaError::Format("GIF 第一帧损坏".into()));
        }
        Ok(provider)
    }
    fn advance(&mut self) -> Option<()> {
        let stride = self.canvas.width as usize * 4;
        let frame = self.decoder.read_next_frame().ok()??;
        let x = frame.left as usize * 4;
        let y = frame.top as usize;
        let w = frame.width as usize * 4;
        let h = frame.height as usize;
        if w == 0
            || h == 0
            || x + w > stride
            || y + h > self.canvas.height as usize
            || frame.buffer.len() != w * h
        {
            return None;
        }
        let canvas = &mut self.canvas.pixels;
        if let Some(Disposal {
            area: [left, top, width, height],
            restore,
        }) = self.dispose.take()
        {
            for line in 0..height {
                let dst = (top + line) * stride + left;
                let row = &mut canvas[dst..dst + width];
                if let Some(px) = &restore {
                    row.copy_from_slice(&px[line * width..(line + 1) * width]);
                } else {
                    row.fill(0);
                }
            }
        }
        let mut restore = (frame.dispose == DisposalMethod::Previous).then(|| Vec::with_capacity(w * h));
        for (line, source) in frame.buffer.chunks_exact(w).enumerate() {
            let dst = (y + line) * stride + x;
            let row = &mut canvas[dst..dst + w];
            if let Some(px) = restore.as_mut() {
                px.extend_from_slice(row);
            }
            for (&[r, g, b, a], target) in source.as_chunks::<4>().0.iter().zip(row.as_chunks_mut::<4>().0) {
                if a != 0 {
                    *target = [b, g, r, a];
                }
            }
        }
        if matches!(
            frame.dispose,
            DisposalMethod::Previous | DisposalMethod::Background
        ) {
            self.dispose = Some(Disposal {
                area: [x, y, w, h],
                restore,
            });
        }
        self.next += 1;
        Some(())
    }
}
impl BackgroundFrameProvider for GifFrameProvider {
    fn frame(&mut self, elapsed: Duration) -> Option<&BgraFrame> {
        let pos = elapsed.as_millis() as u64 % self.ends.last()?;
        let target = self.ends.partition_point(|end| *end <= pos);
        if self.next > target + 1 {
            self.decoder = decoder(&self.path, false).ok()?;
            self.canvas.pixels.fill(0);
            self.next = 0;
            self.dispose = None;
        }
        if self.next <= target {
            while self.next <= target {
                self.advance()?;
            }
            if let Some(scaled) = self.scaled.as_mut() {
                let src = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(
                    self.canvas.width,
                    self.canvas.height,
                    self.canvas.pixels.as_slice(),
                )?;
                scaled.pixels = image::imageops::resize(
                    &src,
                    scaled.width,
                    scaled.height,
                    image::imageops::FilterType::Triangle,
                )
                .into_raw();
            }
        }
        Some(self.scaled.as_ref().unwrap_or(&self.canvas))
    }
}

fn scaled_size(width: u32, height: u32, max_width: u32, max_height: u32) -> (u32, u32) {
    let scale = (max_width as f64 / f64::from(width))
        .min(max_height as f64 / f64::from(height))
        .min(1.0);
    (
        (f64::from(width) * scale).round().max(1.0) as u32,
        (f64::from(height) * scale).round().max(1.0) as u32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_frames_restore_previous_and_wrap() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.gif");
        {
            let mut out = ::gif::Encoder::new(
                File::create(&path).unwrap(),
                2,
                1,
                &[255, 0, 0, 0, 255, 0, 0, 0, 255],
            )
            .unwrap();
            for (left, idx, dispose) in [
                (0, 0, DisposalMethod::Keep),
                (0, 1, DisposalMethod::Previous),
                (1, 2, DisposalMethod::Background),
                (0, 1, DisposalMethod::Keep),
            ] {
                out.write_frame(&::gif::Frame {
                    left,
                    width: 1,
                    height: 1,
                    delay: 5,
                    dispose,
                    buffer: vec![idx].into(),
                    ..Default::default()
                })
                .unwrap();
            }
        }
        let mut gif = GifFrameProvider::open(&path).unwrap();
        let mut read = |ms| gif.frame(Duration::from_millis(ms)).unwrap().pixels.clone();
        let red = read(0);
        assert_eq!(red, [0, 0, 255, 255, 0, 0, 0, 0]);
        assert_eq!(read(50), [0, 255, 0, 255, 0, 0, 0, 0]);
        assert_eq!(read(100), [0, 0, 255, 255, 255, 0, 0, 255]);
        assert_eq!(read(150), [0, 255, 0, 255, 0, 0, 0, 0]);
        assert_eq!(read(200), red);
    }
    #[test]
    fn scaled_size_preserves_aspect_ratio() {
        assert_eq!(scaled_size(1280, 720, 640, 480), (640, 360));
        assert_eq!(scaled_size(100, 50, 640, 480), (100, 50));
    }
}
