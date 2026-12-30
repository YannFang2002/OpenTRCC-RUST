use super::views::card;
use super::*;
use anyhow::{Context as _, Result, ensure};
use opentrcc_editor::Action;
use opentrcc_runtime::{atomic_write, migrate_with_removed};
use std::{fs, path::Path, thread::JoinHandle};

impl Desktop {
    pub(super) fn themes(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if super::views::primary(ui, "＋ 新建主题") {
                self.request_edit(ThemeEntry {
                    doc: ThemeDocument {
                        name: "我的主题".into(),
                        id: self.library.new_id("我的主题"),
                        ..Default::default()
                    },
                    base: self.library.user.clone(),
                    file: None,
                });
            }
            if ui.button("刷新").clicked() {
                self.reload()
            }
            if ui.button("打开目录").clicked()
                && let Err(e) = platform::open_directory(&self.library.user)
            {
                self.notify(e.to_string());
            }
            let draft = self.data.join("draft.json");
            if draft.exists() && ui.button("恢复草稿").clicked() {
                match ThemeEntry::open(&draft) {
                    Ok(mut e) => {
                        e.base = self.library.user.clone();
                        self.request_edit(e);
                    }
                    Err(e) => self.notify(e.to_string()),
                }
            }
            if ui
                .add_enabled(self.job.is_none(), egui::Button::new("从旧版导入"))
                .clicked()
            {
                self.start_migration(true);
            }
            if !self.library.errors.is_empty() {
                ui.colored_label(egui::Color32::LIGHT_RED, "部分主题加载失败，详见日志");
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.theme_query)
                    .hint_text("搜索主题名称或 ID")
                    .desired_width(202.),
            );
            for (n, name) in ["全部", "动态", "静态", "自定义"].into_iter().enumerate() {
                ui.selectable_value(&mut self.theme_group, n, name);
            }
        });
        let query = self.theme_query.trim().to_lowercase();
        let dynamic = |e: &ThemeEntry| {
            e.doc.animated()
                || (e.doc.canvas.background.kind == opentrcc_core::BackgroundKind::Image
                    && e.doc.canvas.background.asset.as_deref().is_some_and(|s| {
                        let s = s.to_ascii_lowercase();
                        s.ends_with(".gif") || s.ends_with("meta.json")
                    }))
        };
        let entries: Vec<_> = self
            .library
            .entries
            .iter()
            .filter(|e| {
                (query.is_empty()
                    || e.doc.name.to_lowercase().contains(&query)
                    || e.doc.id.to_lowercase().contains(&query))
                    && match self.theme_group {
                        1 => dynamic(e),
                        2 => !dynamic(e),
                        3 => e.file.is_some(),
                        _ => true,
                    }
            })
            .collect();
        if entries.is_empty() {
            ui.weak("没有匹配的主题");
        }
        let mut visible = std::collections::HashSet::new();
        let mut action = None;
        let mut scheduled = false;
        egui::ScrollArea::vertical()
            .id_salt(("library", &query, self.theme_group))
            .show(ui, |ui| {
                let cols = (ui.available_width() / 234.).floor().clamp(2., 5.) as usize;
                for row in entries.chunks(cols) {
                    ui.columns(cols, |columns| {
                        for (e, col) in row.iter().zip(columns.iter_mut()) {
                            let id = &e.doc.id;
                            let active = self.active.doc.id == *id;
                            let mut panel = card().inner_margin(12);
                            if active {
                                panel = panel.stroke(egui::Stroke::new(1_f32, ACCENT));
                            }
                            panel.show(col, |ui| {
                                ui.set_width(ui.available_width());
                                let size = vec2(ui.available_width(), ui.available_width() * 0.75);
                                let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
                                if response
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text("点击编辑此主题")
                                    .clicked()
                                {
                                    action = Some((id.clone(), 1));
                                }
                                if ui.is_rect_visible(rect) {
                                    visible.insert(id.clone());
                                }
                                ui.painter().rect_filled(rect, 6, BG);
                                if !scheduled && ui.is_rect_visible(rect) && !self.thumbnails.contains_key(id)
                                {
                                    scheduled = true;
                                    ui.ctx().request_repaint();
                                    if let Ok((mut renderer, _)) = e.renderer()
                                        && let Ok(frame) = renderer.render(
                                            &e.doc,
                                            &opentrcc_core::SensorSnapshot::sample(chrono::Local::now()),
                                            Duration::from_millis(550),
                                        )
                                    {
                                        let mut handle = None;
                                        opentrcc_editor::texture(ui.ctx(), id, &mut handle, &frame);
                                        self.thumbnails.insert(id.clone(), handle.unwrap());
                                    } else {
                                        self.thumbnails
                                            .insert(id.clone(), self.icon.as_ref().unwrap().clone());
                                        self.log.log(format!("缩略图加载失败 · {id}"));
                                    }
                                }
                                if let Some(tex) = self.thumbnails.get(id) {
                                    ui.painter().image(
                                        tex.id(),
                                        rect,
                                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                                        Color32::WHITE,
                                    );
                                }
                                ui.horizontal(|ui| {
                                    ui.add_sized(
                                        [ui.available_width() - 72., 28.],
                                        egui::Label::new(RichText::new(&e.doc.name).strong())
                                            .truncate()
                                            .halign(egui::Align::Min),
                                    )
                                    .on_hover_text(&e.doc.name);
                                    badge_theme(ui, active, dynamic(e));
                                });
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().button_padding = vec2(7., 5.);
                                    ui.spacing_mut().item_spacing.x = 5.;
                                    if ui.add_enabled(!active, egui::Button::new("应用")).clicked() {
                                        action = Some((id.clone(), 0));
                                    }
                                    if ui.button("编辑").clicked() {
                                        action = Some((id.clone(), 1));
                                    }
                                    if ui
                                        .button("复制")
                                        .on_hover_text("创建独立副本并打开编辑器")
                                        .clicked()
                                    {
                                        action = Some((id.clone(), 3));
                                    }
                                    if e.file.is_some() && ui.button("删除").clicked() {
                                        action = Some((id.clone(), 2));
                                    }
                                });
                            });
                        }
                    });
                }
            });
        self.thumbnails.retain(|key, _| visible.contains(key));
        if let Some((id, op)) = action {
            match op {
                0 => {
                    self.apply_id(&id);
                    self.switch(0)
                }
                1 => self.request_edit(self.library.find(&id).unwrap().clone()),
                3 => {
                    let mut entry = self.library.find(&id).unwrap().clone();
                    entry.doc.name.push_str(" 副本");
                    entry.doc.id = self.library.new_id(&entry.doc.name);
                    entry.file = None;
                    self.request_edit(entry);
                }
                _ => self.pending = Some(Pending::Delete(id)),
            }
        }
    }
}

fn badge_theme(ui: &mut Ui, active: bool, dynamic: bool) {
    let (text, color) = if active {
        ("使用中", ACCENT)
    } else if dynamic {
        ("动态", BLUE)
    } else {
        ("静态", SOFT)
    };
    super::views::badge(ui, text, color);
}
pub(super) enum Pending {
    Delete(String),
    Discard(Box<ThemeEntry>),
    Import(String),
    SaveAs(String),
}
pub(super) enum Completed {
    Check(String),
    Imported(String, Option<String>),
    Media(Action, String),
}
pub(super) type Job = JoinHandle<Result<Completed>>;
pub(super) fn legacy_path() -> String {
    let old = std::env::var_os("OPENTRCC_LEGACY_DIRECTORY").map(PathBuf::from);
    let program = std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
        .join("OpenTRCC");
    old.unwrap_or_else(|| {
        if program.is_dir() {
            program
        } else {
            PathBuf::from(r"D:\Program Files\OpenTRCC")
        }
    })
    .display()
    .to_string()
}
fn import_media(file: &Path, base: &Path, action: Action) -> Result<String> {
    let path = if opentrcc_media::is_video(file) {
        ensure!(action == Action::Background, "视频请从背景面板导入");
        opentrcc_media::import_video_sequence(file, base, Default::default())?
    } else if file
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("meta.json"))
    {
        ensure!(action == Action::Background, "帧序列只能用于背景");
        let seq = opentrcc_media::JpegSequenceProvider::open(file)?;
        let sub = base.join("assets").join(format!(
            "sequence-{}.frames",
            chrono::Local::now().timestamp_millis()
        ));
        fs::create_dir_all(&sub)?;
        for i in 0..seq.meta().count {
            let name = format!("frame-{i:05}.jpg");
            fs::copy(file.with_file_name(&name), sub.join(name))?;
        }
        fs::copy(file, sub.join("meta.json"))?;
        sub.join("meta.json")
    } else {
        let (w, h) = image::image_dimensions(file)?;
        ensure!(
            w > 0 && h > 0 && u64::from(w) * u64::from(h) < 40_000_000,
            "图片过大"
        );
        let assets = base.join("assets");
        fs::create_dir_all(&assets)?;
        let path = assets.join(format!(
            "{}-{}",
            chrono::Local::now().timestamp_millis(),
            file.file_name().context("没有文件名")?.to_string_lossy()
        ));
        fs::copy(file, &path)?;
        path
    };
    Ok(path
        .strip_prefix(base)
        .unwrap_or(&path)
        .to_string_lossy()
        .replace('\\', "/"))
}
impl Desktop {
    pub(super) fn start_migration(&mut self, dry: bool) {
        if self.job.is_some() {
            return;
        }
        let user = self.library.user.clone();
        let install = PathBuf::from(&self.legacy).join("themes");
        self.job = Some(std::thread::spawn(move || {
            let old =
                PathBuf::from(std::env::var_os("LOCALAPPDATA").context("缺少本地数据目录")?).join("OpenTRCC");
            let local = old.join("themes");
            let removed = local.join("removed");
            let active = fs::read(old.join("settings.json"))
                .ok()
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                .and_then(|v| v["ThemeId"].as_str().map(str::to_owned));
            ensure!(local.is_dir() || install.is_dir(), "未找到旧版主题目录");
            let mut ids = std::collections::BTreeSet::new();
            let mut errors = vec![];
            for path in [&local, &install] {
                if path.is_dir() {
                    let r = migrate_with_removed(path, &user, dry, Some(&removed))?;
                    ids.extend(r.themes);
                    errors.extend(r.errors);
                }
            }
            let mut text = format!("{} {} 个主题", if dry { "可导入" } else { "已导入" }, ids.len());
            if !errors.is_empty() {
                text.push_str(&format!("，{} 个文件异常\n{}", errors.len(), errors.join("\n")));
            }
            if dry {
                Ok(Completed::Check(text))
            } else {
                Ok(Completed::Imported(text, active.filter(|id| ids.contains(id))))
            }
        }));
    }
    pub(super) fn check_job(&mut self) {
        if !self.job.as_ref().is_some_and(|j| j.is_finished()) {
            return;
        }
        match self
            .job
            .take()
            .unwrap()
            .join()
            .unwrap_or_else(|_| Err(anyhow::anyhow!("后台任务失败")))
        {
            Ok(Completed::Check(text)) => {
                self.log.log(&text);
                self.pending = Some(Pending::Import(text));
            }
            Ok(Completed::Imported(text, active)) => {
                self.reload();
                if let Some(id) = active {
                    self.apply_id(&id);
                }
                self.notify(text);
                self.switch(1);
            }
            Ok(Completed::Media(action, path)) => {
                if let Some(editor) = &mut self.editor {
                    editor.set_asset(action, path);
                    self.notify("媒体已导入");
                }
            }
            Err(e) => self.notify(format!("操作失败 · {e:#}")),
        }
    }
    fn reload(&mut self) {
        self.library.reload();
        self.thumbnails.clear();
        for e in &self.library.errors {
            self.log.log(e)
        }
        self.active = Arc::new(self.library.active(&self.settings).clone());
        self.configure();
    }
    fn apply_id(&mut self, id: &str) {
        if let Some(entry) = self.library.find(id) {
            self.settings.theme_id = Some(entry.doc.id.clone());
            self.active = Arc::new(entry.clone());
            self.last_frame = None;
            self.texture = None;
            self.configure();
            self.persist();
        }
    }
    pub(super) fn request_edit(&mut self, entry: ThemeEntry) {
        if self.job.is_some() {
            self.notify("请等待当前导入完成");
            return;
        }
        if self.editor.as_ref().is_some_and(|e| e.dirty) {
            self.pending = Some(Pending::Discard(Box::new(entry)));
        } else {
            self.open_editor(entry);
        }
    }
    fn open_editor(&mut self, mut entry: ThemeEntry) {
        if entry.base != self.library.user {
            for asset in entry
                .doc
                .canvas
                .background
                .asset
                .iter_mut()
                .chain(entry.doc.layers.iter_mut().map(|l| &mut l.asset))
            {
                if !asset.is_empty() && entry.base.join(&*asset).is_file() {
                    *asset = entry.base.join(&*asset).to_string_lossy().into_owned();
                }
            }
        }
        let is_draft = entry
            .file
            .as_ref()
            .is_some_and(|p| *p == self.data.join("draft.json"));
        let unsaved = is_draft || self.library.find(&entry.doc.id).is_none();
        let mut editor = Editor::new(entry.doc, self.library.user.clone());
        if unsaved {
            editor.dirty = true;
            editor.revision = 1;
        }
        self.editor = Some(editor);
        self.draft_revision = 0;
        self.draft_timer = None;
        self.switch(2);
    }
    pub(super) fn save_draft(&mut self) {
        let Some(editor) = &self.editor else { return };
        if !editor.dirty || editor.revision == self.draft_revision {
            return;
        }
        let file = self.data.join("draft.json");
        match serde_json::to_vec_pretty(&editor.document)
            .map_err(anyhow::Error::from)
            .and_then(|b| atomic_write(&file, &b))
        {
            Ok(()) => {
                self.draft_revision = editor.revision;
                self.draft_timer = None;
            }
            Err(e) => self.notify(format!("草稿写入失败 · {e:#}")),
        }
    }
    fn save_editor(&mut self, name: Option<String>) {
        let Some(editor) = &mut self.editor else { return };
        let mut doc = editor.document.clone();
        if let Some(name) = name {
            doc.name = name.trim().to_owned();
            doc.id = self.library.new_id(&doc.name);
        }
        if doc.name.trim().is_empty() {
            self.notify("请输入主题名称");
            return;
        }
        if let Err(e) = self.library.save(&doc) {
            self.notify(format!("保存失败 · {e:#}"));
            return;
        }
        if editor.document.id == doc.id {
            editor.mark_saved();
            self.draft_revision = editor.revision;
        } else {
            self.editor = Some(Editor::new(doc.clone(), self.library.user.clone()));
            self.draft_revision = 0;
        }
        self.draft_timer = None;
        let _ = fs::remove_file(self.data.join("draft.json"));
        self.thumbnails.clear();
        self.apply_id(&doc.id);
        self.notify(format!("已应用 {}", doc.name));
    }
    pub(super) fn edit(&mut self, ui: &mut Ui) {
        let Some(editor) = &mut self.editor else { return };
        let before = (editor.revision, editor.live());
        let readings = self.client.readings();
        let action = ui
            .add_enabled_ui(self.job.is_none() && self.pending.is_none(), |ui| {
                editor.show(ui, &readings.snapshot, &readings.descriptors)
            })
            .inner;
        let builtin = self
            .library
            .find(&editor.document.id)
            .is_some_and(|e| e.file.is_none());
        let name = editor.document.name.clone();
        let refresh = before != (editor.revision, editor.live());
        if editor.dirty
            && editor.revision != self.draft_revision
            && self.draft_timer.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(1)
        {
            self.save_draft();
        }
        if refresh {
            self.configure();
        }
        match action {
            Some(Action::Save) if !builtin => self.save_editor(None),
            Some(Action::Save | Action::SaveAs) => {
                self.pending = Some(Pending::SaveAs(format!("{name} 副本")))
            }
            Some(action) => {
                if let Some(file) = platform::choose_media() {
                    let base = self.library.user.clone();
                    self.job = Some(std::thread::spawn(move || {
                        Ok(Completed::Media(action, import_media(&file, &base, action)?))
                    }));
                }
            }
            None => {}
        }
    }
    pub(super) fn dialog(&mut self, ctx: &Context) {
        let Some(mut pending) = self.pending.take() else {
            return;
        };
        let mut ok = false;
        let mut cancel = false;
        egui::Modal::new(egui::Id::new("confirm")).show(ctx, |ui| {
            ui.set_width(390.);
            match &mut pending {
                Pending::Delete(id) => {
                    ui.heading("删除主题");
                    ui.label(format!("确定移除 {id}？用户主题的 JSON 将备份到新版数据目录。"));
                }
                Pending::Discard(_) => {
                    ui.heading("切换编辑内容");
                    ui.label("当前草稿尚未保存为主题，继续会放弃本次编辑。");
                }
                Pending::Import(text) => {
                    ui.heading("迁移检查");
                    ui.label(text.as_str());
                    ui.label("将复制到新版目录并选中可用的旧主题，不导入开机和推送设置。");
                }
                Pending::SaveAs(name) => {
                    ui.heading("另存为新主题");
                    ui.text_edit_singleline(name);
                }
            }
            ui.horizontal(|ui| {
                ok = super::views::primary(ui, "确定");
                cancel = ui.button("取消").clicked();
            });
        });
        if ok {
            match pending {
                Pending::Delete(id) => match self.library.delete(&id) {
                    Ok(()) => {
                        self.reload();
                        self.settings.theme_id = Some(self.active.doc.id.clone());
                        self.persist();
                        self.notify("主题已移除");
                    }
                    Err(e) => self.notify(e.to_string()),
                },
                Pending::Discard(entry) => self.open_editor(*entry),
                Pending::Import(_) => self.start_migration(false),
                Pending::SaveAs(name) => self.save_editor(Some(name)),
            }
        } else if !cancel && !ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.pending = Some(pending);
        }
    }
}
