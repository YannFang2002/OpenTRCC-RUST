//! The tray and device workers outlive the GUI. Dropping Surface releases all
//! egui texture storage, the font atlas and DIB without touching the document.
use super::*;
use egui::ViewportId;
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{Icon, Window, WindowId},
};

struct Surface {
    ctx: Context,
    input: egui_winit::State,
    painter: paint::Painter,
    next: Instant,
}
impl Surface {
    fn new(window: &Window) -> Self {
        let ctx = Context::default();
        setup(&ctx);
        let input = egui_winit::State::new(
            ctx.clone(),
            ViewportId::ROOT,
            window,
            Some(window.scale_factor() as f32),
            Some(winit::window::Theme::Dark),
            Some(4096),
        );
        Self {
            ctx,
            input,
            painter: Default::default(),
            next: Instant::now(),
        }
    }
    fn draw(&mut self, window: &Window, desktop: &mut Desktop) -> anyhow::Result<()> {
        let start = Instant::now();
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            self.next = start + Duration::from_millis(250);
            return Ok(());
        }
        let mut raw = self.input.take_egui_input(window);
        // Keep hover tooltips and incidental mouse motion out of the test captures.
        if desktop.smoke.is_some() || desktop.simulated {
            raw.events.clear();
        }
        egui_winit::update_viewport_info(
            raw.viewports.entry(ViewportId::ROOT).or_default(),
            &self.ctx,
            window,
            false,
        );
        let output = self.ctx.run(raw, |ctx| desktop.update(ctx));
        if desktop.hidden || desktop.quitting {
            return Ok(());
        }
        self.input.handle_platform_output(window, output.platform_output);
        let delay = output.viewport_output[&ViewportId::ROOT].repaint_delay;
        let scale = output.pixels_per_point;
        self.painter.draw(
            [size.width as usize, size.height as usize],
            scale,
            output.textures_delta,
            self.ctx.tessellate(output.shapes, scale),
        );
        window.pre_present_notify();
        self.painter.present(window)?;
        desktop.capture(&self.painter)?;
        let limit = if desktop.smoke.is_some() { 75 } else { 1000 };
        self.next = start + delay.clamp(Duration::from_millis(15), Duration::from_millis(limit));
        Ok(())
    }
}
struct Shell {
    window: Option<Window>,
    surface: Option<Surface>,
    desktop: Desktop,
    profile: Option<profile::Profile>,
    error: Option<anyhow::Error>,
}
impl Shell {
    fn sync(&mut self, target: &ActiveEventLoop) {
        let Some(window) = self.window.as_ref() else {
            return;
        };
        let d = &mut self.desktop;
        if d.quitting {
            target.exit();
            return;
        }
        if d.hidden {
            if self.surface.take().is_some() {
                window.set_visible(false);
            }
        } else if self.surface.is_none() {
            self.surface = Some(Surface::new(window));
            window.set_visible(true);
            window.set_minimized(false);
            window.request_redraw();
        }
    }
    fn fail(&mut self, target: &ActiveEventLoop, e: anyhow::Error) {
        self.error = Some(e);
        target.exit();
    }
}
impl ApplicationHandler for Shell {
    fn resumed(&mut self, target: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let icon = image::load_from_memory(ICON).ok().and_then(|im| {
            let im = im.thumbnail(64, 64).into_rgba8();
            let (width, height) = im.dimensions();
            Icon::from_rgba(im.into_raw(), width, height).ok()
        });
        let compact = std::env::args_os().any(|s| s == "--compact");
        let mut size: [f64; 2] = if compact { [860., 560.] } else { [1180., 780.] };
        if let Some(monitor) = target.primary_monitor() {
            let screen = monitor.size().to_logical::<f64>(monitor.scale_factor());
            size = [
                size[0].min(screen.width - 32.).max(860.),
                size[1].min(screen.height - 90.).max(560.),
            ];
        }
        let attrs = Window::default_attributes()
            .with_title(platform::window_title())
            .with_window_icon(icon)
            .with_theme(Some(winit::window::Theme::Dark))
            .with_inner_size(LogicalSize::new(size[0], size[1]))
            .with_min_inner_size(LogicalSize::new(860., 560.))
            .with_active(self.desktop.smoke.is_none() && self.profile.is_none())
            .with_visible(false);
        match target.create_window(attrs) {
            Ok(window) => {
                self.window = Some(window);
                self.sync(target);
            }
            Err(e) => self.fail(target, e.into()),
        }
    }
    fn user_event(&mut self, target: &ActiveEventLoop, (): ()) {
        while let Some(action) = self.desktop.next_tray_action() {
            match action {
                TrayAction::Show => {
                    self.desktop.restore();
                    self.sync(target);
                    if let Some(window) = &self.window {
                        window.set_minimized(false);
                        window.focus_window();
                    }
                }
                TrayAction::Start => self.desktop.stream(true),
                TrayAction::Stop => self.desktop.stream(false),
                TrayAction::Quit => self.desktop.close(),
            }
        }
        self.sync(target);
        if let Some(surface) = &mut self.surface {
            surface.next = Instant::now();
        }
    }
    fn window_event(&mut self, target: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if matches!(event, WindowEvent::CloseRequested) {
            if self.desktop.has_tray() && self.desktop.smoke.is_none() && self.profile.is_none() {
                self.desktop.hide();
            } else {
                self.desktop.close();
            }
            self.sync(target);
            return;
        }
        // Another instance can restore the native HWND even while the UI is absent.
        if self.desktop.hidden
            && matches!(
                event,
                WindowEvent::Focused(true) | WindowEvent::RedrawRequested | WindowEvent::Resized(_)
            )
            && platform::window_visible()
        {
            self.desktop.restore();
            self.sync(target);
        }
        let (Some(surface), Some(window)) = (&mut self.surface, &self.window) else {
            return;
        };
        if matches!(event, WindowEvent::Resized(_) | WindowEvent::Focused(_)) {
            let minimized = window.is_minimized().unwrap_or(false);
            if minimized != self.desktop.minimized {
                self.desktop.minimized = minimized;
                self.desktop.configure();
                if minimized {
                    self.desktop.save_draft();
                    surface.painter.pixels = Vec::new();
                }
            }
        }
        if matches!(event, WindowEvent::RedrawRequested) {
            if !self.desktop.minimized {
                let start = Instant::now();
                if let Err(e) = surface.draw(window, &mut self.desktop) {
                    self.fail(target, e);
                    return;
                }
                if let Some(profile) = &mut self.profile {
                    profile.frame(start.elapsed());
                }
            }
            self.sync(target);
        } else if surface.input.on_window_event(window, &event).repaint && !self.desktop.minimized {
            window.request_redraw();
        }
    }
    fn about_to_wait(&mut self, target: &ActiveEventLoop) {
        let now = Instant::now();
        let mut deadline = None;
        if let Some(profile) = &mut self.profile {
            match profile.tick(&mut self.desktop) {
                Ok(next) => deadline = Some(next),
                Err(e) => {
                    self.fail(target, e);
                    return;
                }
            }
        }
        if self.desktop.job.is_some() {
            self.desktop.check_job();
            if self.desktop.hidden {
                self.desktop.save_draft();
            }
            let next = now + Duration::from_millis(150);
            deadline = Some(deadline.map_or(next, |d| d.min(next)));
        }
        self.sync(target);
        if let (Some(surface), Some(window)) = (&self.surface, &self.window)
            && !self.desktop.minimized
        {
            if surface.next <= now {
                window.request_redraw();
            } else {
                deadline = Some(deadline.map_or(surface.next, |d| d.min(surface.next)));
            }
        }
        target.set_control_flow(deadline.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

pub(super) fn run(
    test: Option<PathBuf>,
    preview: bool,
    profile: Option<profile::Profile>,
) -> anyhow::Result<()> {
    let event_loop = EventLoop::new()?;
    let proxy = event_loop.create_proxy();
    let desktop = Desktop::new(
        move || {
            let _ = proxy.send_event(());
        },
        test,
        preview,
        profile.as_ref(),
    );
    let mut shell = Shell {
        window: None,
        surface: None,
        desktop,
        profile,
        error: None,
    };
    event_loop.run_app(&mut shell)?;
    if let Some(e) = shell.error {
        return Err(e);
    }
    Ok(())
}
