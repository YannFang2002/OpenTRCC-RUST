use egui::{ComboBox, DragValue, Slider, Ui};
use opentrcc_core::{ArgbColor, Background, BackgroundKind, Layer, LayerKind, SensorDescriptor};
fn color(ui: &mut Ui, title: &str, text: &mut String) {
    ui.horizontal(|ui| {
        ui.label(title);
        let c = ArgbColor::parse(Some(text), ArgbColor::WHITE);
        let mut rgba = [c.r, c.g, c.b, c.a];
        if ui.color_edit_button_srgba_unmultiplied(&mut rgba).changed() {
            let [r, g, b, a] = rgba;
            *text = ArgbColor { r, g, b, a }.to_css()
        }
        ui.add(egui::TextEdit::singleline(text).desired_width(98.));
    });
}
fn palette(ui: &mut Ui, colors: &mut Vec<String>) {
    if colors.is_empty() {
        colors.push("#50D4BE".into())
    }
    for (i, item) in colors.iter_mut().enumerate() {
        ui.push_id(i, |ui| color(ui, "颜色", item));
    }
    ui.horizontal(|ui| {
        if colors.len() < 8 && ui.small_button("加颜色").clicked() {
            colors.push("#203B54".into())
        }
        if colors.len() > 1 && ui.small_button("减颜色").clicked() {
            colors.pop();
        }
    });
}
fn choice(ui: &mut Ui, title: &str, value: &mut String, items: &[&str]) {
    ComboBox::from_label(title)
        .selected_text(value.as_str())
        .show_ui(ui, |ui| {
            for item in items {
                ui.selectable_value(value, item.to_string(), *item);
            }
        });
}
fn pair(ui: &mut Ui, t1: &str, x: &mut f64, t2: &str, y: &mut f64, min: f64) {
    ui.horizontal(|ui| {
        ui.add(DragValue::new(x).prefix(t1).range(min..=4096.).speed(0.5));
        ui.add(DragValue::new(y).prefix(t2).range(min..=4096.).speed(0.5));
    });
}
pub(super) fn background(ui: &mut Ui, bg: &mut Background) -> bool {
    let mut import = false;
    ui.strong("背景");
    ui.horizontal_wrapped(|ui| {
        for (kind, label) in [
            (BackgroundKind::Solid, "纯色"),
            (BackgroundKind::Gradient, "渐变"),
            (BackgroundKind::Image, "媒体"),
            (BackgroundKind::Procedural, "动态"),
        ] {
            ui.selectable_value(&mut bg.kind, kind, label);
        }
    });
    match bg.kind {
        BackgroundKind::Solid => {
            if bg.colors.is_empty() {
                bg.colors.push("#101215".into());
            }
            color(ui, "底色", &mut bg.colors[0]);
        }
        BackgroundKind::Gradient => {
            palette(ui, &mut bg.colors);
            ui.add(Slider::new(&mut bg.angle, 0.0..=360.0).text("角度"));
        }
        BackgroundKind::Procedural => {
            choice(
                ui,
                "效果",
                &mut bg.preset,
                &[
                    "aurora",
                    "waves",
                    "particles",
                    "stars",
                    "grid",
                    "plasma",
                    "rain",
                    "ronin",
                    "sprinter",
                ],
            );
            ui.add(Slider::new(&mut bg.speed, 0.0..=5.0).text("速度"));
            palette(ui, &mut bg.colors);
        }
        BackgroundKind::Image => {
            import = ui.button("导入图片、GIF 或视频").clicked();
            ui.text_edit_singleline(bg.asset.get_or_insert_with(String::new));
            choice(ui, "适配", &mut bg.fit, &["cover", "contain", "stretch", "tile"]);
            ui.add(Slider::new(&mut bg.zoom, 0.1..=5.0).text("倍率"));
            pair(ui, "X ", &mut bg.offset_x, "Y ", &mut bg.offset_y, -1920.);
            ui.add(Slider::new(&mut bg.dim, 0.0..=1.0).text("暗化"));
            ui.add(Slider::new(&mut bg.blur, 0.0..=15.0).text("模糊"));
        }
    }
    import
}
pub(super) fn layer(
    ui: &mut Ui,
    l: &mut Layer,
    descriptors: &[SensorDescriptor],
    filter: &mut String,
) -> bool {
    let mut import = false;
    ui.strong("图层属性");
    ui.text_edit_singleline(&mut l.id);
    pair(ui, "X ", &mut l.x, "Y ", &mut l.y, -1920.);
    pair(ui, "宽 ", &mut l.w, "高 ", &mut l.h, 1.);
    ui.add(Slider::new(&mut l.opacity, 0.0..=1.0).text("不透明度"));
    ui.separator();
    if matches!(
        l.kind,
        LayerKind::Text | LayerKind::Bar | LayerKind::Ring | LayerKind::Sparkline
    ) {
        let field = match l.kind {
            LayerKind::Text => &mut l.text,
            LayerKind::Sparkline => &mut l.source,
            _ => &mut l.value,
        };
        ui.text_edit_singleline(field);
        if !descriptors.is_empty() {
            let mut unknown = opentrcc_core::tokens(field)
                .iter()
                .map(|t| t.split(':').next().unwrap().trim().to_ascii_lowercase())
                .filter(|id| {
                    !id.is_empty() && id != "date" && id != "time" && !descriptors.iter().any(|d| d.id == *id)
                })
                .collect::<Vec<_>>();
            unknown.sort();
            unknown.dedup();
            for id in unknown {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!("未识别 · {id}")).color(egui::Color32::LIGHT_RED),
                    )
                    .truncate(),
                )
                .on_hover_text(&id);
                ComboBox::from_id_salt(("repair", &id))
                    .width(185.)
                    .selected_text("替换绑定并保留格式")
                    .show_ui(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(filter)
                                .hint_text("搜索名称或 ID")
                                .desired_width(195.),
                        );
                        let query = filter.trim().to_lowercase();
                        for d in descriptors {
                            if (!d.id.contains(&query) && !d.name.to_lowercase().contains(&query))
                                || (l.kind != LayerKind::Text
                                    && matches!(
                                        d.id.as_str(),
                                        "fps.process" | "fps.reason" | "app.foreground"
                                    ))
                            {
                                continue;
                            }
                            if ui.selectable_label(false, &d.name).on_hover_text(&d.id).clicked() {
                                replace_binding(field, &id, &d.id);
                                filter.clear();
                                ui.close_menu();
                            }
                        }
                    });
            }
        }
        ComboBox::from_id_salt("binding")
            .width(185.)
            .selected_text(if l.kind == LayerKind::Text {
                "插入传感器"
            } else {
                "绑定传感器"
            })
            .show_ui(ui, |ui| {
                ui.set_min_width(218.);
                ui.add(
                    egui::TextEdit::singleline(filter)
                        .hint_text("搜索名称、分类或绑定 ID")
                        .desired_width(200.),
                );
                let query = filter.trim().to_lowercase();
                if l.kind == LayerKind::Text {
                    for (label, token) in [("时间", "{time:HH:mm:ss}"), ("日期", "{date:yyyy-MM-dd}")] {
                        if ui.button(label).clicked() {
                            field.push_str(token);
                            ui.close_menu();
                        }
                    }
                }
                let mut found = 0;
                for d in descriptors {
                    if !query.is_empty()
                        && !d.id.contains(&query)
                        && !d.name.to_lowercase().contains(&query)
                        && !d.category.to_lowercase().contains(&query)
                    {
                        continue;
                    }
                    if l.kind != LayerKind::Text
                        && matches!(d.id.as_str(), "fps.process" | "fps.reason" | "app.foreground")
                    {
                        continue;
                    }
                    found += 1;
                    if ui.selectable_label(false, &d.name).on_hover_text(&d.id).clicked() {
                        let token = format!("{{{}}}", d.id);
                        if l.kind == LayerKind::Text {
                            field.push_str(&token)
                        } else {
                            *field = token
                        }
                        filter.clear();
                        ui.close_menu();
                    }
                }
                if found == 0 {
                    ui.weak("无匹配传感器");
                }
            });
        if l.kind != LayerKind::Text {
            pair(ui, "最小 ", &mut l.min, "最大 ", &mut l.max, -4096.);
        }
    }
    match l.kind {
        LayerKind::Text => {
            ui.checkbox(&mut l.hide_when_missing, "没有数据时隐藏");
            ui.checkbox(&mut l.shadow, "文字阴影");
            color(ui, "文字", &mut l.color);
            ui.label("字体");
            ui.text_edit_singleline(&mut l.font.family);
            ui.add(Slider::new(&mut l.font.size, 4.0..=120.).text("字号"));
            ui.add(
                Slider::new(&mut l.font.weight, 100..=900)
                    .step_by(100.)
                    .text("字重"),
            );
            ui.add(Slider::new(&mut l.font.letter_spacing, -4.0..=12.).text("字距"));
            choice(ui, "水平", &mut l.align, &["left", "center", "right"]);
            choice(ui, "垂直", &mut l.vertical_align, &["top", "middle", "bottom"]);
        }
        LayerKind::Bar | LayerKind::Rect => {
            color(ui, "填充", &mut l.fill);
            ui.add(Slider::new(&mut l.radius, 0.0..=80.).text("圆角"));
            if l.kind == LayerKind::Bar {
                color(ui, "轨道", &mut l.track);
                choice(ui, "方向", &mut l.orientation, &["horizontal", "vertical"]);
            }
        }
        LayerKind::Ring => {
            palette(ui, &mut l.fills);
            color(ui, "轨道", &mut l.track);
            ui.add(Slider::new(&mut l.thickness, 0.5..=60.).text("粗细"));
            ui.add(Slider::new(&mut l.start_angle, 0.0..=360.).text("起点"));
            ui.add(Slider::new(&mut l.sweep_angle, 1.0..=360.).text("范围"));
            choice(ui, "端点", &mut l.cap, &["round", "butt"]);
        }
        LayerKind::Sparkline => {
            color(ui, "线条", &mut l.stroke);
            color(ui, "填充", &mut l.fill);
            ui.checkbox(&mut l.smooth, "平滑折线");
            ui.add(Slider::new(&mut l.line_width, 0.5..=16.).text("线宽"));
            ui.add(Slider::new(&mut l.samples, 2..=600).text("历史样本"));
        }
        LayerKind::Image => {
            import = ui.button("选择图片").clicked();
            ui.text_edit_singleline(&mut l.asset);
            choice(ui, "适配", &mut l.fit, &["contain", "cover", "stretch", "tile"]);
            let mut tint = l.tint.is_some();
            if ui.checkbox(&mut tint, "着色").changed() {
                l.tint = tint.then(|| "#FFFFFF".into())
            }
            if let Some(text) = &mut l.tint {
                color(ui, "颜色", text)
            }
        }
    }
    import
}

// Replace exact token names only. Literal braces and the original format string survive.
fn replace_binding(field: &mut String, old: &str, new: &str) {
    let ranges = opentrcc_core::tokens(field)
        .into_iter()
        .filter_map(|token| {
            let id = token.split(':').next()?.trim();
            let start = id.as_ptr() as usize - field.as_ptr() as usize;
            id.eq_ignore_ascii_case(old).then_some(start..start + id.len())
        })
        .collect::<Vec<_>>();
    for range in ranges.into_iter().rev() {
        field.replace_range(range, new);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn repair_keeps_formats_literals_and_similar_ids() {
        let mut text = "温度 { LHM.GPU.5.X:0'°C'} {{lhm.gpu.5.x}} {lhm.gpu.5.xy} {lhm.gpu.5.x}".to_string();
        super::replace_binding(&mut text, "lhm.gpu.5.x", "gpu.temp.core");
        assert_eq!(
            text,
            "温度 { gpu.temp.core:0'°C'} {{lhm.gpu.5.x}} {lhm.gpu.5.xy} {gpu.temp.core}"
        );
    }
}
