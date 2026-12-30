use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::Duration;

use opentrcc_core::{BackgroundFrameProvider, BgraFrame};
use serde::{Deserialize, Serialize};

use crate::MediaError;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct SequenceMeta {
    #[serde(alias = "fps")]
    pub fps: u32,
    #[serde(alias = "width")]
    pub width: u32,
    #[serde(alias = "height")]
    pub height: u32,
    #[serde(alias = "count")]
    pub count: u32,
    #[serde(default, alias = "source")]
    pub source: String,
}

pub struct JpegSequenceProvider {
    directory: PathBuf,
    meta: SequenceMeta,
    current: BgraFrame,
    current_index: Option<u32>,
    duplicates: HashMap<u32, u32>,
}

impl JpegSequenceProvider {
    pub fn open(meta_path: &Path) -> Result<Self, MediaError> {
        let file = File::open(meta_path)?;
        let meta: SequenceMeta = serde_json::from_reader(BufReader::new(file))
            .map_err(|error| MediaError::Format(format!("帧序列元数据无效：{error}")))?;
        if meta.fps == 0 || meta.count == 0 || meta.width == 0 || meta.height == 0 {
            return Err(MediaError::Format("帧序列的尺寸、帧率或帧数无效".into()));
        }
        if meta.width > 1920 || meta.height > 1920 {
            return Err(MediaError::Format("帧序列尺寸超过 1920 像素限制".into()));
        }
        let directory = meta_path
            .parent()
            .ok_or_else(|| MediaError::Format("meta.json 缺少父目录".into()))?
            .to_path_buf();
        let current = BgraFrame::new(meta.width, meta.height)
            .ok_or_else(|| MediaError::Format("无法分配帧序列缓冲区".into()))?;
        Ok(Self {
            directory,
            meta,
            current,
            current_index: None,
            duplicates: HashMap::new(),
        })
    }

    pub fn meta(&self) -> &SequenceMeta {
        &self.meta
    }

    fn frame_index(&self, elapsed: Duration) -> u32 {
        let frame = (elapsed.as_nanos() * u128::from(self.meta.fps)) / 1_000_000_000;
        (frame % u128::from(self.meta.count)) as u32
    }

    fn decode(&mut self, index: u32) -> bool {
        if let Some(previous) = self.duplicates.get(&index).copied() {
            return self.decode(previous);
        }
        let path = self.directory.join(format!("frame-{index:05}.jpg"));
        let Ok(decoded) = image::open(&path) else {
            return false;
        };
        if decoded.width() != self.meta.width || decoded.height() != self.meta.height {
            return false;
        }
        let mut pixels = decoded.into_rgba8().into_raw();
        for px in pixels.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
        let frame = BgraFrame {
            width: self.meta.width,
            height: self.meta.height,
            pixels,
        };
        // Legacy still stretches repeat one decoded frame. Remember duplicates so a
        // long sequence does not decode the same JPEG every display tick.
        if let Some(previous) = self.current_index
            && previous != index
            && frame.pixels == self.current.pixels
        {
            self.duplicates.insert(index, previous);
            return true;
        }
        self.current = frame;
        self.current_index = Some(index);
        true
    }
}

impl BackgroundFrameProvider for JpegSequenceProvider {
    fn frame(&mut self, elapsed: Duration) -> Option<&BgraFrame> {
        let mut index = self.frame_index(elapsed);
        if let Some(previous) = self.duplicates.get(&index).copied() {
            index = previous;
        }
        if self.current_index != Some(index) && !self.decode(index) && self.current_index.is_none() {
            return None;
        }
        Some(&self.current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn save_frame(path: &Path, rgb: [u8; 3]) {
        let image = image::RgbImage::from_pixel(4, 3, image::Rgb(rgb));
        image.save(path).unwrap();
    }

    #[test]
    fn opens_and_cycles_sequence_with_duplicate_detection() {
        let dir = tempfile::tempdir().unwrap();
        save_frame(&dir.path().join("frame-00000.jpg"), [255, 0, 0]);
        save_frame(&dir.path().join("frame-00001.jpg"), [255, 0, 0]);
        save_frame(&dir.path().join("frame-00002.jpg"), [0, 0, 255]);
        let meta = SequenceMeta {
            fps: 10,
            width: 4,
            height: 3,
            count: 3,
            source: "test.mp4".into(),
        };
        let meta_path = dir.path().join("meta.json");
        fs::write(&meta_path, serde_json::to_vec(&meta).unwrap()).unwrap();
        let mut provider = JpegSequenceProvider::open(&meta_path).unwrap();
        let first = provider.frame(Duration::ZERO).unwrap().clone();
        assert_eq!(first.width, 4);
        assert!(first.pixels[2] > first.pixels[0]);
        let second = provider.frame(Duration::from_millis(100)).unwrap().clone();
        assert!(second.pixels[2] > second.pixels[0]);
        let third = provider.frame(Duration::from_millis(200)).unwrap().clone();
        assert!(third.pixels[0] > third.pixels[2]);
        let looped = provider.frame(Duration::from_millis(300)).unwrap().clone();
        assert_eq!(looped.pixels, first.pixels);
    }

    #[test]
    fn reads_legacy_pascal_case_metadata() {
        let value = r#"{"Fps":20,"Width":320,"Height":180,"Count":400,"Source":"clip.mp4"}"#;
        let meta: SequenceMeta = serde_json::from_str(value).unwrap();
        assert_eq!(
            (meta.fps, meta.width, meta.height, meta.count),
            (20, 320, 180, 400)
        );
    }
}
