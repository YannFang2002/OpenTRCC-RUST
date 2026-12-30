use super::views::card;
use super::*;
impl Desktop {
    pub(super) fn settings_page(&mut self, ui: &mut Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.strong("启动与托盘");
                ui.separator();
                let mut auto = self.settings.auto_start;
                if ui
                    .add_enabled(
                        !self.safe_preview,
                        egui::Checkbox::new(&mut auto, "登录 Windows 后启动 OpenTRCC Rust"),
                    )
                    .changed()
                {
                    match platform::set_autostart(auto) {
                        Ok(()) => {
                            self.settings.auto_start = auto;
                            self.persist();
                        }
                        Err(e) => self.notify(format!("修改启动项失败 · {e}")),
                    }
                }
                if ui
                    .checkbox(&mut self.settings.start_in_tray, "启动时收起到托盘")
                    .changed()
                {
                    self.persist();
                }
                if ui
                    .checkbox(
                        &mut self.settings.start_streaming_on_launch,
                        "下次启动后自动推送到小屏",
                    )
                    .changed()
                {
                    self.persist();
                }
                ui.colored_label(
                    SOFT,
                    "新版使用当前用户的独立启动项。旧版开机任务保持原样，两端同时推送会争用设备。",
                );
            });
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.strong("采集与权限");
                ui.separator();
                if ui
                    .add_enabled(
                        !self.safe_preview,
                        egui::Checkbox::new(&mut self.settings.show_fps, "启用 PresentMon 游戏帧率采集"),
                    )
                    .changed()
                {
                    self.persist();
                    self.configure();
                }
                ui.small(if self.safe_preview {
                    "安全预览期间暂停帧率采集。"
                } else {
                    "概览可独立查看 FPS 和 1% Low。收起后仅在推送主题使用帧率时采集。"
                });
                ui.horizontal(|ui| {
                    ui.label("固定进程");
                    ui.add(egui::TextEdit::singleline(&mut self.pinned).hint_text("留空跟随前台应用"));
                    let picker = egui::ComboBox::from_id_salt("process-picker")
                        .width(160.)
                        .selected_text("从窗口选择")
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(self.pinned.is_empty(), "跟随前台应用")
                                .clicked()
                            {
                                self.pinned.clear();
                                ui.close_menu();
                            }
                            for name in &self.process_list {
                                if ui.selectable_label(name == &self.pinned, name).clicked() {
                                    self.pinned = name.clone();
                                    ui.close_menu();
                                }
                            }
                        });
                    if picker.response.clicked() {
                        self.process_list = platform::window_processes();
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("优先显卡");
                    ui.add(egui::TextEdit::singleline(&mut self.gpu).hint_text("留空优先 AMD 独立显卡"));
                });
                ui.horizontal(|ui| {
                    if ui.button("保存采集选项").clicked() {
                        let nonempty = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_owned());
                        self.settings.pinned_process = nonempty(&self.pinned);
                        self.settings.gpu_name = nonempty(&self.gpu);
                        self.persist();
                        self.configure();
                        self.notify("采集选项已保存");
                    }
                    if let Some(gpu) = &self.client.readings().gpu {
                        ui.colored_label(SOFT, gpu);
                    }
                });
                if platform::elevated() {
                    ui.label("当前以管理员身份运行");
                } else if !self.safe_preview && ui.button("以管理员身份重新启动").clicked() {
                    match platform::restart_as_admin() {
                        Ok(()) => self.close(),
                        Err(e) => self.notify(e.to_string()),
                    }
                }
                ui.colored_label(
                    SOFT,
                    "CPU 温度与封装功耗依赖已安装的 PawnIO 驱动。帧率和部分硬件指标可能需要管理员权限。",
                );
            });
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.strong("旧版主题迁移");
                ui.separator();
                ui.label(
                    "会先读取旧用户目录，再补充安装目录的主题。保留旧文件，跳过已有主题和旧版删除标记。",
                );
                ui.horizontal(|ui| {
                    ui.label("旧版安装目录");
                    ui.add(egui::TextEdit::singleline(&mut self.legacy).desired_width(340.));
                });
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(self.job.is_none(), egui::Button::new("检查可导入主题"))
                        .clicked()
                    {
                        self.start_migration(true);
                    }
                    if ui.button("打开新版数据目录").clicked()
                        && let Err(e) = platform::open_directory(&self.data)
                    {
                        self.notify(e.to_string());
                    }
                });
                ui.add(
                    egui::Label::new(
                        RichText::new(if self.smoke.is_some() {
                            "独立测试目录".to_owned()
                        } else {
                            self.data.display().to_string()
                        })
                        .small()
                        .color(SOFT),
                    )
                    .truncate(),
                );
            });
        });
    }
    pub(super) fn logs(&mut self, ui: &mut Ui) {
        let h = self.client.health();
        let text = format!(
            "OpenTRCC Rust {}\n{}\n{} · 渲染 {} 帧 · 推送 {} 帧 · 连接异常 {} 次\n{}",
            env!("CARGO_PKG_VERSION"),
            self.active.doc.name,
            h.status,
            h.rendered,
            h.sent,
            h.retries,
            self.client
                .readings()
                .sources
                .iter()
                .map(|src| format!("{}  {}", src.name, src.reason.as_deref().unwrap_or("就绪")))
                .collect::<Vec<_>>()
                .join("\n")
        );
        let lines = self.log.lines();
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.strong("运行诊断");
                if let Some((_, m)) = &self.memory {
                    views::badge(ui, &format!("工作集 {:.1} MiB", m.ws), ACCENT);
                    views::badge(ui, &format!("私有提交 {:.1} MiB", m.private), BLUE);
                    views::badge(ui, &format!("{} 个句柄", m.handles), SOFT);
                }
            });
            ui.separator();
            ui.label(&text);
            ui.horizontal(|ui| {
                if ui.button("复制诊断信息").clicked() {
                    ui.ctx().copy_text(format!("{text}\n\n{}", lines.join("\n")));
                    self.notify("诊断信息已复制");
                }
                if ui.button("打开日志目录").clicked()
                    && let Err(e) = platform::open_directory(&self.data.join("logs"))
                {
                    self.notify(e.to_string());
                }
            });
        });
        ui.horizontal(|ui| {
            ui.strong("本次运行");
            ui.add(
                egui::TextEdit::singleline(&mut self.log_filter)
                    .hint_text("搜索日志")
                    .desired_width(228.),
            );
            ui.weak(format!("{} 条记录", lines.len()));
        });
        let query = self.log_filter.trim().to_lowercase();
        egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
            for line in lines.iter().filter(|line| line.to_lowercase().contains(&query)) {
                let color = if line.contains("失败") || line.contains("异常") {
                    GOLD
                } else {
                    SOFT
                };
                ui.add(egui::Label::new(RichText::new(line).color(color)).selectable(true));
            }
        });
    }
}
