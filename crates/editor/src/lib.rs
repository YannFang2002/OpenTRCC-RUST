//! Non-destructive theme editing with a persistent renderer and bounded undo history.
mod inspector;
use egui::{Color32, ColorImage, Pos2, Rect, Sense, Stroke, TextureHandle, TextureOptions, Ui, Vec2, vec2};
use opentrcc_core::{
    BackgroundKind, BgraFrame, Layer, LayerKind, SensorDescriptor, SensorSnapshot, ThemeDocument,
};
use opentrcc_renderer::ThemeRenderer;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    time::Instant,
};

const ACCENT: Color32 = Color32::from_rgb(80, 212, 190);
const KINDS: [(LayerKind, &str); 6] = [
    (LayerKind::Text, "文本"),
    (LayerKind::Bar, "进度条"),
    (LayerKind::Ring, "圆环"),
    (LayerKind::Sparkline, "折线"),
    (LayerKind::Rect, "矩形"),
    (LayerKind::Image, "图片"),
];
#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    Save,
    SaveAs,
    Background,
    LayerImage(usize),
}
pub fn texture(
    ctx: &egui::Context,
    id: &str,
    handle: &mut Option<TextureHandle>,
    frame: &BgraFrame,
) -> egui::TextureId {
    let image = ColorImage {
        size: [frame.width as usize, frame.height as usize],
        pixels: frame
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&[b, g, r, a]| {
                if a == 255 {
                    Color32::from_rgb(r, g, b)
                } else {
                    Color32::from_rgba_unmultiplied(r, g, b, a)
                }
            })
            .collect(),
    };
    let options = TextureOptions::LINEAR;
    if let Some(tex) = handle {
        tex.set(image, options);
        tex.id()
    } else {
        let tex = ctx.load_texture(id, image, options);
        let id = tex.id();
        *handle = Some(tex);
        id
    }
}
pub struct Editor {
    pub document: ThemeDocument,
    pub dirty: bool,
    pub revision: u64,
    selected: Option<usize>,
    zoom: f32,
    undo: VecDeque<ThemeDocument>,
    redo: Vec<ThemeDocument>,
    texture: Option<TextureHandle>,
    resizing: bool,
    group_drag: bool,
    renderer: ThemeRenderer,
    started: Instant,
    media: Option<String>,
    media_error: Option<String>,
    media_animated: bool,
    live: bool,
    snap: bool,
    binding_filter: String,
    last_preview: Option<(u64, i64, u128, bool)>,
    drag_origin: Option<(Pos2, [f64; 4])>,
}
impl Editor {
    pub fn new(document: ThemeDocument, base: PathBuf) -> Self {
        Self {
            document,
            selected: None,
            zoom: 1.,
            dirty: false,
            revision: 0,
            undo: VecDeque::new(),
            redo: vec![],
            texture: None,
            resizing: false,
            group_drag: false,
            renderer: ThemeRenderer::new(base),
            started: Instant::now(),
            media: None,
            media_error: None,
            media_animated: false,
            live: true,
            snap: true,
            binding_filter: String::new(),
            last_preview: None,
            drag_origin: None,
        }
    }
    pub fn animated(&self) -> bool {
        self.document.animated() || self.media_animated
    }
    pub fn live(&self) -> bool {
        self.live
    }
    pub fn mark_saved(&mut self) {
        self.dirty = false;
    }
    pub fn release_preview(&mut self) {
        self.last_preview = None;
        self.media_animated = false;
        self.drag_origin = None;
        self.texture = None;
        self.media = None;
        self.media_error = None;
        self.renderer = ThemeRenderer::new(self.renderer.base_directory().to_owned());
        self.group_drag = false;
        self.resizing = false;
    }
    fn changed(&mut self) {
        self.dirty = true;
        self.revision += 1;
    }
    fn commit(&mut self, old: ThemeDocument) {
        if !self.group_drag {
            self.undo.push_back(old);
            if self.undo.len() > 50 {
                self.undo.pop_front();
            }
        }
        self.redo.clear();
        self.changed();
    }
    fn undo(&mut self) {
        if let Some(old) = self.undo.pop_back() {
            self.redo.push(std::mem::replace(&mut self.document, old));
            self.selected = None;
            self.changed();
        }
    }
    fn redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            self.undo.push_back(std::mem::replace(&mut self.document, next));
            self.selected = None;
            self.changed();
        }
    }
    fn insert(&mut self, mut layer: Layer) {
        let mut i = 1;
        let base = layer.id.trim_end_matches("-1").to_string();
        while self.document.layers.iter().any(|l| l.id == layer.id) {
            i += 1;
            layer.id = format!("{base}-{i}")
        }
        self.selected = Some(self.document.layers.len());
        self.document.layers.push(layer);
    }
    fn add(&mut self, kind: LayerKind) {
        let mut layer = Layer::new(kind);
        layer.x = 20.;
        layer.y = 20.;
        match kind {
            LayerKind::Text => {
                layer.text = "CPU  {cpu.load.total:0'%'}".into();
                layer.w = 180.;
            }
            LayerKind::Bar | LayerKind::Ring => {
                layer.value = "{cpu.load.total}".into();
                layer.h = if kind == LayerKind::Ring { 100. } else { 10. };
            }
            LayerKind::Sparkline => {
                layer.source = "{mem.load}".into();
                layer.w = 180.;
                layer.h = 60.;
            }
            LayerKind::Image => layer.h = 100.,
            LayerKind::Rect => layer.fill = "#99303E49".into(),
        }
        self.insert(layer);
    }
    pub fn set_asset(&mut self, action: Action, path: String) {
        let old = self.document.clone();
        match action {
            Action::Background => {
                let bg = &mut self.document.canvas.background;
                bg.kind = BackgroundKind::Image;
                bg.asset = Some(path);
            }
            Action::LayerImage(i) => {
                if let Some(l) = self.document.layers.get_mut(i) {
                    l.asset = path;
                }
            }
            _ => return,
        }
        self.commit(old);
    }
    pub fn show(
        &mut self,
        ui: &mut Ui,
        snapshot: &SensorSnapshot,
        descriptors: &[SensorDescriptor],
    ) -> Option<Action> {
        let mut action = None;
        let keyboard = ui.is_enabled() && !ui.ctx().wants_keyboard_input();
        let shortcut = |key| ui.is_enabled() && ui.input(|i| i.modifiers.command && i.key_pressed(key));
        let shift = ui.input(|i| i.modifiers.shift);
        let (undo, redo, save) = (
            keyboard && !shift && shortcut(egui::Key::Z),
            keyboard && (shortcut(egui::Key::Y) || (shift && shortcut(egui::Key::Z))),
            shortcut(egui::Key::S),
        );
        let duplicate = keyboard && shortcut(egui::Key::D);
        ui.horizontal(|ui| {
            ui.spacing_mut().button_padding = vec2(9., 6.);
            ui.spacing_mut().slider_width = 80.;
            if ui
                .add_enabled(!self.undo.is_empty(), egui::Button::new("撤销"))
                .clicked()
                || undo
            {
                self.undo()
            }
            if ui
                .add_enabled(!self.redo.is_empty(), egui::Button::new("重做"))
                .clicked()
                || redo
            {
                self.redo()
            }
            ui.separator();
            ui.label("画布");
            ui.add(
                egui::Slider::new(&mut self.zoom, 0.4..=2.5)
                    .fixed_decimals(2)
                    .suffix("×"),
            );
            if ui.small_button("适应").clicked() {
                self.zoom = 1.;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(egui::RichText::new("保存并应用").color(Color32::BLACK))
                            .fill(ACCENT),
                    )
                    .on_hover_text("Ctrl + S")
                    .clicked()
                    || (save && !shift)
                {
                    action = Some(Action::Save)
                }
                if ui.button("另存为").on_hover_text("Ctrl + Shift + S").clicked() || (save && shift) {
                    action = Some(Action::SaveAs)
                }
                if self.dirty {
                    ui.colored_label(ACCENT, "已修改");
                }
            });
        });
        ui.add_space(10.);
        let old = self.document.clone();
        if keyboard && let Some(i) = self.selected {
            use egui::Key;
            if ui.input(|input| input.key_pressed(Key::Delete)) {
                self.document.layers.remove(i);
                self.selected = None;
            } else if duplicate {
                self.duplicate(i);
            } else {
                let step = if shift { 10. } else { 1. };
                let delta = |positive, negative| {
                    ui.input(|input| {
                        (input.num_presses(positive) as f64 - input.num_presses(negative) as f64) * step
                    })
                };
                let layer = &mut self.document.layers[i];
                layer.x += delta(Key::ArrowRight, Key::ArrowLeft);
                layer.y += delta(Key::ArrowDown, Key::ArrowUp);
            }
        }
        egui::SidePanel::left("layers")
            .resizable(false)
            .exact_width(164.)
            .frame(
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(24, 27, 32))
                    .inner_margin(10)
                    .corner_radius(10)
                    .stroke(Stroke::new(1_f32, Color32::from_rgb(45, 51, 60))),
            )
            .show_inside(ui, |ui| {
                ui.spacing_mut().button_padding = vec2(7., 5.);
                ui.horizontal(|ui| {
                    ui.strong(format!("图层 {}", self.document.layers.len()));
                    ui.menu_button("＋ 添加", |ui| {
                        for (kind, label) in KINDS {
                            if ui.button(label).clicked() {
                                self.add(kind);
                                ui.close_menu();
                            }
                        }
                    });
                });
                ui.separator();
                if ui
                    .selectable_label(self.selected.is_none(), "画布与背景")
                    .clicked()
                {
                    self.selected = None;
                }
                egui::ScrollArea::vertical()
                    .id_salt("layer-rows")
                    .max_height((ui.available_height() - 86.).max(80.))
                    .show(ui, |ui| {
                        for (i, l) in self.document.layers.iter_mut().enumerate().rev() {
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut l.visible, "");
                                if ui
                                    .add(
                                        egui::Button::new(&l.id)
                                            .selected(self.selected == Some(i))
                                            .truncate(),
                                    )
                                    .on_hover_text(&l.id)
                                    .clicked()
                                {
                                    self.selected = Some(i)
                                }
                            });
                        }
                    });
                if let Some(i) = self.selected {
                    ui.separator();
                    ui.horizontal(|ui| {
                        let layers = &mut self.document.layers;
                        if ui
                            .add_enabled(i + 1 < layers.len(), egui::Button::new("上移"))
                            .clicked()
                        {
                            layers.swap(i, i + 1);
                            self.selected = Some(i + 1);
                        }
                        if ui.add_enabled(i > 0, egui::Button::new("下移")).clicked() {
                            layers.swap(i, i - 1);
                            self.selected = Some(i - 1);
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui.button("复制").clicked() {
                            self.duplicate(i);
                        }
                        if ui.button("删除").clicked() {
                            self.document.layers.remove(i);
                            self.selected = None;
                        }
                    });
                }
            });
        egui::SidePanel::right("inspector")
            .exact_width(240.)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(24, 27, 32))
                    .inner_margin(10)
                    .corner_radius(10)
                    .stroke(Stroke::new(1_f32, Color32::from_rgb(45, 51, 60))),
            )
            .show_inside(ui, |ui| {
                egui::ScrollArea::vertical().id_salt("properties").show(ui, |ui| {
                    ui.set_width(216.);
                    ui.spacing_mut().text_edit_width = 204.;
                    ui.spacing_mut().button_padding = vec2(7., 6.);
                    ui.strong("主题名称");
                    ui.text_edit_singleline(&mut self.document.name);
                    ui.separator();
                    if let Some(i) = self.selected {
                        if inspector::layer(
                            ui,
                            &mut self.document.layers[i],
                            descriptors,
                            &mut self.binding_filter,
                        ) {
                            action = Some(Action::LayerImage(i))
                        }
                    } else if inspector::background(ui, &mut self.document.canvas.background) {
                        action = Some(Action::Background)
                    }
                });
            });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().button_padding = vec2(6., 4.);
            let before = self.live;
            ui.selectable_value(&mut self.live, true, "实时");
            ui.selectable_value(&mut self.live, false, "样例");
            if before != self.live {
                self.renderer.forget_history();
            }
            ui.checkbox(&mut self.snap, "吸附")
                .on_hover_text("对齐画布边缘和中心，按住 Alt 暂时关闭");
            ui.weak(format!(
                "{} × {}",
                self.document.canvas.width, self.document.canvas.height
            ));
            if self.live && !descriptors.is_empty() {
                let missing: Vec<_> = self
                    .document
                    .sensor_ids()
                    .into_iter()
                    .filter(|id| snapshot.find(id).is_none())
                    .collect();
                if !missing.is_empty() {
                    let reasons = missing
                        .iter()
                        .map(|id| {
                            let note = if descriptors.iter().any(|d| &d.id == id) {
                                "暂无读数"
                            } else {
                                "未识别，请重新绑定"
                            };
                            format!("{id} · {note}")
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    ui.colored_label(
                        Color32::from_rgb(255, 196, 115),
                        format!("{} 项缺读数", missing.len()),
                    )
                    .on_hover_text(reasons);
                }
            }
        });
        if old != self.document {
            self.last_preview = None;
        }
        if self.live {
            self.canvas(ui, snapshot);
        } else {
            self.canvas(ui, &SensorSnapshot::sample(snapshot.timestamp));
        }
        if old != self.document {
            self.commit(old);
            ui.ctx().request_repaint();
            self.group_drag = ui.input(|i| i.pointer.primary_down());
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.group_drag = false;
        }
        action
    }
    fn duplicate(&mut self, i: usize) {
        let mut layer = self.document.layers[i].clone();
        layer.x += 6.;
        layer.y += 6.;
        self.insert(layer);
    }
    fn canvas(&mut self, ui: &mut Ui, snapshot: &SensorSnapshot) {
        let bg = &self.document.canvas.background;
        let key = bg
            .asset
            .as_ref()
            .filter(|_| bg.kind == BackgroundKind::Image)
            .cloned();
        if self.media != key {
            self.media = key;
            self.media_error = None;
            let provider = self.media.as_ref().and_then(|s| {
                match opentrcc_media::create_provider(Path::new(s), self.renderer.base_directory()) {
                    Ok(provider) => provider,
                    Err(e) => {
                        self.media_error = Some(e.to_string());
                        None
                    }
                }
            });
            self.media_animated = provider.is_some();
            self.renderer.set_background_frames(provider);
            self.started = Instant::now();
        }
        let elapsed = self.started.elapsed();
        let stamp = (
            self.revision,
            snapshot.timestamp.timestamp_micros(),
            if self.animated() {
                elapsed.as_millis() / 50
            } else {
                0
            },
            self.live,
        );
        if self.last_preview != Some(stamp) || self.texture.is_none() {
            match self.renderer.render(&self.document, snapshot, elapsed) {
                Ok(frame) => {
                    texture(ui.ctx(), "editing", &mut self.texture, &frame);
                    self.last_preview = Some(stamp);
                }
                Err(e) => {
                    ui.colored_label(Color32::LIGHT_RED, e.to_string());
                    return;
                }
            }
        }
        let tex = self.texture.as_ref().unwrap();
        let id = tex.id();
        let size = tex.size_vec2();
        ui.vertical_centered(|ui| {
            ui.weak(egui::RichText::new("方向键微调   ·   Shift 加速   ·   Ctrl + D 复制").small());
        });
        if let Some(e) = &self.media_error {
            ui.colored_label(Color32::LIGHT_RED, e);
        }
        let room = ui.available_size() - Vec2::splat(30.);
        let scale = (room.x / size.x).min(room.y / size.y).max(0.1) * self.zoom;
        egui::ScrollArea::both()
            .id_salt("zoom")
            .drag_to_scroll(false)
            .show(ui, |ui| {
                let (space, _) =
                    ui.allocate_exact_size(room.max(size * scale) + Vec2::splat(24.), Sense::hover());
                let rect = Rect::from_center_size(space.center(), size * scale);
                let r = ui.interact(rect.expand(7.), ui.id().with("canvas"), Sense::click_and_drag());
                let painter = ui.painter();
                painter.image(
                    id,
                    rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                    Color32::WHITE,
                );
                let bounds = |l: &Layer| {
                    Rect::from_min_size(
                        rect.min + vec2(l.x as f32, l.y as f32) * scale,
                        vec2(l.w as f32, l.h as f32) * scale,
                    )
                };
                if (r.clicked() || r.drag_started())
                    && let Some(pos) = ui
                        .input(|i| i.pointer.press_origin())
                        .or_else(|| r.interact_pointer_pos())
                {
                    self.resizing = self
                        .selected
                        .is_some_and(|i| bounds(&self.document.layers[i]).max.distance(pos) < 10.);
                    if !self.resizing {
                        self.selected = self
                            .document
                            .layers
                            .iter()
                            .rposition(|l| l.visible && bounds(l).contains(pos));
                    }
                    self.drag_origin = self.selected.map(|i| {
                        let l = &self.document.layers[i];
                        (pos, [l.x, l.y, l.w, l.h])
                    });
                }
                if let Some(i) = self.selected {
                    let l = &mut self.document.layers[i];
                    if r.dragged()
                        && let Some((origin, [x, y, w, h])) = self.drag_origin
                        && let Some(pos) = r.interact_pointer_pos()
                    {
                        let delta = (pos - origin) / scale;
                        if self.resizing {
                            l.w = (w + delta.x as f64).clamp(1., 1920.);
                            l.h = (h + delta.y as f64).clamp(1., 1920.);
                        } else {
                            l.x = x + delta.x as f64;
                            l.y = y + delta.y as f64;
                            if self.snap && !ui.input(|i| i.modifiers.alt) {
                                let stroke = Stroke::new(1_f32, ACCENT);
                                if let Some(at) = snap_axis(&mut l.x, w, size.x as f64, 4. / scale as f64) {
                                    painter.vline(rect.left() + at as f32 * scale, rect.y_range(), stroke);
                                }
                                if let Some(at) = snap_axis(&mut l.y, h, size.y as f64, 4. / scale as f64) {
                                    painter.hline(rect.x_range(), rect.top() + at as f32 * scale, stroke);
                                }
                            }
                        }
                    }
                    let rect = bounds(l);
                    painter.rect_stroke(rect, 0, Stroke::new(1.5_f32, ACCENT), egui::StrokeKind::Outside);
                    painter.rect_filled(Rect::from_center_size(rect.max, Vec2::splat(10.)), 2, ACCENT);
                }
            });
    }
}

fn snap_axis(pos: &mut f64, size: f64, extent: f64, threshold: f64) -> Option<f64> {
    let (offset, guide) = [
        (0., 0.),
        ((extent - size) * 0.5, extent * 0.5),
        (extent - size, extent),
    ]
    .into_iter()
    .min_by(|a, b| (a.0 - *pos).abs().total_cmp(&(b.0 - *pos).abs()))?;
    if (*pos - offset).abs() > threshold {
        return None;
    }
    *pos = offset;
    Some(guide)
}
#[cfg(test)]
mod tests {
    #[test]
    fn snap_keeps_fractional_center_and_respects_distance() {
        let mut x = 108.;
        assert_eq!(snap_axis(&mut x, 101., 320., 2.), Some(160.));
        assert_eq!(x, 109.5);
        x = 30.;
        assert_eq!(snap_axis(&mut x, 101., 320., 2.), None);
        assert_eq!(x, 30.);
    }
    use super::*;
    #[test]
    fn undo_redo_clear_selection_and_cap_history() {
        let mut editor = Editor::new(ThemeDocument::default(), PathBuf::new());
        for _ in 0..55 {
            let old = editor.document.clone();
            editor.add(LayerKind::Text);
            editor.commit(old);
        }
        assert_eq!(editor.undo.len(), 50);
        editor.undo();
        assert_eq!(editor.selected, None);
        assert_eq!(editor.document.layers.len(), 54);
        editor.redo();
        assert_eq!(editor.document.layers.len(), 55);
        assert_ne!(editor.document.layers[0].id, editor.document.layers[1].id);
    }
}
