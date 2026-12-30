use crate::profile::{FlipMode, Rgb565ByteOrder};

const BAYER4: [u8; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];

const fn dither_delta(cell: usize, step: f64) -> i16 {
    let offset = (BAYER4[cell] as f64 + 0.5) / 16.0 - 0.5;
    (offset * step).round() as i16
}

pub fn pack(r: u8, g: u8, b: u8) -> u16 {
    ((r as u16 & 0xF8) << 8) | ((g as u16 & 0xFC) << 3) | ((b as u16) >> 3)
}

#[allow(clippy::too_many_arguments)] // Explicit input/output layout at the protocol boundary.
pub fn encode_bgra_oriented(
    pixels: &[u8],
    width: usize,
    height: usize,
    rotation: i32,
    flip: FlipMode,
    byte_order: Rgb565ByteOrder,
    output: &mut [u8],
    dither: bool,
) -> Result<(), String> {
    let count = width.checked_mul(height).ok_or("图片尺寸溢出")?;
    if pixels.len() / 4 < count {
        return Err("BGRA 像素缓冲区小于画布尺寸".into());
    }
    if output.len() / 2 < count {
        return Err("RGB565 输出缓冲区太小".into());
    }
    #[cfg(target_arch = "x86_64")]
    if (width, height, rotation, flip, byte_order, dither)
        == (320, 240, 90, FlipMode::None, Rgb565ByteOrder::LittleEndian, true)
    {
        pm53::encode(pixels, output);
        return Ok(());
    }
    let (dest_w, dest_h) = if matches!(rotation, 90 | 270) {
        (height, width)
    } else {
        (width, height)
    };
    for y in 0..height {
        for x in 0..width {
            let (mut dx, mut dy) = match rotation {
                0 => (x, y),
                90 => (height - 1 - y, x),
                180 => (width - 1 - x, height - 1 - y),
                270 => (y, width - 1 - x),
                _ => return Err("旋转角度必须是 0、90、180 或 270".into()),
            };
            if flip.horizontal() {
                dx = dest_w - 1 - dx;
            }
            if flip.vertical() {
                dy = dest_h - 1 - dy;
            }
            let source = (y * width + x) * 4;
            let b = pixels[source] as i32;
            let g = pixels[source + 1] as i32;
            let r = pixels[source + 2] as i32;
            let packed = if dither {
                let cell = (dy & 3) * 4 + (dx & 3);
                let r = (r + dither_delta(cell, 8.0) as i32).clamp(0, 255) as u8;
                let g = (g + dither_delta(cell, 4.0) as i32).clamp(0, 255) as u8;
                let b = (b + dither_delta(cell, 8.0) as i32).clamp(0, 255) as u8;
                pack(r, g, b)
            } else {
                pack(r as u8, g as u8, b as u8)
            };
            let target = (dy * dest_w + dx) * 2;
            let bytes = match byte_order {
                Rgb565ByteOrder::LittleEndian => packed.to_le_bytes(),
                Rgb565ByteOrder::BigEndian => packed.to_be_bytes(),
            };
            output[target..target + 2].copy_from_slice(&bytes);
        }
    }
    Ok(())
}

// The panel consumes 240-pixel rows. Convert and transpose 8x8 tiles so both
// reads and writes are contiguous. SSE2 is part of the x86-64 baseline.
#[cfg(target_arch = "x86_64")]
mod pm53 {
    use super::dither_delta;
    use std::arch::x86_64::*;

    // One horizontal group of 4 source pixels spans 4 panel rows. Each
    // column therefore needs its own vector of positive and negative deltas.
    const fn offsets(sign: i16) -> [[u8; 16]; 4] {
        let mut table = [[0; 16]; 4];
        let mut cell = 0;
        while cell < 16 {
            let rb = dither_delta(cell, 8.) * sign;
            let g = dither_delta(cell, 4.) * sign;
            let lane = cell / 4 * 4;
            let row = &mut table[cell % 4];
            if rb > 0 {
                row[lane] = rb as u8;
                row[lane + 2] = rb as u8;
            }
            if g > 0 {
                row[lane + 1] = g as u8;
            }
            cell += 1;
        }
        table
    }

    pub(super) fn encode(pixels: &[u8], output: &mut [u8]) {
        const ADD: [[u8; 16]; 4] = offsets(1);
        const SUB: [[u8; 16]; 4] = offsets(-1);
        assert!(pixels.len() >= 320 * 240 * 4 && output.len() >= 320 * 240 * 2);
        // SAFETY: unaligned loads/stores cover 4 BGRA or 8 RGB565 pixels.
        // Tiles exactly partition the buffers checked above. Source row
        // 239-(col+i) becomes panel column col+i, panel row is x+j.
        unsafe {
            for col in (0..240).step_by(8) {
                for x in (0..320).step_by(8) {
                    let row = |i: usize| {
                        let ptr = pixels.as_ptr().add(((239 - col - i) * 320 + x) * 4);
                        let plus = _mm_loadu_si128(ADD[i % 4].as_ptr().cast());
                        let minus = _mm_loadu_si128(SUB[i % 4].as_ptr().cast());
                        let four = |offset| {
                            let raw = _mm_loadu_si128(ptr.add(offset).cast());
                            let c = _mm_subs_epu8(_mm_adds_epu8(raw, plus), minus);
                            let r = _mm_and_si128(_mm_srli_epi32(c, 8), _mm_set1_epi32(0xf800));
                            let g = _mm_and_si128(_mm_srli_epi32(c, 5), _mm_set1_epi32(0x07e0));
                            let b = _mm_and_si128(_mm_srli_epi32(c, 3), _mm_set1_epi32(0x001f));
                            let rgb = _mm_or_si128(r, _mm_or_si128(g, b));
                            // Sign-extend before the signed saturating pack.
                            _mm_srai_epi32(_mm_slli_epi32(rgb, 16), 16)
                        };
                        _mm_packs_epi32(four(0), four(16))
                    };
                    let rows: [_; 8] = std::array::from_fn(row);
                    for half in 0..2 {
                        let pairs: [_; 4] = std::array::from_fn(|i| {
                            let (a, b) = (rows[2 * i], rows[2 * i + 1]);
                            if half == 0 {
                                _mm_unpacklo_epi16(a, b)
                            } else {
                                _mm_unpackhi_epi16(a, b)
                            }
                        });
                        for j in 0..2 {
                            let combine = |a, b| {
                                if j == 0 {
                                    _mm_unpacklo_epi32(a, b)
                                } else {
                                    _mm_unpackhi_epi32(a, b)
                                }
                            };
                            let a = combine(pairs[0], pairs[1]);
                            let b = combine(pairs[2], pairs[3]);
                            let dst = output.as_mut_ptr().add(((x + half * 4 + j * 2) * 240 + col) * 2);
                            _mm_storeu_si128(dst.cast(), _mm_unpacklo_epi64(a, b));
                            _mm_storeu_si128(dst.add(480).cast(), _mm_unpackhi_epi64(a, b));
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pm53_matches_scalar_at_every_coordinate_including_saturated_colors() {
        let mut pixels = vec![0u8; 320 * 240 * 4];
        for (i, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            pixel.copy_from_slice(&[i as u8, (i / 317) as u8, (i * 71 + i / 320) as u8, 255]);
        }
        let mut le = vec![0xa5; 320 * 240 * 2 + 2];
        let mut reference = vec![0; 320 * 240 * 2];
        for (order, out) in [
            (Rgb565ByteOrder::LittleEndian, &mut le[1..]),
            (Rgb565ByteOrder::BigEndian, &mut reference[..]),
        ] {
            encode_bgra_oriented(&pixels, 320, 240, 90, FlipMode::None, order, out, true).unwrap();
        }
        for (idx, (a, b)) in le[1..]
            .as_chunks::<2>()
            .0
            .iter()
            .zip(reference.as_chunks::<2>().0)
            .enumerate()
        {
            assert_eq!(*a, [b[1], b[0]], "panel pixel {idx}");
        }
        assert_eq!((le[0], le[le.len() - 1]), (0xa5, 0xa5));
    }

    #[test]
    fn packs_primary_colors() {
        assert_eq!(pack(255, 0, 0), 0xF800);
        assert_eq!(pack(0, 255, 0), 0x07E0);
        assert_eq!(pack(0, 0, 255), 0x001F);
    }

    #[test]
    fn rotates_clockwise_and_swaps_endianness() {
        // 2x1 BGRA: red at left, blue at right. Clockwise gives a 1x2 image.
        let pixels = [0, 0, 255, 255, 255, 0, 0, 255];
        let mut output = [0u8; 4];
        encode_bgra_oriented(
            &pixels,
            2,
            1,
            90,
            FlipMode::None,
            Rgb565ByteOrder::BigEndian,
            &mut output,
            false,
        )
        .unwrap();
        assert_eq!(&output[0..2], &[0xF8, 0x00]);
        assert_eq!(&output[2..4], &[0x00, 0x1F]);
    }
}
