use std::time::Duration;

/// A straight-alpha BGRA image shared by media decoders and the renderer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BgraFrame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl BgraFrame {
    pub fn new(width: u32, height: u32) -> Option<Self> {
        let len = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
        Some(Self {
            width,
            height,
            pixels: vec![0; len],
        })
    }

    pub fn from_rgba(width: u32, height: u32, rgba: &[u8]) -> Option<Self> {
        let len = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
        if rgba.len() < len {
            return None;
        }
        let mut pixels = vec![0; len];
        for (source, target) in rgba[..len]
            .as_chunks::<4>()
            .0
            .iter()
            .zip(pixels.as_chunks_mut::<4>().0)
        {
            target[0] = source[2];
            target[1] = source[1];
            target[2] = source[0];
            target[3] = source[3];
        }
        Some(Self {
            width,
            height,
            pixels,
        })
    }

    pub fn to_rgba(&self) -> Vec<u8> {
        let mut rgba = self.pixels.clone();
        for pixel in rgba.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        rgba
    }
}

/// Supplies time-addressed frames for animated backgrounds.
pub trait BackgroundFrameProvider: Send {
    fn frame(&mut self, elapsed: Duration) -> Option<&BgraFrame>;
}
