use std::collections::HashMap;
use std::path::{Path, PathBuf};

use ab_glyph::{Font, FontArc, PxScale, ScaleFont, point};
use opentrcc_core::FontSpec;
use tiny_skia::{Color, Pixmap};

#[derive(Default)]
pub struct FontCache {
    fonts: HashMap<String, Option<FontArc>>,
}

impl FontCache {
    #[allow(clippy::too_many_arguments)]
    pub fn draw_text(
        &mut self,
        pixmap: &mut Pixmap,
        text: &str,
        spec: &FontSpec,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        align: &str,
        vertical_align: &str,
        shadow: bool,
        color: Color,
    ) {
        let size = spec.size.clamp(4.0, 512.0) as f32;
        let letter_spacing = spec.letter_spacing as f32;
        let primary = self.font_for(&spec.family, spec.weight);
        let Some(primary) = primary else { return };
        // Theme text size is the font's em in pixels. ab_glyph scales the
        // ascender-to-descender height instead, which is usually greater.
        let scale = em_scale(&primary, size);
        let fallback = if text
            .chars()
            .any(|ch| !ch.is_whitespace() && primary.glyph_id(ch).0 == 0)
        {
            self.font_for("Microsoft YaHei", 400)
        } else {
            None
        };

        let primary_scaled = primary.as_scaled(scale);
        let ascent = primary_scaled.ascent();
        let descent = primary_scaled.descent();
        let line_height = ascent - descent;
        let baseline = match vertical_align.to_ascii_lowercase().as_str() {
            "middle" => y + (height - line_height) / 2.0 + ascent,
            "bottom" => y + height - descent,
            _ => y + ascent,
        };

        let mut width_sum = 0.0;
        for ch in text.chars() {
            width_sum += self.advance(&primary, fallback.as_ref(), size, ch) + letter_spacing;
        }
        if !text.is_empty() {
            width_sum -= letter_spacing;
        }
        let mut cursor = match align.to_ascii_lowercase().as_str() {
            "center" => x + (width - width_sum) / 2.0,
            "right" => x + width - width_sum,
            _ => x,
        };

        for ch in text.chars() {
            let font = self.pick_font(&primary, fallback.as_ref(), ch);
            let Some(font) = font else {
                cursor += size * 0.5 + letter_spacing;
                continue;
            };
            let scale = em_scale(font, size);
            let advance = font.as_scaled(scale).h_advance(font.glyph_id(ch));
            let glyph = font
                .glyph_id(ch)
                .with_scale_and_position(scale, point(cursor, baseline));
            if let Some(outlined) = font.outline_glyph(glyph) {
                if shadow {
                    draw_outlined(
                        pixmap,
                        &outlined,
                        Color::from_rgba8(0, 0, 0, (color.alpha() * 178.5) as u8),
                        2,
                        2,
                    );
                }
                draw_outlined(pixmap, &outlined, color, 0, 0);
            }
            cursor += advance + letter_spacing;
        }
    }

    fn advance(&self, primary: &FontArc, fallback: Option<&FontArc>, size: f32, ch: char) -> f32 {
        self.pick_font(primary, fallback, ch)
            .map(|font| font.as_scaled(em_scale(font, size)).h_advance(font.glyph_id(ch)))
            .unwrap_or(0.0)
    }

    fn pick_font<'a>(
        &self,
        primary: &'a FontArc,
        fallback: Option<&'a FontArc>,
        ch: char,
    ) -> Option<&'a FontArc> {
        if ch.is_whitespace() {
            return Some(primary);
        }
        if primary.glyph_id(ch).0 != 0 {
            return Some(primary);
        }
        fallback.filter(|font| font.glyph_id(ch).0 != 0).or(Some(primary))
    }

    fn font_for(&mut self, family: &str, weight: u32) -> Option<FontArc> {
        let bucket = match weight {
            700.. => 700,
            600.. => 600,
            _ => 400,
        };
        let key = format!("{}|{}", family.to_ascii_lowercase(), bucket);
        if let Some(font) = self.fonts.get(&key) {
            return font.clone();
        }
        let font = load_font(family, bucket);
        if self.fonts.len() >= 32 {
            self.fonts.clear();
        }
        self.fonts.insert(key, font.clone());
        font
    }
}

fn em_scale(font: &FontArc, size: f32) -> PxScale {
    let ratio = font
        .units_per_em()
        .filter(|em| *em > 0.)
        .map_or(1., |em| font.height_unscaled() / em);
    PxScale::from(size * ratio)
}

fn draw_outlined(pixmap: &mut Pixmap, outlined: &ab_glyph::OutlinedGlyph, color: Color, dx: i32, dy: i32) {
    let bounds = outlined.px_bounds();
    let origin_x = bounds.min.x.round() as i32 + dx;
    let origin_y = bounds.min.y.round() as i32 + dy;
    let width = pixmap.width() as i32;
    let height = pixmap.height() as i32;
    let pixels = pixmap.data_mut();
    let sr = color.red() * color.alpha();
    let sg = color.green() * color.alpha();
    let sb = color.blue() * color.alpha();
    let sa = color.alpha();
    outlined.draw(|gx, gy, coverage| {
        let px = origin_x + gx as i32;
        let py = origin_y + gy as i32;
        if px < 0 || py < 0 || px >= width || py >= height || coverage <= 0.0 {
            return;
        }
        let index = ((py * width + px) * 4) as usize;
        let src_a = (sa * coverage.clamp(0.0, 1.0)).clamp(0.0, 1.0);
        let src_r = sr * coverage.clamp(0.0, 1.0);
        let src_g = sg * coverage.clamp(0.0, 1.0);
        let src_b = sb * coverage.clamp(0.0, 1.0);
        let dst_a = pixels[index + 3] as f32 / 255.0;
        let out_a = src_a + dst_a * (1.0 - src_a);
        if out_a <= f32::EPSILON {
            return;
        }
        let blend = |src: f32, dst: u8| -> u8 {
            let dst = dst as f32 / 255.0;
            // tiny-skia owns premultiplied pixels until pixmap_to_bgra.
            ((src + dst * (1.0 - src_a)).clamp(0.0, 1.0) * 255.0).round() as u8
        };
        pixels[index] = blend(src_r, pixels[index]);
        pixels[index + 1] = blend(src_g, pixels[index + 1]);
        pixels[index + 2] = blend(src_b, pixels[index + 2]);
        pixels[index + 3] = (out_a * 255.0).round() as u8;
    });
}

fn load_font(family: &str, weight: u32) -> Option<FontArc> {
    let fonts = windows_fonts_directory();
    let lower = family.to_ascii_lowercase();
    let mut candidates: Vec<PathBuf> = Vec::new();
    let bold = weight >= 600;
    match lower.as_str() {
        "segoe ui" => candidates.push(fonts.join(match weight {
            700.. => "segoeuib.ttf",
            600.. => "seguisb.ttf",
            _ => "segoeui.ttf",
        })),
        "consolas" => candidates.push(fonts.join(if bold { "consolab.ttf" } else { "consola.ttf" })),
        "arial" => candidates.push(fonts.join(if bold { "arialbd.ttf" } else { "arial.ttf" })),
        "bahnschrift" => candidates.push(fonts.join("bahnschrift.ttf")),
        "microsoft yahei" | "microsoft yahei ui" | "微软雅黑" => {
            candidates.push(fonts.join(if bold { "msyhbd.ttc" } else { "msyh.ttc" }))
        }
        "simhei" | "黑体" => candidates.push(fonts.join("simhei.ttf")),
        "segoe ui symbol" => candidates.push(fonts.join("seguisym.ttf")),
        _ => {
            let simple = family.trim().replace(' ', "");
            if !simple.is_empty()
                && simple
                    .chars()
                    .all(|ch| ch.is_alphanumeric() || matches!(ch, '-' | '_'))
            {
                candidates.push(fonts.join(format!("{simple}.ttf")));
                if bold {
                    candidates.push(fonts.join(format!("{simple}b.ttf")));
                    candidates.push(fonts.join(format!("{simple}bd.ttf")));
                }
            }
        }
    }
    if bold {
        candidates.push(fonts.join("segoeuib.ttf"));
    }
    candidates.push(fonts.join("segoeui.ttf"));
    candidates.push(fonts.join("arial.ttf"));
    candidates.push(fonts.join("msyh.ttc"));
    candidates.extend([
        PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),
        PathBuf::from("/usr/share/fonts/truetype/liberation2/LiberationSans-Regular.ttf"),
    ]);
    for path in candidates {
        if let Some(bytes) = path
            .file_name()
            .and_then(|p| p.to_str())
            .and_then(opentrcc_core::fonts::system_face)
            && let Ok(font) = FontArc::try_from_slice(bytes)
        {
            return Some(font);
        }
        if let Ok(bytes) = std::fs::read(&path)
            && let Ok(font) = FontArc::try_from_vec(bytes)
        {
            return Some(font);
        }
    }
    None
}

fn windows_fonts_directory() -> PathBuf {
    std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\Windows"))
        .join("Fonts")
}

#[allow(dead_code)]
fn font_exists(path: &Path) -> bool {
    path.is_file()
}
