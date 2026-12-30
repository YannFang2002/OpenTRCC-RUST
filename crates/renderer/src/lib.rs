pub mod background;
pub mod text;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use opentrcc_core::{
    Background, BackgroundFrameProvider, BackgroundKind, BgraFrame, Layer, LayerKind, SensorSnapshot,
    ThemeDocument,
    binding::{expand, resolve_number},
};
use tiny_skia::{
    Color, FillRule, FilterQuality, GradientStop, LineCap, LineJoin, LinearGradient, Paint, Path as SkPath,
    PathBuilder, Pattern, Pixmap, Point, Rect, SpreadMode, Stroke, Transform,
};

const IMAGE_CACHE_BUDGET: usize = 16 * 1024 * 1024;

/// Errors returned while preparing or rendering a theme frame.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("画布尺寸无效：{width}×{height}")]
    InvalidCanvas { width: i32, height: i32 },
    #[error("无法分配 {width}×{height} 渲染缓冲区")]
    Allocation { width: u32, height: u32 },
}

/// Renders a theme to display-ready BGRA frames. One renderer owns caches and sparkline history.
pub struct ThemeRenderer {
    base_directory: PathBuf,
    background_frames: Option<Box<dyn BackgroundFrameProvider>>,
    // Keep only a single small, sensor-independent base. Never retain a finished frame.
    gradient: Option<(Background, Vec<Layer>, Pixmap)>,
    images: HashMap<String, Option<Arc<Pixmap>>>,
    image_order: VecDeque<String>,
    image_bytes: usize,
    history: HashMap<String, VecDeque<f64>>,
    fonts: text::FontCache,
    last_timestamp: Option<chrono::DateTime<chrono::Local>>,
}

impl ThemeRenderer {
    pub fn new(base_directory: impl Into<PathBuf>) -> Self {
        Self {
            base_directory: base_directory.into(),
            background_frames: None,
            gradient: None,
            images: HashMap::new(),
            image_order: VecDeque::new(),
            image_bytes: 0,
            history: HashMap::new(),
            fonts: text::FontCache::default(),
            last_timestamp: None,
        }
    }

    pub fn set_base_directory(&mut self, directory: impl Into<PathBuf>) {
        self.base_directory = directory.into();
    }

    pub fn base_directory(&self) -> &Path {
        &self.base_directory
    }

    pub fn set_background_frames(&mut self, provider: Option<Box<dyn BackgroundFrameProvider>>) {
        self.background_frames = provider;
    }

    pub fn forget_history(&mut self) {
        self.history.clear();
        self.last_timestamp = None;
    }

    pub fn release_images(&mut self) {
        self.gradient = None;
        self.images.clear();
        self.image_order.clear();
        self.image_bytes = 0;
    }

    pub fn render(
        &mut self,
        theme: &ThemeDocument,
        snapshot: &SensorSnapshot,
        elapsed: Duration,
    ) -> Result<BgraFrame, RenderError> {
        let width = u32::try_from(theme.canvas.width).map_err(|_| RenderError::InvalidCanvas {
            width: theme.canvas.width,
            height: theme.canvas.height,
        })?;
        let height = u32::try_from(theme.canvas.height).map_err(|_| RenderError::InvalidCanvas {
            width: theme.canvas.width,
            height: theme.canvas.height,
        })?;
        if width == 0 || height == 0 || width > 1920 || height > 1920 {
            return Err(RenderError::InvalidCanvas {
                width: theme.canvas.width,
                height: theme.canvas.height,
            });
        }
        let mut layers = theme.layers.as_slice();
        let background = &theme.canvas.background;
        let cache = background.kind == BackgroundKind::Gradient && width * height <= 320 * 240;
        let prefix = if cache {
            layers
                .iter()
                .take(32)
                .take_while(|l| l.kind == LayerKind::Rect)
                .count()
        } else {
            0
        };
        let mut pixmap = if let Some((bg, base, pixels)) = &self.gradient
            && cache
            && pixels.width() == width
            && pixels.height() == height
            && bg == background
            && base == &layers[..prefix]
        {
            pixels.clone()
        } else {
            self.gradient = None;
            let mut pixels = Pixmap::new(width, height).ok_or(RenderError::Allocation { width, height })?;
            pixels.fill(Color::BLACK);
            self.draw_background(&mut pixels, theme, elapsed);
            if cache {
                for layer in layers[..prefix].iter().filter(|l| l.visible) {
                    self.draw_layer(&mut pixels, layer, snapshot, false);
                }
                self.gradient = Some((background.clone(), layers[..prefix].to_vec(), pixels.clone()));
            }
            pixels
        };
        layers = &layers[prefix..];

        let new_data = self.last_timestamp != Some(snapshot.timestamp);
        if new_data {
            self.last_timestamp = Some(snapshot.timestamp);
        }
        let mut updated = HashSet::new();
        for layer in layers {
            if !layer.visible {
                continue;
            }
            let update_sparkline = new_data
                && layer.kind == LayerKind::Sparkline
                && updated.insert(
                    layer
                        .source
                        .trim()
                        .trim_start_matches('{')
                        .trim_end_matches('}')
                        .to_ascii_lowercase(),
                );
            self.draw_layer(&mut pixmap, layer, snapshot, update_sparkline);
        }
        Ok(pixmap_to_bgra(pixmap))
    }

    fn draw_background(&mut self, pixmap: &mut Pixmap, theme: &ThemeDocument, elapsed: Duration) {
        let background = &theme.canvas.background;
        let width = pixmap.width();
        let height = pixmap.height();
        match background.kind {
            opentrcc_core::BackgroundKind::Solid => {
                pixmap.fill(parse_color(
                    background.colors.first().map(String::as_str),
                    Color::BLACK,
                    1.0,
                ));
            }
            opentrcc_core::BackgroundKind::Gradient => {
                let colors: Vec<_> = background
                    .colors
                    .iter()
                    .map(|c| parse_color(Some(c), Color::BLACK, 1.0))
                    .collect();
                if colors.is_empty() {
                    pixmap.fill(Color::BLACK);
                } else if colors.len() == 1 {
                    pixmap.fill(colors[0]);
                } else {
                    let radians = background.angle.to_radians() as f32;
                    let (dx, dy) = (radians.cos(), radians.sin());
                    let center = Point::from_xy(width as f32 / 2.0, height as f32 / 2.0);
                    let half = width.max(height) as f32 / 2.0;
                    let stops = colors
                        .iter()
                        .enumerate()
                        .map(|(i, color)| GradientStop::new(i as f32 / (colors.len() - 1) as f32, *color))
                        .collect();
                    let shader = LinearGradient::new(
                        Point::from_xy(center.x - dx * half, center.y - dy * half),
                        Point::from_xy(center.x + dx * half, center.y + dy * half),
                        stops,
                        SpreadMode::Pad,
                        Transform::identity(),
                    );
                    let mut paint = Paint::default();
                    if let Some(shader) = shader {
                        paint.shader = shader;
                    } else {
                        paint.set_color(colors[0]);
                    }
                    if let Some(rect) = Rect::from_xywh(0.0, 0.0, width as f32, height as f32) {
                        pixmap.fill_rect(rect, &paint, Transform::identity(), None);
                    }
                }
            }
            opentrcc_core::BackgroundKind::Procedural => {
                background::draw_procedural(pixmap, background, elapsed);
            }
            opentrcc_core::BackgroundKind::Image => {
                let frame = self
                    .background_frames
                    .as_mut()
                    .and_then(|provider| provider.frame(elapsed));
                let loaded = if let Some(frame) = frame {
                    Some(Arc::new(bgra_frame_to_pixmap(frame)))
                } else {
                    self.load_image(background.asset.as_deref(), None)
                };
                let Some(image) = loaded else {
                    pixmap.fill(Color::BLACK);
                    return;
                };
                let Some(canvas) = Rect::from_xywh(0.0, 0.0, width as f32, height as f32) else {
                    return;
                };
                let dest = place_image(image.width(), image.height(), canvas, background, true);
                draw_pixmap_in_rect(
                    pixmap,
                    &image,
                    dest,
                    canvas,
                    background.fit.eq_ignore_ascii_case("tile"),
                    1.0,
                );
                if background.blur > 0. {
                    blur_background(pixmap, background.blur);
                }
                if background.dim > 0.0 {
                    let mut dim = Paint::default();
                    dim.set_color(Color::from_rgba8(
                        0,
                        0,
                        0,
                        (background.dim.clamp(0.0, 1.0) * 255.0).round() as u8,
                    ));
                    pixmap.fill_rect(canvas, &dim, Transform::identity(), None);
                }
            }
        }
    }

    fn draw_layer(
        &mut self,
        pixmap: &mut Pixmap,
        layer: &Layer,
        snapshot: &SensorSnapshot,
        update_sparkline: bool,
    ) {
        let opacity = layer.opacity.clamp(0.0, 1.0) as f32;
        match layer.kind {
            LayerKind::Rect => {
                let color = parse_color(Some(&layer.fill), Color::BLACK, opacity);
                if layer.radius <= 0.1
                    && let Some(rect) =
                        Rect::from_xywh(layer.x as f32, layer.y as f32, layer.w as f32, layer.h as f32)
                {
                    let mut paint = Paint::default();
                    paint.set_color(color);
                    pixmap.fill_rect(rect, &paint, Transform::identity(), None);
                    return;
                }
                if let Some(path) = rounded_rect(
                    layer.x as f32,
                    layer.y as f32,
                    layer.w as f32,
                    layer.h as f32,
                    layer.radius as f32,
                ) {
                    let mut paint = Paint::default();
                    paint.set_color(color);
                    pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
                }
            }
            LayerKind::Text => self.draw_text(pixmap, layer, snapshot, opacity),
            LayerKind::Bar => {
                let value = resolve_number(&layer.value, snapshot).unwrap_or(f64::NAN);
                let fraction = if value.is_nan() || layer.max <= layer.min {
                    0.0
                } else {
                    ((value - layer.min) / (layer.max - layer.min)).clamp(0.0, 1.0) as f32
                };
                let radius = layer.radius.max(0.0) as f32;
                if let Some(path) = rounded_rect(
                    layer.x as f32,
                    layer.y as f32,
                    layer.w as f32,
                    layer.h as f32,
                    radius,
                ) {
                    let mut track = Paint::default();
                    track.set_color(parse_color(Some(&layer.track), Color::BLACK, opacity));
                    pixmap.fill_path(&path, &track, FillRule::Winding, Transform::identity(), None);
                }
                if fraction > 0.0 {
                    let vertical = layer.orientation.eq_ignore_ascii_case("vertical");
                    let (x, y, w, h) = if vertical {
                        (
                            layer.x,
                            layer.y + layer.h * (1.0 - fraction as f64),
                            layer.w,
                            layer.h * fraction as f64,
                        )
                    } else {
                        (layer.x, layer.y, layer.w * fraction as f64, layer.h)
                    };
                    if let Some(path) = rounded_rect(
                        x as f32,
                        y as f32,
                        w as f32,
                        h as f32,
                        radius.min(w as f32 / 2.0).min(h as f32 / 2.0),
                    ) {
                        let mut fill = Paint::default();
                        fill.set_color(parse_color(Some(&layer.fill), Color::BLACK, opacity));
                        pixmap.fill_path(&path, &fill, FillRule::Winding, Transform::identity(), None);
                    }
                }
            }
            LayerKind::Ring => {
                let value = resolve_number(&layer.value, snapshot).unwrap_or(f64::NAN);
                let fraction = if value.is_nan() || layer.max <= layer.min {
                    0.0
                } else {
                    ((value - layer.min) / (layer.max - layer.min)).clamp(0.0, 1.0)
                };
                draw_ring(pixmap, layer, fraction, opacity);
            }
            LayerKind::Sparkline => {
                let key = layer
                    .source
                    .trim()
                    .trim_start_matches('{')
                    .trim_end_matches('}')
                    .to_ascii_lowercase();
                if update_sparkline {
                    let sample = resolve_number(&layer.source, snapshot);
                    let capacity = layer.samples.max(2) as usize;
                    let queue = self.history.entry(key.clone()).or_default();
                    if let Some(value) = sample {
                        queue.push_back(value);
                    }
                    while queue.len() > capacity {
                        queue.pop_front();
                    }
                }
                if let Some(queue) = self.history.get(&key) {
                    draw_sparkline(pixmap, layer, queue, opacity);
                }
            }
            LayerKind::Image => {
                let image = self.load_image(Some(&layer.asset), layer.tint.as_deref());
                if let Some(image) = image
                    && let Some(box_rect) = Rect::from_xywh(
                        layer.x as f32,
                        layer.y as f32,
                        layer.w.max(0.0) as f32,
                        layer.h.max(0.0) as f32,
                    )
                {
                    let fit = opentrcc_core::Background {
                        fit: layer.fit.clone(),
                        ..Default::default()
                    };
                    let dest = place_image(image.width(), image.height(), box_rect, &fit, false);
                    draw_pixmap_in_rect(
                        pixmap,
                        &image,
                        dest,
                        box_rect,
                        layer.fit.eq_ignore_ascii_case("tile"),
                        opacity,
                    );
                }
            }
        }
    }

    fn draw_text(&mut self, pixmap: &mut Pixmap, layer: &Layer, snapshot: &SensorSnapshot, opacity: f32) {
        let text = expand(&layer.text, snapshot);
        if text.is_empty() || (layer.hide_when_missing && text.contains('—')) {
            return;
        }
        let color = parse_color(Some(&layer.color), Color::WHITE, opacity);
        self.fonts.draw_text(
            pixmap,
            &text,
            &layer.font,
            layer.x as f32,
            layer.y as f32,
            layer.w as f32,
            layer.h as f32,
            &layer.align,
            &layer.vertical_align,
            layer.shadow,
            color,
        );
    }

    fn load_image(&mut self, asset: Option<&str>, tint: Option<&str>) -> Option<Arc<Pixmap>> {
        let asset = asset?.trim();
        if asset.is_empty() {
            return None;
        }
        let original = Path::new(asset);
        let path = if original.is_absolute() {
            original.to_path_buf()
        } else {
            self.base_directory.join(original)
        };
        let key = format!(
            "{}|{}",
            path.to_string_lossy().to_ascii_lowercase(),
            tint.unwrap_or("")
        );
        if let Some(entry) = self.images.get(&key) {
            return entry.clone();
        }
        let decoded = decode_image(&path, tint).map(Arc::new);
        let bytes = decoded.as_ref().map_or(0, |p| p.data().len());
        while !self.image_order.is_empty()
            && (self.image_order.len() >= 32 || self.image_bytes + bytes > IMAGE_CACHE_BUDGET)
        {
            if let Some(oldest) = self.image_order.pop_front()
                && let Some(Some(old)) = self.images.remove(&oldest)
            {
                self.image_bytes = self.image_bytes.saturating_sub(old.data().len());
            }
        }
        self.image_order.push_back(key.clone());
        self.image_bytes += bytes;
        self.images.insert(key, decoded.clone());
        decoded
    }
}

fn draw_ring(pixmap: &mut Pixmap, layer: &Layer, fraction: f64, opacity: f32) {
    let center_x = (layer.x + layer.w / 2.0) as f32;
    let center_y = (layer.y + layer.h / 2.0) as f32;
    let thickness = layer.thickness.max(0.5) as f32;
    let radius = ((layer.w.min(layer.h) / 2.0) as f32 - thickness / 2.0).max(0.0);
    if radius <= 0.0 {
        return;
    }
    let start = layer.start_angle as f32;
    let sweep = layer.sweep_angle as f32;
    let cap = if layer.cap.eq_ignore_ascii_case("butt") {
        LineCap::Butt
    } else {
        LineCap::Round
    };
    let stroke = Stroke {
        width: thickness,
        line_cap: cap,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    if let Some(path) = arc_path(center_x, center_y, radius, start, sweep) {
        let mut track = Paint::default();
        track.set_color(parse_color(Some(&layer.track), Color::BLACK, opacity));
        pixmap.stroke_path(&path, &track, &stroke, Transform::identity(), None);
    }
    if fraction <= 0.0 {
        return;
    }
    let fills: Vec<Color> = if layer.fills.is_empty() {
        vec![parse_color(Some(&layer.fill), Color::WHITE, opacity)]
    } else {
        layer
            .fills
            .iter()
            .map(|c| parse_color(Some(c), Color::WHITE, opacity))
            .collect()
    };
    let arc_sweep = sweep * fraction as f32;
    if fills.len() == 1 {
        if let Some(path) = arc_path(center_x, center_y, radius, start, arc_sweep) {
            let mut fill = Paint::default();
            fill.set_color(fills[0]);
            pixmap.stroke_path(&path, &fill, &stroke, Transform::identity(), None);
        }
        return;
    }
    let steps = (arc_sweep.abs() / 6.0).ceil().max(1.0) as usize;
    for i in 0..steps {
        let t0 = i as f32 / steps as f32;
        let t1 = (i + 1) as f32 / steps as f32;
        let position = (t0 + t1) / 2.0 * (fills.len() - 1) as f32;
        let lower = position.floor() as usize;
        let upper = (lower + 1).min(fills.len() - 1);
        let blend = position - lower as f32;
        let a = fills[lower];
        let b = fills[upper];
        let color = Color::from_rgba(
            a.red() * (1.0 - blend) + b.red() * blend,
            a.green() * (1.0 - blend) + b.green() * blend,
            a.blue() * (1.0 - blend) + b.blue() * blend,
            a.alpha() * (1.0 - blend) + b.alpha() * blend,
        )
        .unwrap_or(a);
        if let Some(path) = arc_path(
            center_x,
            center_y,
            radius,
            start + arc_sweep * t0,
            arc_sweep * (t1 - t0) + 0.5,
        ) {
            let mut paint = Paint::default();
            paint.set_color(color);
            let segment_stroke = Stroke {
                line_cap: LineCap::Butt,
                ..stroke.clone()
            };
            pixmap.stroke_path(&path, &paint, &segment_stroke, Transform::identity(), None);
        }
    }
}

fn draw_sparkline(pixmap: &mut Pixmap, layer: &Layer, samples: &VecDeque<f64>, opacity: f32) {
    if samples.len() < 2 {
        return;
    }
    let left = layer.x as f32;
    let top = layer.y as f32;
    let width = layer.w as f32;
    let height = layer.h as f32;
    let min = layer.min;
    let mut max = layer.max;
    if max <= min {
        max = samples.iter().copied().fold(min + 1.0, f64::max);
    }
    let mut builder = PathBuilder::new();
    let last = samples.len() - 1;
    let mut prev_y = 0.;
    for (i, sample) in samples.iter().enumerate() {
        let x = left + width * i as f32 / last as f32;
        let y = top + height * (1. - ((sample - min) / (max - min)).clamp(0., 1.) as f32);
        if i == 0 {
            builder.move_to(x, y)
        } else if layer.smooth {
            let mid = x - width / last as f32 * 0.5;
            builder.cubic_to(mid, prev_y, mid, y, x, y);
        } else {
            builder.line_to(x, y)
        }
        prev_y = y;
    }
    let Some(path) = builder.finish() else { return };
    let mut area = PathBuilder::new();
    area.push_path(&path);
    area.line_to(left + width, top + height);
    area.line_to(left, top + height);
    area.close();
    if !layer.fill.is_empty()
        && let Some(area_path) = area.finish()
    {
        let mut fill = Paint::default();
        fill.set_color(parse_color(Some(&layer.fill), Color::WHITE, opacity * 0.35));
        pixmap.fill_path(&area_path, &fill, FillRule::Winding, Transform::identity(), None);
    }
    let stroke = Stroke {
        width: layer.line_width.max(0.1) as f32,
        line_join: LineJoin::Round,
        line_cap: LineCap::Round,
        ..Stroke::default()
    };
    let mut paint = Paint::default();
    paint.set_color(parse_color(Some(&layer.stroke), Color::WHITE, opacity));
    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

fn parse_color(text: Option<&str>, fallback: Color, opacity: f32) -> Color {
    let fallback_argb = opentrcc_core::ArgbColor {
        a: (fallback.alpha() * 255.0).round() as u8,
        r: (fallback.red() * 255.0).round() as u8,
        g: (fallback.green() * 255.0).round() as u8,
        b: (fallback.blue() * 255.0).round() as u8,
    };
    let argb = opentrcc_core::ArgbColor::parse(text, fallback_argb);
    let alpha = (argb.a as f32 / 255.0 * opacity.clamp(0.0, 1.0)).clamp(0.0, 1.0);
    Color::from_rgba8(argb.r, argb.g, argb.b, (alpha * 255.0).round() as u8)
}

fn rounded_rect(x: f32, y: f32, width: f32, height: f32, radius: f32) -> Option<SkPath> {
    if width <= 0.0 || height <= 0.0 || !width.is_finite() || !height.is_finite() {
        return None;
    }
    let r = radius.max(0.0).min(width / 2.0).min(height / 2.0);
    if r <= 0.1 {
        return Some(PathBuilder::from_rect(Rect::from_xywh(x, y, width, height)?));
    }
    let mut builder = PathBuilder::new();
    builder.move_to(x + r, y);
    builder.line_to(x + width - r, y);
    builder.quad_to(x + width, y, x + width, y + r);
    builder.line_to(x + width, y + height - r);
    builder.quad_to(x + width, y + height, x + width - r, y + height);
    builder.line_to(x + r, y + height);
    builder.quad_to(x, y + height, x, y + height - r);
    builder.line_to(x, y + r);
    builder.quad_to(x, y, x + r, y);
    builder.close();
    builder.finish()
}

fn arc_path(cx: f32, cy: f32, radius: f32, start_degrees: f32, sweep_degrees: f32) -> Option<SkPath> {
    if radius <= 0.0 || !sweep_degrees.is_finite() || sweep_degrees == 0.0 {
        return None;
    }
    let steps = ((sweep_degrees.abs() / 4.0).ceil() as usize).clamp(1, 180);
    let mut builder = PathBuilder::new();
    for step in 0..=steps {
        let angle = (start_degrees + sweep_degrees * step as f32 / steps as f32).to_radians();
        let x = cx + radius * angle.cos();
        let y = cy + radius * angle.sin();
        if step == 0 {
            builder.move_to(x, y);
        } else {
            builder.line_to(x, y);
        }
    }
    builder.finish()
}

pub(crate) fn place_image(
    source_width: u32,
    source_height: u32,
    box_rect: Rect,
    background: &opentrcc_core::Background,
    is_canvas: bool,
) -> Rect {
    if source_width == 0 || source_height == 0 {
        return box_rect;
    }
    let sw = source_width as f32;
    let sh = source_height as f32;
    let zoom = if background.zoom.is_finite() && background.zoom > 0.0 {
        background.zoom as f32
    } else {
        1.0
    };
    let (mut width, mut height) = match background.fit.to_ascii_lowercase().as_str() {
        "stretch" => (box_rect.width(), box_rect.height()),
        "cover" => {
            let scale = (box_rect.width() / sw).max(box_rect.height() / sh);
            (sw * scale, sh * scale)
        }
        _ => {
            let scale = (box_rect.width() / sw).min(box_rect.height() / sh);
            (sw * scale, sh * scale)
        }
    };
    width *= zoom;
    height *= zoom;
    let mut left = box_rect.left()
        + (box_rect.width() - width) / 2.0
        + if is_canvas {
            background.offset_x as f32
        } else {
            0.0
        };
    let mut top = box_rect.top()
        + (box_rect.height() - height) / 2.0
        + if is_canvas {
            background.offset_y as f32
        } else {
            0.0
        };
    if is_canvas && background.fit.eq_ignore_ascii_case("cover") {
        if width >= box_rect.width() {
            left = left.clamp(box_rect.right() - width, box_rect.left());
        }
        if height >= box_rect.height() {
            top = top.clamp(box_rect.bottom() - height, box_rect.top());
        }
    }
    Rect::from_xywh(left, top, width, height).unwrap_or(box_rect)
}

fn blur_background(target: &mut Pixmap, radius: f64) {
    let (w, h) = (target.width(), target.height());
    if let Some(img) = image::RgbaImage::from_raw(w, h, target.data().to_vec()) {
        let result = image::imageops::fast_blur(&img, radius.clamp(0.1, 32.) as f32);
        target.data_mut().copy_from_slice(result.as_raw());
    }
}
pub(crate) fn draw_pixmap_in_rect(
    target: &mut Pixmap,
    image: &Pixmap,
    dest: Rect,
    clip: Rect,
    tile: bool,
    opacity: f32,
) {
    if dest.width() <= 0.0 || dest.height() <= 0.0 || image.width() == 0 || image.height() == 0 {
        return;
    }
    let Some(canvas) = Rect::from_xywh(0.0, 0.0, target.width() as f32, target.height() as f32) else {
        return;
    };
    let Some(clipped) = canvas
        .intersect(&clip)
        .and_then(|r| if tile { Some(r) } else { r.intersect(&dest) })
    else {
        return;
    };
    let sx = dest.width() / image.width() as f32;
    let sy = dest.height() / image.height() as f32;
    let transform = if tile {
        Transform::from_translate(clip.left(), clip.top())
    } else {
        Transform::from_row(sx, 0.0, 0.0, sy, dest.left(), dest.top())
    };
    let shader = Pattern::new(
        image.as_ref(),
        if tile { SpreadMode::Repeat } else { SpreadMode::Pad },
        FilterQuality::Bilinear,
        opacity.clamp(0.0, 1.0),
        transform,
    );
    let paint = Paint {
        shader,
        ..Default::default()
    };
    target.fill_rect(clipped, &paint, Transform::identity(), None);
}

fn decode_image(path: &Path, tint: Option<&str>) -> Option<Pixmap> {
    let reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let decoded = reader.decode().ok()?.into_rgba8();
    let (width, height) = decoded.dimensions();
    if width == 0 || height == 0 {
        return None;
    }
    let tint = tint
        .filter(|s| !s.trim().is_empty())
        .map(|s| parse_color(Some(s), Color::WHITE, 1.0));
    let source = decoded.as_raw();
    let mut data = vec![0u8; source.len()];
    for (src, dst) in source.as_chunks::<4>().0.iter().zip(data.as_chunks_mut::<4>().0) {
        let mut r = src[0] as f32 / 255.0;
        let mut g = src[1] as f32 / 255.0;
        let mut b = src[2] as f32 / 255.0;
        let a = src[3] as f32 / 255.0;
        if let Some(tint) = tint {
            r *= tint.red();
            g *= tint.green();
            b *= tint.blue();
        }
        dst[0] = (r * a * 255.0).round() as u8;
        dst[1] = (g * a * 255.0).round() as u8;
        dst[2] = (b * a * 255.0).round() as u8;
        dst[3] = (a * 255.0).round() as u8;
    }
    let size = tiny_skia::IntSize::from_wh(width, height)?;
    Pixmap::from_vec(data, size)
}

fn bgra_frame_to_pixmap(frame: &BgraFrame) -> Pixmap {
    let Some(size) = tiny_skia::IntSize::from_wh(frame.width, frame.height) else {
        return Pixmap::new(1, 1).expect("1×1 pixmap");
    };
    let mut data = vec![0u8; frame.pixels.len()];
    for (src, dst) in frame
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(data.as_chunks_mut::<4>().0)
    {
        let a = src[3] as u16;
        let mul = |v: u8| ((v as u16 * a + 127) / 255) as u8;
        *dst = [mul(src[2]), mul(src[1]), mul(src[0]), src[3]];
    }
    Pixmap::from_vec(data, size).unwrap_or_else(|| Pixmap::new(frame.width, frame.height).unwrap())
}

fn pixmap_to_bgra(pixmap: Pixmap) -> BgraFrame {
    let width = pixmap.width();
    let height = pixmap.height();
    let mut pixels = pixmap.take();
    let rgba = pixels.as_chunks_mut::<4>().0;
    // Opaque canvases only need a vectorizable channel swap.
    if rgba.iter().map(|px| px[3]).fold(255, |a, b| a & b) != 255 {
        for px in rgba.iter_mut() {
            let a = px[3];
            if a > 0 && a < 255 {
                for c in &mut px[..3] {
                    *c = (*c as u16 * 255 / a as u16).min(255) as u8;
                }
            }
        }
    }
    for px in rgba {
        px.swap(0, 2);
    }
    BgraFrame {
        width,
        height,
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn gradient_cache_tracks_base_layers_size_and_sensor_updates() {
        let mut theme: ThemeDocument =
            serde_json::from_str(include_str!("../../../themes/builtin/overview-320x240.json")).unwrap();
        let mut r = ThemeRenderer::new(".");
        let mut snap = SensorSnapshot::sample(chrono::Local::now());
        let mut previous = Vec::new();
        for step in 0..5 {
            match step {
                1 => {
                    snap.values.remove("cpu.load.total");
                }
                2 => theme.layers[0].fill = "#AD3055".into(),
                3 => theme.canvas.background.angle = 15.,
                4 => theme.canvas.width = 286,
                _ => (),
            }
            let frame = r.render(&theme, &snap, Duration::ZERO).unwrap();
            let fresh = ThemeRenderer::new(".")
                .render(&theme, &snap, Duration::ZERO)
                .unwrap();
            assert!(frame.pixels == fresh.pixels);
            assert!(frame.pixels != previous);
            previous = frame.pixels;
        }
        r.release_images();
        assert!(r.gradient.is_none());
    }

    #[test]
    fn renders_builtin_overview_without_errors() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../themes/builtin/overview-320x240.json");
        let theme: ThemeDocument = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
        let mut renderer = ThemeRenderer::new(env!("CARGO_MANIFEST_DIR"));
        let snapshot = SensorSnapshot::sample(chrono::Local::now());
        let frame = renderer.render(&theme, &snapshot, Duration::ZERO).unwrap();
        assert_eq!((frame.width, frame.height), (320, 240));
        assert_eq!(frame.pixels.len(), 320 * 240 * 4);
        assert!(
            frame
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[0] != 0 || p[1] != 0 || p[2] != 0)
        );
    }

    #[test]
    fn procedural_presets_are_time_variant() {
        let presets = [
            "aurora",
            "waves",
            "particles",
            "stars",
            "grid",
            "plasma",
            "rain",
            "ronin",
            "sprinter",
        ];
        for preset in presets {
            let mut theme = ThemeDocument::default();
            theme.canvas.background.kind = opentrcc_core::BackgroundKind::Procedural;
            theme.canvas.background.preset = preset.into();
            theme.canvas.background.colors = vec!["#0B1020".into(), "#2DD4BF".into(), "#F472B6".into()];
            let mut renderer = ThemeRenderer::new(".");
            let snapshot = SensorSnapshot::sample(chrono::Local::now());
            let first = renderer.render(&theme, &snapshot, Duration::ZERO).unwrap();
            let second = renderer
                .render(&theme, &snapshot, Duration::from_millis(500))
                .unwrap();
            assert_ne!(first.pixels, second.pixels, "preset {preset} should animate");
        }
    }
}
