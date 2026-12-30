//! Media providers used by animated theme backgrounds.

mod gif;
mod sequence;
#[cfg(windows)]
mod video;

use std::path::{Path, PathBuf};

use opentrcc_core::BackgroundFrameProvider;
use thiserror::Error;

pub use sequence::{JpegSequenceProvider, SequenceMeta};
#[cfg(windows)]
pub use video::{VideoImportOptions, import_video_sequence};

#[derive(Debug, Error)]
pub enum MediaError {
    #[error("媒体文件读取失败：{0}")]
    Io(#[from] std::io::Error),
    #[error("媒体格式无效：{0}")]
    Format(String),
    #[error("视频解码失败：{0}")]
    Decode(String),
    #[error("当前平台不支持视频导入")]
    Unsupported,
}

/// Creates an animated provider for a theme background asset.
/// Static images return `Ok(None)` and are decoded by the renderer's image cache.
pub fn create_provider(
    asset: &Path,
    base_directory: &Path,
) -> Result<Option<Box<dyn BackgroundFrameProvider>>, MediaError> {
    let path = if asset.is_absolute() {
        asset.to_path_buf()
    } else {
        base_directory.join(asset)
    };
    if !path.is_file() {
        return Ok(None);
    }
    let is_sequence = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("meta.json"))
        && path
            .parent()
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.to_ascii_lowercase().ends_with(".frames"));
    if is_sequence {
        return Ok(Some(Box::new(JpegSequenceProvider::open(&path)?)));
    }
    if path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gif"))
    {
        return Ok(Some(Box::new(gif::GifFrameProvider::open(&path)?)));
    }
    Ok(None)
}

pub fn is_video(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|ext| ext.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("mp4" | "mkv" | "mov" | "avi" | "wmv" | "webm" | "m4v")
    )
}

/// The canonical metadata path inside an extracted JPEG sequence directory.
pub fn sequence_meta_path(directory: &Path) -> PathBuf {
    directory.join("meta.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_video_extensions_case_insensitively() {
        assert!(is_video(Path::new("clip.MP4")));
        assert!(is_video(Path::new("clip.webm")));
        assert!(!is_video(Path::new("clip.jpg")));
    }

    #[test]
    fn missing_asset_has_no_provider() {
        assert!(
            create_provider(Path::new("missing.gif"), Path::new("."))
                .unwrap()
                .is_none()
        );
    }
}
