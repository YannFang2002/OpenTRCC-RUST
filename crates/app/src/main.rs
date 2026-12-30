#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod native;
mod paint;
mod preferences;
mod profile;
mod smoke;
mod themes;
mod views;
use egui::{Color32, Context, RichText, TextureHandle, Ui, vec2};
use opentrcc_core::{AppSettings, BgraFrame, ThemeDocument, data_directory};
use opentrcc_editor::Editor;
use opentrcc_platform::{self as platform, Instance, Tray, TrayAction};
use opentrcc_runtime::{
    Client, Journal, Options, ThemeEntry, ThemeLibrary, load_settings, resource_root, save_settings,
};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use themes::{Job, Pending};
const ACCENT: Color32 = Color32::from_rgb(97, 227, 200);
const SURFACE: Color32 = Color32::from_rgb(24, 30, 39);
const BG: Color32 = Color32::from_rgb(13, 17, 24);
const SOFT: Color32 = Color32::from_rgb(158, 174, 196);
const BORDER: Color32 = Color32::from_rgb(46, 58, 73);
const BLUE: Color32 = Color32::from_rgb(137, 181, 255);
const GOLD: Color32 = Color32::from_rgb(255, 196, 115);
const ICON: &[u8] = include_bytes!("../../../assets/icon/opentrcc.png");
const PAGES: [&str; 6] = ["小屏概览", "主题库", "编辑器", "传感器", "设置", "运行日志"];
fn setup(ctx: &Context) {
    ctx.set_theme(egui::Theme::Dark);
    let mut defs = egui::FontDefinitions::default();
    if let Some(bytes) = ["msyh.ttc", "simhei.ttf", "simsun.ttc", "msjh.ttc"]
        .iter()
        .find_map(|name| opentrcc_core::fonts::system_face(name))
    {
        defs.font_data
            .insert("CJK".into(), Arc::new(egui::FontData::from_static(bytes)));
        for list in defs.families.values_mut() {
            list.push("CJK".into());
        }
        ctx.set_fonts(defs);
    }
    let mut style = (*ctx.style()).clone();
    style.visuals = egui::Visuals::dark();
    let v = &mut style.visuals;
    v.panel_fill = BG;
    v.window_fill = SURFACE;
    v.extreme_bg_color = Color32::from_rgb(12, 14, 17);
    v.override_text_color = Some(Color32::from_rgb(221, 227, 234));
    v.widgets.inactive.fg_stroke.color = Color32::from_rgb(221, 227, 234);
    v.widgets.hovered.fg_stroke.color = Color32::WHITE;
    v.widgets.active.fg_stroke.color = Color32::WHITE;
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1_f32, BORDER);
    v.widgets.noninteractive.fg_stroke.color = Color32::from_rgb(221, 227, 234);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(38, 49, 64);
    for state in [
        &mut v.widgets.active,
        &mut v.widgets.hovered,
        &mut v.widgets.inactive,
    ] {
        state.corner_radius = egui::CornerRadius::same(7);
    }
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(46, 67, 72);
    v.selection.bg_fill = Color32::from_rgb(30, 77, 74);
    v.selection.stroke.color = ACCENT;
    v.hyperlink_color = ACCENT;
    style.spacing.item_spacing = vec2(9., 9.);
    style.spacing.button_padding = vec2(12., 7.);
    style.spacing.interact_size.y = 29.;
    for (key, size) in [
        (egui::TextStyle::Body, 15.),
        (egui::TextStyle::Button, 15.),
        (egui::TextStyle::Heading, 24.),
        (egui::TextStyle::Small, 13.),
    ] {
        style.text_styles.get_mut(&key).unwrap().size = size;
    }
    ctx.set_style_of(egui::Theme::Dark, style.clone());
    ctx.set_style_of(egui::Theme::Light, style);
}
struct Desktop {
    data: PathBuf,
    settings: AppSettings,
    library: ThemeLibrary,
    client: Client,
    log: Journal,
    active: Arc<ThemeEntry>,
    page: usize,
    texture: Option<TextureHandle>,
    last_frame: Option<Arc<BgraFrame>>,
    thumbnails: HashMap<String, TextureHandle>,
    editor: Option<Editor>,
    draft_revision: u64,
    draft_timer: Option<Instant>,
    message: Option<(String, Instant)>,
    tray: Option<Tray>,
    quitting: bool,
    hidden: bool,
    minimized: bool,
    streaming: bool,
    filter: String,
    category: String,
    available_only: bool,
    theme_query: String,
    theme_group: usize,
    process_list: Vec<String>,
    trends: views::Trends,
    memory: Option<(Instant, profile::Process)>,
    log_filter: String,
    pinned: String,
    gpu: String,
    legacy: String,
    job: Option<Job>,
    pending: Option<Pending>,
    smoke: Option<smoke::Smoke>,
    safe_preview: bool,
    hardware: bool,
    simulated: bool,
    icon: Option<TextureHandle>,
}
impl Desktop {
    fn new(
        wakeup: impl Fn() + Send + Sync + 'static,
        test: Option<PathBuf>,
        safe_preview: bool,
        profile: Option<&profile::Profile>,
    ) -> Self {
        let data = profile.map_or_else(data_directory, |p| p.data());
        let simulated = profile.is_some();
        let hardware = (test.is_none() || std::env::args_os().any(|s| s == "--smoke-sensors"))
            && profile.is_none_or(|p| p.sensors);
        let log = Journal::new(data.join("logs"));
        let mut settings = load_settings(&data).unwrap_or_else(|e| {
            log.log(format!("读取设置失败 · {e:#}"));
            AppSettings::default()
        });
        settings.auto_start = platform::autostart();
        let library = ThemeLibrary::new(data.join("themes"), resource_root().join("themes"));
        for error in &library.errors {
            log.log(error)
        }
        let active = Arc::new(library.active(&settings).clone());
        let tray = Tray::new(wakeup)
            .map_err(|e| log.log(format!("托盘初始化失败 · {e}")))
            .ok();
        let hide_first = simulated
            || settings.start_in_tray
                && !safe_preview
                && tray.is_some()
                && !std::env::args().any(|s| s == "--restart");
        let streaming = settings.start_streaming_on_launch && !safe_preview;
        let pinned = settings.pinned_process.clone().unwrap_or_default();
        let gpu = settings.gpu_name.clone().unwrap_or_default();
        let options = Options {
            theme: active.clone(),
            streaming,
            preview: !hide_first,
            monitoring: false,
            editor_bindings: None,
            fps: settings.show_fps && !safe_preview,
            pinned: settings.pinned_process.clone(),
            gpu: settings.gpu_name.clone(),
            hardware,
        };
        let client = if simulated {
            Client::simulate(data.clone(), options, log.clone())
        } else {
            Client::start(data.clone(), options, log.clone())
        };
        log.log(format!(
            "OpenTRCC Rust {}  ·  当前主题 {}",
            env!("CARGO_PKG_VERSION"),
            active.doc.name
        ));
        let legacy = themes::legacy_path();
        Self {
            data,
            settings,
            library,
            client,
            log,
            active,
            page: 0,
            texture: None,
            last_frame: None,
            thumbnails: HashMap::new(),
            editor: None,
            draft_revision: 0,
            draft_timer: None,
            message: None,
            tray,
            quitting: false,
            hidden: hide_first,
            minimized: false,
            streaming,
            filter: String::new(),
            category: String::new(),
            available_only: false,
            theme_query: String::new(),
            theme_group: 0,
            process_list: vec![],
            trends: Default::default(),
            memory: None,
            log_filter: String::new(),
            pinned,
            gpu,
            legacy,
            job: None,
            pending: None,
            smoke: test.map(smoke::Smoke::new),
            safe_preview,
            hardware,
            simulated,
            icon: None,
        }
    }
    fn configure(&self) {
        self.client.configure(Options {
            theme: self.active.clone(),
            streaming: self.streaming && (!self.safe_preview || self.simulated),
            preview: !self.hidden && !self.minimized && self.page == 0,
            monitoring: !self.hidden && !self.minimized && self.page == 3,
            editor_bindings: self
                .editor
                .as_ref()
                .filter(|_| !self.hidden && !self.minimized && self.page == 2)
                .map(|editor| {
                    if editor.live() {
                        editor.document.sensor_ids()
                    } else {
                        Vec::new()
                    }
                }),
            fps: self.settings.show_fps && !self.safe_preview,
            pinned: self.settings.pinned_process.clone(),
            gpu: self.settings.gpu_name.clone(),
            hardware: self.hardware,
        });
    }
    fn notify(&mut self, s: impl Into<String>) {
        let text = s.into();
        self.log.log(&text);
        self.message = Some((text, Instant::now()));
    }
    fn persist(&mut self) {
        if let Err(e) = save_settings(&self.data, &self.settings) {
            self.notify(format!("设置保存失败 · {e:#}"));
        }
    }
    fn switch(&mut self, page: usize) {
        if self.page == 2 && page != 2 {
            self.save_draft();
            if let Some(editor) = &mut self.editor {
                editor.release_preview();
            }
        }
        if page != 0 {
            self.texture = None;
            self.last_frame = None;
        }
        if page != 1 {
            self.thumbnails.clear();
        }
        if page == 2 && self.editor.is_none() {
            self.editor = Some(Editor::new(self.active.doc.clone(), self.active.base.clone()));
        }
        self.page = page;
        self.configure();
    }
    fn stream(&mut self, on: bool) {
        if self.safe_preview {
            self.notify("当前为安全预览模式，推送已禁用");
            return;
        }
        self.streaming = on;
        self.configure();
        self.notify(if on {
            "正在连接小屏"
        } else {
            "已停止推送"
        });
    }
    fn close(&mut self) {
        self.quitting = true;
    }
    fn has_tray(&self) -> bool {
        self.tray.is_some()
    }
    fn next_tray_action(&mut self) -> Option<TrayAction> {
        self.tray.as_ref().and_then(|tray| tray.events.try_recv().ok())
    }
    fn restore(&mut self) {
        self.hidden = false;
        self.minimized = false;
        self.configure();
    }
    fn hide(&mut self) {
        self.hidden = true;
        self.trends = Default::default();
        self.process_list.clear();
        self.save_draft();
        self.configure();
        self.last_frame = None;
        self.texture = None;
        self.thumbnails.clear();
        self.icon = None;
        if let Some(editor) = &mut self.editor {
            editor.release_preview();
        }
    }
    fn update(&mut self, ctx: &Context) {
        if self.hidden || self.quitting {
            return;
        }
        if self
            .memory
            .as_ref()
            .is_none_or(|(when, _)| when.elapsed() >= Duration::from_secs(2))
        {
            self.memory = profile::process().ok().map(|data| (Instant::now(), data));
        }
        if self.icon.is_none() {
            let icon = image::load_from_memory(ICON)
                .unwrap()
                .thumbnail(64, 64)
                .into_rgba8();
            self.icon = Some(ctx.load_texture(
                "app-icon",
                egui::ColorImage::from_rgba_unmultiplied(
                    [icon.width() as usize, icon.height() as usize],
                    &icon,
                ),
                Default::default(),
            ));
        }
        let delay = match self.page {
            0 if self.client.health().animated || self.last_frame.is_none() => 66,
            2 if self.editor.as_ref().is_some_and(|e| e.animated()) => 66,
            _ if self.job.is_some() => 140,
            _ => 1016,
        };
        ctx.request_repaint_after(Duration::from_millis(delay));
        let compact = ctx.screen_rect().width() < 1010. || ctx.screen_rect().height() < 620.;
        egui::SidePanel::left("navigation")
            .exact_width(if compact { 76. } else { 168. })
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(18, 24, 33))
                    .inner_margin(14),
            )
            .show(ctx, |ui| self.nav(ui, compact));
        if self.hidden || self.quitting {
            return;
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BG)
                    .inner_margin(if compact { 14 } else { 22 }),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.set_min_height(35.);
                    ui.heading(PAGES[self.page]);
                    if self.page == 1 {
                        ui.colored_label(SOFT, format!("{} 套", self.library.entries.len()));
                    }
                    if self.job.is_some() {
                        ui.spinner();
                        ui.label("正在处理媒体和主题…");
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.safe_preview {
                            views::badge(
                                ui,
                                if self.simulated {
                                    "性能测试"
                                } else {
                                    "安全预览"
                                },
                                ACCENT,
                            );
                        } else if self.page == 0 {
                            self.stream_button(ui);
                        }
                        if let Some((msg, t)) = &self.message
                            && t.elapsed() < Duration::from_secs(6)
                        {
                            ui.add(egui::Label::new(RichText::new(msg).color(ACCENT)).truncate())
                                .on_hover_text(msg);
                        }
                    });
                });
                ui.add_space(12.);
                match self.page {
                    0 => self.overview(ui),
                    1 => self.themes(ui),
                    2 => self.edit(ui),
                    3 => self.sensors(ui),
                    4 => self.settings_page(ui),
                    _ => self.logs(ui),
                }
            });
        self.dialog(ctx);
    }
}
impl Drop for Desktop {
    fn drop(&mut self) {
        self.save_draft();
        self.log.log("控制台退出");
    }
}
fn run() -> anyhow::Result<()> {
    let args: Vec<_> = std::env::args_os().collect();
    let smoke = args
        .windows(2)
        .find(|a| a[0] == "--smoke-test")
        .map(|a| PathBuf::from(&a[1]));
    anyhow::ensure!(
        smoke.is_some() || !args.iter().any(|a| a == "--smoke-test"),
        "请指定截图目录"
    );
    let profile = profile::Profile::parse(&args)?;
    anyhow::ensure!(smoke.is_none() || profile.is_none(), "请分别运行截图与性能测试");
    let preview = profile.is_some() || smoke.is_some() || args.iter().any(|s| s == "--preview");
    let Some(_instance) = Instance::acquire(args.iter().any(|s| s == "--restart"))? else {
        return Ok(());
    };
    native::run(smoke, preview, profile)
}
fn main() {
    if let Err(e) = run() {
        let msg = format!("启动失败 · {e:#}");
        Journal::new(data_directory().join("logs")).log(&msg);
        if !std::env::args().any(|s| s == "--smoke-test" || s == "--profile-run") {
            platform::error_box(&msg);
        }
        std::process::exit(1);
    }
}
