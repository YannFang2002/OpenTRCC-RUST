use super::*;
use opentrcc_core::SensorSnapshot;
use std::collections::VecDeque;
#[derive(Default)]
pub(super) struct Trends {
    time: Option<i64>,
    history: [VecDeque<Option<f32>>; 3],
}
const METRICS: [(&str, &str, &str, Color32); 3] = [
    ("CPU 负载", "cpu.load.total", "cpu.temp.package", ACCENT),
    ("GPU 负载", "gpu.load.core", "gpu.temp.core", BLUE),
    ("内存占用", "mem.load", "mem.used.gb", GOLD),
];
impl Trends {
    fn collect(&mut self, s: &SensorSnapshot) {
        let time = s.timestamp.timestamp_millis();
        if self.time == Some(time) {
            return;
        }
        if self.time.is_some_and(|t| time - t > 3000 || time < t) {
            *self = Self::default();
        }
        self.time = Some(time);
        for (series, (_, key, _, _)) in self.history.iter_mut().zip(METRICS) {
            if series.len() == 60 {
                series.pop_front();
            }
            series.push_back(s.find(key).and_then(|v| v.number).map(|f| f as f32));
        }
    }
    fn graph(&self, ui: &mut Ui, i: usize, color: Color32) {
        let (rect, hover) = ui.allocate_exact_size(vec2(ui.available_width(), 32.), egui::Sense::hover());
        let p = ui.painter();
        let rect = rect.shrink(3.);
        for f in [0., 0.5, 1.] {
            p.hline(
                rect.x_range(),
                rect.top() + f * rect.height(),
                egui::Stroke::new(1_f32, BORDER),
            );
        }
        let points = &self.history[i];
        let mut last = None;
        for (j, v) in points.iter().enumerate() {
            let Some(v) = v else {
                last = None;
                continue;
            };
            let x = rect.right()
                - rect.width() * (points.len() - j - 1) as f32
                    / (points.len().saturating_sub(1).max(12) as f32);
            let at = egui::pos2(x, rect.bottom() - v.clamp(0., 100.) * rect.height() / 100.);
            if let Some(old) = last {
                p.line_segment([old, at], egui::Stroke::new(1.8_f32, color));
            }
            last = Some(at);
        }
        if let Some(end) = last {
            p.circle_filled(end, 2.8, color);
        }
        let data: Vec<_> = points.iter().flatten().copied().collect();
        if !data.is_empty() {
            hover.on_hover_text(format!(
                "近 {} 次采样  ·  平均 {:.1}%  ·  峰值 {:.1}%",
                data.len(),
                data.iter().sum::<f32>() / data.len() as f32,
                data.iter().copied().fold(0., f32::max)
            ));
        }
    }
}
pub(super) fn badge(ui: &mut Ui, label: &str, color: Color32) {
    egui::Frame::new()
        .fill(color.gamma_multiply(0.12))
        .inner_margin(egui::Margin::symmetric(9, 4))
        .corner_radius(7)
        .show(ui, |ui| {
            ui.label(RichText::new(label).size(13.).color(color));
        });
}
pub(super) fn card() -> egui::Frame {
    egui::Frame::new()
        .fill(SURFACE)
        .corner_radius(12)
        .inner_margin(16)
        .stroke(egui::Stroke::new(1_f32, BORDER))
}
pub(super) fn primary(ui: &mut Ui, label: &str) -> bool {
    ui.add(
        egui::Button::new(RichText::new(label).strong().color(BG))
            .fill(ACCENT)
            .min_size(vec2(106., 35.))
            .corner_radius(8),
    )
    .clicked()
}
fn read(s: &SensorSnapshot, id: &str) -> String {
    s.find(id)
        .map(|v| {
            format!(
                "{}{}",
                v.display(""),
                if v.is_missing() { "" } else { v.unit.as_str() }
            )
        })
        .unwrap_or_else(|| "—".into())
}
fn pair(ui: &mut Ui, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.colored_label(SOFT, label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(egui::Label::new(value).truncate()).on_hover_text(value);
        });
    });
}
impl Desktop {
    pub(super) fn nav(&mut self, ui: &mut Ui, compact: bool) {
        ui.add_space(10.);
        ui.horizontal(|ui| {
            if compact {
                ui.add_space(8.);
            }
            ui.image((self.icon.as_ref().unwrap().id(), vec2(31., 31.)));
            if compact {
                return;
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                ui.label(RichText::new("OpenTRCC").size(19.).strong());
                ui.label(
                    RichText::new(concat!("RUST   /   ", env!("CARGO_PKG_VERSION")))
                        .size(11.)
                        .color(ACCENT),
                );
            });
        });
        ui.add_space(if compact { 10. } else { 33. });
        for (i, name) in PAGES.iter().enumerate() {
            if i == 4 {
                ui.add_space(12.);
                ui.separator();
                ui.add_space(8.);
            }
            let on = self.page == i;
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 43.), egui::Sense::click());
            let paint = ui.painter();
            if on || r.hovered() {
                paint.rect_filled(rect, 8, if on { Color32::from_rgb(29, 57, 57) } else { BORDER });
            }
            if on {
                paint.rect_filled(
                    egui::Rect::from_center_size(rect.left_center() + vec2(2., 0.), vec2(3., 20.)),
                    2,
                    ACCENT,
                );
            }
            let color = if on { ACCENT } else { SOFT };
            let center = if compact {
                rect.center()
            } else {
                rect.left_center() + vec2(20., 0.)
            };
            let stroke = egui::Stroke::new(1.6_f32, color);
            let line = |a, b| paint.line_segment([center + a, center + b], stroke);
            match i {
                0 => {
                    paint.rect_stroke(
                        egui::Rect::from_center_size(center - vec2(0., 2.), vec2(17., 12.)),
                        2,
                        stroke,
                        egui::StrokeKind::Inside,
                    );
                    line(vec2(-5., 7.), vec2(5., 7.));
                }
                1 => {
                    for x in [-4.5, 4.5] {
                        for y in [-4.5, 4.5] {
                            paint.rect_stroke(
                                egui::Rect::from_center_size(center + vec2(x, y), Vec2::splat(7.)),
                                1,
                                stroke,
                                egui::StrokeKind::Inside,
                            );
                        }
                    }
                }
                2 => {
                    for (y, x) in [(-6., 3.), (0., -4.), (6., 2.)] {
                        line(vec2(-8., y), vec2(x - 2., y));
                        line(vec2(x + 2., y), vec2(8., y));
                        paint.circle_stroke(center + vec2(x, y), 2., stroke);
                    }
                }
                3 => {
                    paint.add(egui::Shape::line(
                        vec![
                            center + vec2(-9., 1.),
                            center + vec2(-5., 1.),
                            center + vec2(-2., -7.),
                            center + vec2(2., 7.),
                            center + vec2(5., -1.),
                            center + vec2(9., -1.),
                        ],
                        stroke,
                    ));
                }
                4 => {
                    paint.circle_stroke(center, 3., stroke);
                    paint.circle_stroke(center, 7., stroke);
                    for k in 0..8 {
                        let dir = Vec2::angled(k as f32 * std::f32::consts::FRAC_PI_4);
                        line(dir * 7., dir * 9.);
                    }
                }
                _ => {
                    for y in [-5., 0., 5.] {
                        line(vec2(-7., y), vec2(if y > 0. { 3. } else { 7. }, y));
                    }
                }
            }
            let r = if compact {
                r.on_hover_text(*name)
            } else {
                paint.text(
                    rect.left_center() + vec2(44., 0.),
                    egui::Align2::LEFT_CENTER,
                    name,
                    egui::FontId::proportional(16.),
                    color,
                );
                r
            };
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.switch(i);
            }
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            let size = vec2(ui.available_width(), 32.);
            if compact {
                ui.spacing_mut().button_padding = vec2(4., 4.);
                if ui
                    .add_sized(size, egui::Button::new("退出").frame(false))
                    .clicked()
                {
                    self.close();
                }
                if self.tray.is_some()
                    && ui
                        .add_sized(size, egui::Button::new("收起"))
                        .on_hover_text("收起到托盘")
                        .clicked()
                {
                    self.hide();
                }
                return;
            }
            if ui
                .add_sized(
                    size,
                    egui::Button::new(RichText::new("退出程序").color(SOFT)).frame(false),
                )
                .clicked()
            {
                self.close();
            }
            if self.tray.is_some() && ui.add_sized(size, egui::Button::new("收起到托盘")).clicked() {
                self.hide();
            }
            ui.separator();
            if let Some((_, mem)) = &self.memory {
                ui.label(
                    RichText::new(format!("工作集  {:.1} MiB", mem.ws))
                        .color(SOFT)
                        .small(),
                )
                .on_hover_text(format!(
                    "主进程工作集 {:.1} MiB\n私有提交 {:.1} MiB\n句柄 {} 个",
                    mem.ws, mem.private, mem.handles
                ));
            }
            let health = self.client.health();
            ui.colored_label(
                if health.connected { ACCENT } else { SOFT },
                if health.connected {
                    "●  PM53 已连接"
                } else if self.streaming {
                    "●  等待设备"
                } else {
                    "○  仅本机预览"
                },
            );
        });
    }
    pub(super) fn stream_button(&mut self, ui: &mut Ui) {
        if primary(
            ui,
            if self.streaming {
                "停止推送"
            } else {
                "开始推送"
            },
        ) {
            self.stream(!self.streaming);
        }
    }
    pub(super) fn overview(&mut self, ui: &mut Ui) {
        let readings = self.client.readings();
        let s = &readings.snapshot;
        self.trends.collect(s);
        let health = self.client.health();
        egui::ScrollArea::vertical().show(ui, |ui| {
            let available = ui.available_width();
            let w = ((available - 370.).min((ui.available_height() - 286.) * 1.333)).clamp(320., 560.);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(w + 34.);
                    card().show(ui, |ui| {
                        ui.set_width(w);
                        ui.horizontal(|ui| {
                            ui.strong("实时预览");
                            badge(
                                ui,
                                if health.animated { "动态" } else { "静态" },
                                if health.animated { BLUE } else { SOFT },
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.small(format!(
                                    "{} × {}  px",
                                    self.active.doc.canvas.width, self.active.doc.canvas.height
                                ));
                            });
                        });
                        if let Some(frame) = self.client.frame()
                            && self
                                .last_frame
                                .as_ref()
                                .is_none_or(|old| !Arc::ptr_eq(old, &frame))
                        {
                            opentrcc_editor::texture(ui.ctx(), "live", &mut self.texture, &frame);
                            self.last_frame = Some(frame);
                        }
                        let (bounds, _) = ui.allocate_exact_size(vec2(w, w * 0.75), egui::Sense::hover());
                        ui.painter().rect_filled(bounds, 6, BG);
                        if let Some(tex) = &self.texture {
                            let size = tex.size_vec2();
                            let scale = (w / size.x).min(bounds.height() / size.y);
                            let dst = egui::Rect::from_center_size(bounds.center(), size * scale);
                            ui.painter().image(
                                tex.id(),
                                dst,
                                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                                Color32::WHITE,
                            );
                        } else {
                            ui.painter().text(
                                bounds.center(),
                                egui::Align2::CENTER_CENTER,
                                "等待预览",
                                egui::FontId::proportional(16.),
                                SOFT,
                            );
                        }
                        ui.horizontal(|ui| {
                            ui.add_sized(
                                [ui.available_width() - 183., 30.],
                                egui::Label::new(RichText::new(&self.active.doc.name).size(17.).strong())
                                    .truncate()
                                    .halign(egui::Align::Min),
                            )
                            .on_hover_text(&self.active.doc.name);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.button("更换主题").clicked() {
                                    self.switch(1)
                                }
                                if ui.button("编辑").clicked() {
                                    self.request_edit(self.active.as_ref().clone());
                                }
                            });
                        });
                    });
                });
                ui.vertical(|ui| {
                    let width = ui.available_width() - 36.;
                    card().show(ui, |ui| {
                        ui.set_width(width);
                        ui.horizontal(|ui| {
                            ui.strong("设备与输出");
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                badge(
                                    ui,
                                    if self.simulated {
                                        "模拟"
                                    } else if health.connected {
                                        "已连接"
                                    } else if self.streaming {
                                        "重连中"
                                    } else {
                                        "未推送"
                                    },
                                    if !self.streaming {
                                        SOFT
                                    } else if !health.connected {
                                        GOLD
                                    } else {
                                        ACCENT
                                    },
                                );
                            });
                        });
                        ui.separator();
                        pair(ui, "目标屏幕", "Thermalright  PM53");
                        pair(ui, "连接方式", "USB HID  /  RGB565");
                        pair(ui, "累计推送", &format!("{} 帧", health.sent));
                        pair(
                            ui,
                            if self.streaming {
                                "上帧处理耗时"
                            } else {
                                "预览渲染耗时"
                            },
                            &format!("{:.2} ms", health.frame_ms),
                        );
                        ui.add_space(6.);
                        ui.colored_label(
                            if health.connected { ACCENT } else { SOFT },
                            if !self.streaming && health.status == "未推送" {
                                if self.safe_preview {
                                    "安全预览期间不会连接 USB 设备。"
                                } else {
                                    "推送前请先退出正在使用小屏的客户端。"
                                }
                            } else {
                                &health.status
                            },
                        );
                        if self.streaming
                            && !health.connected
                            && !self.safe_preview
                            && ui.button("立即重试").clicked()
                        {
                            self.client.retry();
                        }
                    });
                    card().show(ui, |ui| {
                        ui.set_width(width);
                        let enabled = self.settings.show_fps && !self.safe_preview;
                        let problem = readings
                            .sources
                            .iter()
                            .find(|s| s.id == "fps")
                            .and_then(|s| s.reason.as_deref());
                        ui.horizontal(|ui| {
                            ui.strong("游戏帧率");
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                badge(
                                    ui,
                                    if self.safe_preview {
                                        "预览暂停"
                                    } else if !enabled {
                                        "采集关闭"
                                    } else if problem.is_some() {
                                        "等待重试"
                                    } else if s.find("fps.current").is_none() {
                                        "等待画面"
                                    } else {
                                        "PresentMon"
                                    },
                                    if enabled && problem.is_some() { GOLD } else { BLUE },
                                );
                            });
                        });
                        ui.separator();
                        ui.columns(2, |cols| {
                            for (column, (title, id)) in cols
                                .iter_mut()
                                .zip([("当前 FPS", "fps.current"), ("1% Low", "fps.low1")])
                            {
                                column.colored_label(SOFT, title);
                                column.label(
                                    RichText::new(
                                        s.find(id).map(|v| v.display("0")).unwrap_or_else(|| "—".into()),
                                    )
                                    .size(26.)
                                    .strong(),
                                );
                            }
                        });
                        if self.safe_preview {
                            ui.colored_label(SOFT, "安全预览期间不启动 PresentMon。");
                        } else if enabled {
                            let process = read(s, "fps.process");
                            pair(
                                ui,
                                "目标",
                                if process == "—" {
                                    self.settings.pinned_process.as_deref().unwrap_or("跟随前台应用")
                                } else {
                                    &process
                                },
                            );
                            if let Some(reason) = problem.or_else(|| s.find("fps.reason")?.text.as_deref()) {
                                ui.add(
                                    egui::Label::new(RichText::new(reason).small().color(GOLD)).truncate(),
                                )
                                .on_hover_text(reason);
                            }
                        } else if ui.link("在设置中启用 PresentMon").clicked() {
                            self.switch(4);
                        }
                    });
                    if let Some(reason) = readings
                        .sources
                        .iter()
                        .find(|src| src.id == "amd-cpu")
                        .and_then(|src| src.reason.as_deref())
                    {
                        ui.horizontal_wrapped(|ui| {
                            ui.colored_label(
                                GOLD,
                                if !self.hardware {
                                    "硬件遥测已关闭，温度和功耗暂不显示。"
                                } else {
                                    "CPU 温度暂不可用"
                                },
                            )
                            .on_hover_text(reason);
                            if self.hardware && ui.link("查看采集状态").clicked() {
                                self.switch(3);
                            }
                        });
                    }
                });
            });
            ui.add_space(4.);
            ui.columns(3, |cols| {
                for (i, (title, key, extra, color)) in METRICS.into_iter().enumerate() {
                    card().inner_margin(14).show(&mut cols[i], |ui| {
                        ui.set_width((available - 18.) / 3. - 31.);
                        ui.spacing_mut().item_spacing.y = 5.;
                        pair(ui, title, &read(s, extra));
                        ui.label(RichText::new(read(s, key)).color(color).size(27.).strong());
                        self.trends.graph(ui, i, color);
                    });
                }
            });
        });
    }
    pub(super) fn sensors(&mut self, ui: &mut Ui) {
        let r = self.client.readings();
        let usable = r
            .descriptors
            .iter()
            .filter(|d| r.snapshot.find(&d.id).is_some())
            .count();
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text("搜索名称、来源或绑定 ID")
                    .desired_width(218.),
            );
            ui.checkbox(&mut self.available_only, "仅显示有读数的项");
            badge(ui, &format!("{usable} / {} 项可用", r.descriptors.len()), ACCENT);
        });
        ui.horizontal_wrapped(|ui| {
            for value in ["", "CPU", "GPU", "内存", "网络", "磁盘", "系统", "帧率"] {
                ui.selectable_value(
                    &mut self.category,
                    value.into(),
                    if value.is_empty() { "全部" } else { value },
                );
            }
        });
        ui.horizontal_wrapped(|ui| {
            for src in &r.sources {
                let color = if src.reason.is_none() {
                    ACCENT
                } else if src.id == "fps" && (!self.settings.show_fps || self.safe_preview) {
                    SOFT
                } else {
                    GOLD
                };
                let status = if src.reason.is_none() {
                    "就绪"
                } else if src.id == "fps" && (!self.settings.show_fps || self.safe_preview) {
                    "关闭"
                } else {
                    "不可用"
                };
                ui.scope(|ui| badge(ui, &format!("{}  ·  {status}", src.name), color))
                    .response
                    .on_hover_text(src.reason.as_deref().unwrap_or("采集正常"));
            }
        });
        let query = self.filter.trim().to_lowercase();
        let rows: Vec<_> = r
            .descriptors
            .iter()
            .filter(|d| {
                (self.category.is_empty() || self.category == d.category)
                    && (!self.available_only || r.snapshot.find(&d.id).is_some())
                    && (query.is_empty()
                        || d.id.contains(&query)
                        || d.name.to_lowercase().contains(&query)
                        || d.source.contains(&query))
            })
            .collect();
        let row = |ui: &mut Ui, values: [&str; 4], header: bool| -> bool {
            let w = ui.available_width() - 28.;
            let mut clicked = false;
            ui.horizontal(|ui| {
                for (i, text) in values.iter().enumerate() {
                    let mut label = RichText::new(*text).color(if header || i == 2 {
                        SOFT
                    } else if i == 1 && *text != "—" {
                        ACCENT
                    } else if i == 3 {
                        BLUE
                    } else {
                        Color32::from_rgb(220, 229, 241)
                    });
                    if header {
                        label = label.small().strong();
                    }
                    let copy = i == 3 && !header;
                    let widget = egui::Label::new(label)
                        .truncate()
                        .halign(egui::Align::Min)
                        .sense(if copy {
                            egui::Sense::click()
                        } else {
                            egui::Sense::hover()
                        });
                    let response = ui
                        .add_sized([w * [0.30, 0.22, 0.15, 0.33][i], 30.], widget)
                        .on_hover_text(*text);
                    if copy {
                        clicked = response.on_hover_cursor(egui::CursorIcon::Copy).clicked();
                    }
                }
            });
            clicked
        };
        card().inner_margin(12).show(ui, |ui| {
            ui.set_width(ui.available_width());
            row(ui, ["传感器", "当前值", "数据源", "绑定 ID   /   点击复制"], true);
            ui.separator();
            if rows.is_empty() {
                ui.weak(if r.descriptors.is_empty() {
                    "正在等待首次采样…"
                } else {
                    "没有匹配结果"
                });
            }
            egui::ScrollArea::vertical()
                .id_salt(("sensors", &query, &self.category, self.available_only))
                .show_rows(ui, 30., rows.len(), |ui, range| {
                    for i in range {
                        let d = rows[i];
                        let token = format!("{{{}}}", d.id);
                        if row(ui, [&d.name, &read(&r.snapshot, &d.id), &d.source, &token], false) {
                            ui.ctx().copy_text(token);
                            self.notify("已复制传感器绑定");
                        }
                    }
                });
        });
    }
}
use egui::Vec2;
