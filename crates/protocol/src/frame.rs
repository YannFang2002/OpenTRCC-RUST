use crate::profile::{DeviceProfile, FrameEncoding};
use crate::rgb565::encode_bgra_oriented;

pub const HEADER_SIZE: usize = 20;
pub const TARGET_CHUNK_SIZE: usize = 512;

pub fn round_up(value: usize, chunk_size: usize) -> usize {
    if chunk_size == 0 {
        return value;
    }
    value.div_ceil(chunk_size) * chunk_size
}

pub fn frame_header(
    line_width: usize,
    line_height: usize,
    encoding: FrameEncoding,
    payload_length: usize,
) -> [u8; HEADER_SIZE] {
    let mut header = [0u8; HEADER_SIZE];
    header[0..4].copy_from_slice(&[0xDA, 0xDB, 0xDC, 0xDD]);
    header[4] = 0x02;
    header[6] = if encoding == FrameEncoding::Rgb565 {
        0x01
    } else {
        0x00
    };
    header[8..10].copy_from_slice(&(line_width as u16).to_le_bytes());
    header[10..12].copy_from_slice(&(line_height as u16).to_le_bytes());
    header[12] = 0x02;
    header[16..20].copy_from_slice(&(payload_length as u32).to_le_bytes());
    header
}

pub fn assemble_frame(
    profile: &DeviceProfile,
    bgra: &[u8],
    width: usize,
    height: usize,
    target: &mut Vec<u8>,
) -> Result<usize, String> {
    profile.validate()?;
    if width != profile.canvas_width as usize || height != profile.canvas_height as usize {
        return Err(format!(
            "主题尺寸应为 {}×{}",
            profile.canvas_width, profile.canvas_height
        ));
    }
    if profile.encoding != FrameEncoding::Rgb565 {
        return Err("JPEG 设备尚未适配".into());
    }
    let payload = profile.payload_length();
    let unpadded = HEADER_SIZE + payload;
    let total = round_up(unpadded, profile.chunk_size.max(1) as usize);
    // The encoder overwrites the entire payload. Only the padding must be zeroed.
    target.resize(total, 0);
    target[..HEADER_SIZE].copy_from_slice(&frame_header(
        profile.line_width as usize,
        profile.line_height as usize,
        profile.encoding,
        payload,
    ));
    encode_bgra_oriented(
        bgra,
        width,
        height,
        profile.line_rotation,
        profile.flip,
        profile.byte_order,
        &mut target[HEADER_SIZE..unpadded],
        true,
    )?;
    target[unpadded..].fill(0);
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::DeviceCatalog;

    #[test]
    fn target_frame_matches_known_byte_layout() {
        let profile = DeviceCatalog::resolve(53, 0).unwrap();
        let mut frame = vec![0xFF; 154_112];
        assemble_frame(&profile, &vec![0; 320 * 240 * 4], 320, 240, &mut frame).unwrap();
        assert_eq!(frame.len(), 154_112);
        assert_eq!(&frame[..8], &[0xDA, 0xDB, 0xDC, 0xDD, 2, 0, 1, 0]);
        assert_eq!(&frame[8..12], &[240, 0, 64, 1]);
        assert_eq!(u32::from_le_bytes(frame[16..20].try_into().unwrap()), 153_600);
        assert!(frame[153_620..].iter().all(|b| *b == 0));
    }

    #[test]
    fn header_encodes_dimensions_and_payload() {
        let h = frame_header(240, 320, FrameEncoding::Rgb565, 153_600);
        assert_eq!(&h[8..12], &[240, 0, 0x40, 0x01]);
        assert_eq!(&h[16..20], &[0x00, 0x58, 0x02, 0x00]);
    }
}
