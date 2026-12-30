use std::time::Duration;

use opentrcc_core::Background;
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Point, RadialGradient,
    Rect, SpreadMode, Stroke, Transform,
};

/// Draws a built-in procedural background preset.
pub fn draw_procedural(pixmap: &mut Pixmap, background: &Background, elapsed: Duration) {
    let width = pixmap.width() as f32;
    let height = pixmap.height() as f32;
    let speed = if background.speed.is_finite() && background.speed > 0.0 {
        background.speed as f32
    } else {
        1.0
    };
    let t = elapsed.as_secs_f32() * speed;
    let colors: Vec<Color> = if background.colors.is_empty() {
        vec![
            Color::from_rgba8(11, 16, 32, 255),
            Color::from_rgba8(45, 212, 191, 255),
        ]
    } else {
        background.colors.iter().map(|value| parse_color(value)).collect()
    };
    pixmap.fill(colors[0]);
    match background.preset.to_ascii_lowercase().as_str() {
        "waves" => draw_waves(pixmap, &colors, t, width, height),
        "particles" => draw_particles(pixmap, &colors, t, width, height),
        "stars" => draw_stars(pixmap, &colors, t, width, height),
        "grid" => draw_grid(pixmap, &colors, t, width, height),
        "plasma" => draw_plasma(pixmap, &colors, t, width, height),
        "rain" => draw_rain(pixmap, &colors, t, width, height),
        "ronin" => draw_figure(pixmap, &colors, t, width, height, false),
        "sprinter" => draw_figure(pixmap, &colors, t, width, height, true),
        _ if colors[0].is_opaque() => {
            draw_additive_aurora(pixmap, &colors, t, background.dim);
            return;
        }
        _ => draw_aurora(pixmap, &colors, t, width, height),
    }
    if background.dim > 0.0 {
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(
            0,
            0,
            0,
            (background.dim.clamp(0.0, 1.0) * 255.0).round() as u8,
        ));
        if let Some(rect) = Rect::from_xywh(0.0, 0.0, width, height) {
            pixmap.fill_rect(rect, &paint, Transform::identity(), None);
        }
    }
}

// The reference preset uses additive light, not source-over. Fuse the three
// gradients and the black dim layer into one pass on an opaque canvas.
fn draw_additive_aurora(pixmap: &mut Pixmap, colors: &[Color], t: f32, dim: f64) {
    let width = pixmap.width() as f32;
    let height = pixmap.height() as f32;
    let bands: [_; 3] = std::array::from_fn(|index| {
        let b = index as f32;
        let x = width * (0.5 + 0.32 * (t * 0.35 + b * 2.1).sin()) - 0.5;
        let y = height * (0.4 + 0.22 * (t * 0.27 + b * 1.7).cos()) - 0.5;
        let radius = width * (0.45 + 0.1 * (t * 0.2 + b).sin());
        (x, y, radius.recip(), colors[index % colors.len()])
    });
    let base = colors[0];
    let gain = (1. - dim.clamp(0., 1.)) as f32;
    for (y, row) in pixmap.data_mut().chunks_exact_mut(width as usize * 4).enumerate() {
        let radial = bands.map(|(cx, cy, inv, _)| {
            let dy = y as f32 - cy;
            (cx, dy * dy, inv)
        });
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let [a, b, c] = radial.map(|(cx, y2, inv)| {
                let dx = x as f32 - cx;
                (1. - (dx * dx + y2).sqrt() * inv).max(0.) * 150.
            });
            let channel = |get: fn(&Color) -> f32| {
                let sum =
                    get(&base) * 255. + a * get(&bands[0].3) + b * get(&bands[1].3) + c * get(&bands[2].3);
                (sum.min(255.) * gain + 0.5) as u8
            };
            *pixel = [
                channel(Color::red),
                channel(Color::green),
                channel(Color::blue),
                255,
            ];
        }
    }
}

fn draw_aurora(pixmap: &mut Pixmap, colors: &[Color], t: f32, width: f32, height: f32) {
    let full = Rect::from_xywh(0.0, 0.0, width, height).unwrap();
    for band in 0..3 {
        let color = colors[band % colors.len()];
        let cx = width * (0.5 + 0.32 * (t * 0.35 + band as f32 * 2.1).sin());
        let cy = height * (0.4 + 0.22 * (t * 0.27 + band as f32 * 1.7).cos());
        let radius = width * (0.45 + 0.1 * (t * 0.2 + band as f32).sin());
        let transparent = Color::from_rgba(color.red(), color.green(), color.blue(), 0.0).unwrap();
        let solid = Color::from_rgba(color.red(), color.green(), color.blue(), 0.62).unwrap();
        if let Some(shader) = RadialGradient::new(
            Point::from_xy(cx, cy),
            Point::from_xy(cx, cy),
            radius,
            vec![GradientStop::new(0.0, solid), GradientStop::new(1.0, transparent)],
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            let paint = Paint {
                shader,
                ..Default::default()
            };
            pixmap.fill_rect(full, &paint, Transform::identity(), None);
        }
    }
}

fn draw_waves(pixmap: &mut Pixmap, colors: &[Color], t: f32, width: f32, height: f32) {
    for line in 0..4 {
        let color = colors[line % colors.len()];
        let center = height * (0.62 + 0.07 * line as f32);
        let amplitude = height * 0.07;
        let mut builder = PathBuilder::new();
        let mut x = 0.0;
        while x <= width {
            let phase = x / width * std::f32::consts::PI * 2.2 + t * (0.8 + line as f32 * 0.15) + line as f32;
            let y = center + phase.sin() * amplitude + (phase * 1.7).sin() * amplitude * 0.35;
            if x == 0.0 {
                builder.move_to(x, y);
            } else {
                builder.line_to(x, y);
            }
            x += 4.0;
        }
        if let Some(path) = builder.finish() {
            let stroke = Stroke {
                width: 2.0,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            let mut paint = Paint::default();
            paint
                .set_color(Color::from_rgba(color.red(), color.green(), color.blue(), 0.78).unwrap_or(color));
            pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }
}

fn draw_particles(pixmap: &mut Pixmap, colors: &[Color], t: f32, width: f32, height: f32) {
    for index in 0..80u32 {
        let seed = hash(index);
        let base_x = (seed & 0xFFFF) as f32 / 65535.0;
        let base_y = ((seed >> 16) & 0xFFFF) as f32 / 65535.0;
        let x = (base_x + t * (0.01 + (seed % 7) as f32 * 0.003)).fract() * width;
        let y = (base_y - t * (0.02 + (seed % 5) as f32 * 0.004)).rem_euclid(1.0) * height;
        let radius = 0.7 + (seed % 4) as f32 * 0.45;
        let color = colors[(seed as usize + 1) % colors.len()];
        if let Some(circle) = tiny_skia::PathBuilder::from_circle(x, y, radius) {
            let mut paint = Paint::default();
            paint
                .set_color(Color::from_rgba(color.red(), color.green(), color.blue(), 0.75).unwrap_or(color));
            pixmap.fill_path(&circle, &paint, FillRule::Winding, Transform::identity(), None);
        }
    }
}

fn draw_stars(pixmap: &mut Pixmap, colors: &[Color], t: f32, width: f32, height: f32) {
    for index in 0..120u32 {
        let seed = hash(index + 1000);
        let x = (seed & 0xFFFF) as f32 / 65535.0 * width;
        let y = ((seed >> 16) & 0xFFFF) as f32 / 65535.0 * height;
        let twinkle = 0.35 + 0.65 * ((t * 1.5 + index as f32 * 0.7).sin() * 0.5 + 0.5);
        let radius = 0.5 + (seed % 3) as f32 * 0.4;
        let color = colors[(seed as usize) % colors.len()];
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba(color.red(), color.green(), color.blue(), twinkle).unwrap_or(color));
        if let Some(rect) = Rect::from_xywh(x, y, radius, radius) {
            let path = PathBuilder::from_rect(rect);
            pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
        }
    }
    // A slow shooting star adds a second time-varying element.
    let sx = (t * 70.0).rem_euclid(width + 80.0) - 40.0;
    let sy = height * 0.25 + (t * 0.4).sin() * 12.0;
    if let Some(path) = line_path(sx, sy, sx + 26.0, sy - 10.0) {
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(255, 255, 255, 170));
        let stroke = Stroke {
            width: 1.4,
            line_cap: LineCap::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

fn draw_grid(pixmap: &mut Pixmap, colors: &[Color], t: f32, width: f32, height: f32) {
    let accent = colors[colors.len() - 1];
    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba(accent.red(), accent.green(), accent.blue(), 0.28).unwrap_or(accent));
    let stroke = Stroke {
        width: 1.0,
        ..Stroke::default()
    };
    let offset = (t * 18.0).rem_euclid(24.0);
    let mut x = -24.0 + offset;
    while x < width + 24.0 {
        if let Some(path) = line_path(x, 0.0, x, height) {
            pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
        x += 24.0;
    }
    let horizon = height * 0.48;
    let mut y = horizon;
    let mut gap = 8.0;
    while y < height {
        if let Some(path) = line_path(0.0, y, width, y) {
            pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
        y += gap;
        gap *= 1.18;
    }
    // Horizon glow.
    if let Some(path) = line_path(0.0, horizon, width, horizon) {
        let mut glow = Paint::default();
        glow.set_color(Color::from_rgba(accent.red(), accent.green(), accent.blue(), 0.9).unwrap_or(accent));
        let stroke = Stroke {
            width: 2.0,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &glow, &stroke, Transform::identity(), None);
    }
}

fn draw_plasma(pixmap: &mut Pixmap, colors: &[Color], t: f32, width: f32, height: f32) {
    // Low-resolution plasma field scaled up with large pixels, keeping cost bounded.
    let step = 4.0;
    let mut y = 0.0;
    while y < height {
        let mut x = 0.0;
        while x < width {
            let v =
                ((x * 0.045 + t).sin() + (y * 0.06 - t * 0.8).sin() + ((x + y) * 0.03 + t * 0.6).sin()) / 3.0;
            let position = ((v + 1.0) * 0.5).clamp(0.0, 1.0) * (colors.len() - 1) as f32;
            let lower = position.floor() as usize;
            let upper = (lower + 1).min(colors.len() - 1);
            let mix = position - lower as f32;
            let a = colors[lower];
            let b = colors[upper];
            let color = Color::from_rgba(
                a.red() * (1.0 - mix) + b.red() * mix,
                a.green() * (1.0 - mix) + b.green() * mix,
                a.blue() * (1.0 - mix) + b.blue() * mix,
                0.55,
            )
            .unwrap_or(a);
            if let Some(rect) = Rect::from_xywh(x, y, step, step) {
                let mut paint = Paint::default();
                paint.set_color(color);
                pixmap.fill_rect(rect, &paint, Transform::identity(), None);
            }
            x += step;
        }
        y += step;
    }
}

fn draw_rain(pixmap: &mut Pixmap, colors: &[Color], t: f32, width: f32, height: f32) {
    for index in 0..90u32 {
        let seed = hash(index + 2000);
        let x = (seed & 0xFFFF) as f32 / 65535.0 * width;
        let speed = 80.0 + (seed % 90) as f32;
        let y = ((seed >> 16) & 0xFFFF) as f32 / 65535.0 * height + t * speed;
        let y = y.rem_euclid(height + 24.0) - 24.0;
        let length = 8.0 + (seed % 12) as f32;
        let color = colors[(seed as usize) % colors.len()];
        if let Some(path) = line_path(x, y, x - 2.0, y + length) {
            let mut paint = Paint::default();
            paint.set_color(Color::from_rgba(color.red(), color.green(), color.blue(), 0.5).unwrap_or(color));
            let stroke = Stroke {
                width: 1.0,
                line_cap: LineCap::Round,
                ..Stroke::default()
            };
            pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }
}

fn draw_figure(pixmap: &mut Pixmap, colors: &[Color], t: f32, width: f32, height: f32, runner: bool) {
    // Stylised silhouette scene with animated running bands.
    let accent = colors[colors.len() - 1];
    let cold = colors[colors.len().min(2) - 1];
    let horizon = height * 0.72;
    for band in 0..6 {
        let y = horizon - 4.0 - band as f32 * 9.0;
        let shift = if runner {
            (t * (30.0 + band as f32 * 14.0)).rem_euclid(width + 120.0) - 120.0
        } else {
            (t * 6.0).sin() * 18.0
        };
        let length = width * (0.25 + band as f32 * 0.08);
        if let Some(rect) = Rect::from_xywh(shift, y, length, 2.0) {
            let mut paint = Paint::default();
            paint.set_color(
                Color::from_rgba(
                    accent.red(),
                    accent.green(),
                    accent.blue(),
                    0.16 + band as f32 * 0.03,
                )
                .unwrap_or(accent),
            );
            pixmap.fill_rect(rect, &paint, Transform::identity(), None);
        }
    }
    let center_x = width * 0.5 + if runner { (t * 2.2).sin() * 5.0 } else { 0.0 };
    let bob = (t * if runner { 8.0 } else { 1.2 }).sin() * if runner { 2.0 } else { 1.0 };
    let body_color = Color::from_rgba8(8, 11, 16, 255);
    let mut paint = Paint::default();
    paint.set_color(body_color);
    if let Some(head) = PathBuilder::from_circle(center_x, height * 0.34 + bob, height * 0.055) {
        pixmap.fill_path(&head, &paint, FillRule::Winding, Transform::identity(), None);
    }
    let mut builder = PathBuilder::new();
    builder.move_to(center_x - height * 0.07, height * 0.40 + bob);
    builder.line_to(center_x + height * 0.07, height * 0.40 + bob);
    builder.line_to(center_x + height * 0.05, height * 0.62 + bob);
    builder.line_to(center_x - height * 0.05, height * 0.62 + bob);
    builder.close();
    if let Some(torso) = builder.finish() {
        pixmap.fill_path(&torso, &paint, FillRule::Winding, Transform::identity(), None);
    }
    // Scarf/ribbon.
    let wave = (t * 2.5).sin() * 8.0;
    if let Some(path) = line_path(
        center_x + 6.0,
        height * 0.43 + bob,
        center_x + 34.0,
        height * 0.47 + bob + wave,
    ) {
        let mut scarf = Paint::default();
        scarf.set_color(Color::from_rgba(cold.red(), cold.green(), cold.blue(), 0.95).unwrap_or(cold));
        let stroke = Stroke {
            width: 4.0,
            line_cap: LineCap::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &scarf, &stroke, Transform::identity(), None);
    }
    if let Some(path) = line_path(0.0, horizon, width, horizon) {
        let mut ground = Paint::default();
        ground.set_color(Color::from_rgba8(0, 0, 0, 180));
        let stroke = Stroke {
            width: 3.0,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &ground, &stroke, Transform::identity(), None);
    }
}

fn line_path(x0: f32, y0: f32, x1: f32, y1: f32) -> Option<tiny_skia::Path> {
    let mut builder = PathBuilder::new();
    builder.move_to(x0, y0);
    builder.line_to(x1, y1);
    builder.finish()
}

fn parse_color(value: &str) -> Color {
    let argb = opentrcc_core::ArgbColor::parse(
        Some(value),
        opentrcc_core::ArgbColor {
            a: 255,
            r: 11,
            g: 16,
            b: 32,
        },
    );
    Color::from_rgba8(argb.r, argb.g, argb.b, argb.a)
}

fn hash(mut value: u32) -> u32 {
    value ^= value >> 16;
    value = value.wrapping_mul(0x7FEB_352D);
    value ^= value >> 15;
    value = value.wrapping_mul(0x846C_A68B);
    value ^ (value >> 16)
}
