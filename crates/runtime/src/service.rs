use crate::{ThemeEntry, connect, resource_root};
use arc_swap::{ArcSwap, ArcSwapOption};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, bounded};
use opentrcc_core::{BgraFrame, SensorDescriptor, SensorSnapshot, SensorSnapshotBuilder, SensorSourceStatus};
use opentrcc_devices::{LcdError, save_device_profile};
use opentrcc_fps::PresentMonSource;
use opentrcc_sensors::{Demand, SensorManager};
use std::{
    collections::VecDeque,
    fs::{self, OpenOptions},
    io::Write,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Clone)]
pub struct Journal {
    dir: PathBuf,
    entries: Arc<Mutex<VecDeque<String>>>,
}
impl Journal {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            entries: Default::default(),
        }
    }
    pub fn log(&self, message: impl AsRef<str>) {
        let line = format!(
            "{}  {}",
            chrono::Local::now().format("%m-%d %H:%M:%S"),
            message.as_ref()
        );
        let mut rows = self.entries.lock().unwrap();
        if rows.len() >= 300 {
            rows.pop_front();
        }
        rows.push_back(line.clone());
        let _ = fs::create_dir_all(&self.dir);
        let path = self.dir.join("client.log");
        if path.metadata().is_ok_and(|m| m.len() > 2 * 1024 * 1024) {
            let _ = fs::rename(&path, self.dir.join("client.previous.log"));
        }
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
            let _ = writeln!(file, "{line}");
        }
    }
    pub fn lines(&self) -> Vec<String> {
        self.entries.lock().unwrap().iter().cloned().collect()
    }
}
#[derive(Default)]
pub struct Readings {
    pub snapshot: SensorSnapshot,
    pub descriptors: Vec<SensorDescriptor>,
    pub sources: Vec<SensorSourceStatus>,
    pub gpu: Option<String>,
}
#[derive(Debug, Default, Clone)]
pub struct Health {
    pub connected: bool,
    pub status: String,
    pub sent: u64,
    pub retries: u64,
    pub rendered: u64,
    pub frame_ms: f64,
    pub animated: bool,
}
#[derive(Clone)]
pub struct Options {
    pub theme: Arc<ThemeEntry>,
    pub streaming: bool,
    pub preview: bool,
    pub monitoring: bool,
    /// Visible editor. Empty in sample mode so the picker still has a catalogue.
    pub editor_bindings: Option<Vec<String>>,
    pub fps: bool,
    pub pinned: Option<String>,
    pub gpu: Option<String>,
    pub hardware: bool,
}
impl Options {
    fn sample(&self) -> bool {
        self.monitoring || self.preview || self.streaming || self.editor_bindings.is_some()
    }
    fn demand(&self) -> Demand {
        if self.monitoring {
            return Demand::all();
        }
        let mut ids = if self.preview || self.streaming {
            self.theme.doc.sensor_ids()
        } else {
            vec![]
        };
        if let Some(draft) = &self.editor_bindings {
            ids.extend(draft.iter().cloned());
        }
        let mut demand = Demand::for_bindings(ids);
        if self.preview {
            demand.cpu = true;
            demand.cpu_hardware = true;
            demand.memory = true;
            demand.gpu = true;
            demand.fps = true;
        }
        // Enumerate local volumes for the editor's binding picker.
        demand.disk |= self.editor_bindings.is_some();
        demand
    }
}

struct Shared {
    options: ArcSwap<Options>,
    readings: ArcSwap<Readings>,
    health: ArcSwap<Health>,
    preview: ArcSwapOption<BgraFrame>,
    log: Journal,
    data: PathBuf,
    timings: Option<Mutex<Vec<f64>>>,
    retry: AtomicBool,
}
/// Bounded wakeups coalesce changes. Frames and telemetry always replace the last value.
pub struct Client {
    shared: Arc<Shared>,
    wake: Vec<Sender<()>>,
    workers: Vec<JoinHandle<()>>,
}
impl Client {
    pub fn start(data: PathBuf, initial: Options, log: Journal) -> Self {
        Self::spawn(data, initial, log, false)
    }
    pub fn simulate(data: PathBuf, initial: Options, log: Journal) -> Self {
        Self::spawn(data, initial, log, true)
    }
    fn spawn(data: PathBuf, initial: Options, log: Journal, simulate: bool) -> Self {
        let shared = Arc::new(Shared {
            options: ArcSwap::from_pointee(initial),
            readings: ArcSwap::from_pointee(Default::default()),
            health: ArcSwap::from_pointee(Default::default()),
            preview: ArcSwapOption::empty(),
            log,
            data,
            timings: simulate.then(Mutex::default),
            retry: AtomicBool::new(false),
        });
        let mut client = Self {
            shared,
            wake: vec![],
            workers: vec![],
        };
        let (sample_tx, sample_rx) = bounded(1);
        let (display_tx, display_rx) = bounded(1);
        client.wake.extend([sample_tx, display_tx.clone()]);
        let sensors = client.shared.clone();
        client.workers.push(
            thread::Builder::new()
                .name("sensors".into())
                .spawn(move || sample_loop(sensors, sample_rx, display_tx))
                .expect("sensors"),
        );
        let display = client.shared.clone();
        client.workers.push(
            thread::Builder::new()
                .name("display".into())
                .spawn(move || display_loop(display, display_rx))
                .expect("display"),
        );
        client
    }
    pub fn take_timings(&self) -> Vec<f64> {
        self.shared
            .timings
            .as_ref()
            .map(|v| std::mem::take(&mut *v.lock().unwrap()))
            .unwrap_or_default()
    }
    pub fn configure(&self, options: Options) {
        let previous = self.shared.options.load();
        let next = &options;
        if Arc::ptr_eq(&previous.theme, &next.theme)
            && previous.streaming == next.streaming
            && previous.preview == next.preview
            && previous.monitoring == next.monitoring
            && previous.editor_bindings == next.editor_bindings
            && previous.fps == next.fps
            && previous.gpu == next.gpu
            && previous.pinned == next.pinned
            && previous.hardware == next.hardware
        {
            return;
        }
        self.shared.options.store(Arc::new(options));
        for tx in &self.wake {
            let _ = tx.try_send(());
        }
    }
    pub fn retry(&self) {
        self.shared.retry.store(true, Ordering::Relaxed);
        let _ = self.wake[1].try_send(());
    }
    pub fn frame(&self) -> Option<Arc<BgraFrame>> {
        self.shared.preview.load_full()
    }
    pub fn readings(&self) -> Arc<Readings> {
        self.shared.readings.load_full()
    }
    pub fn health(&self) -> Arc<Health> {
        self.shared.health.load_full()
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        self.wake.clear();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}
fn sample_loop(shared: Arc<Shared>, rx: Receiver<()>, display: Sender<()>) {
    let mut sensors = None;
    let mut config = None;
    let mut fps = None;
    let mut retry_fps = None;
    loop {
        let o = shared.options.load_full();
        if !o.sample() {
            fps = None;
            retry_fps = None;
            sensors = None;
            shared.readings.store(Arc::default());
            if rx.recv().is_err() {
                break;
            }
            continue;
        }
        let demand = o.demand();
        let need_fps = o.fps && demand.fps;
        let key = (
            o.hardware && demand.cpu_hardware,
            o.hardware && demand.gpu,
            o.gpu.clone(),
        );
        if config.as_ref() != Some(&key) {
            sensors = None;
            config = Some(key)
        }
        let manager = sensors.get_or_insert_with(|| {
            SensorManager::with_demand(
                Some(&resource_root().join("third_party/pawnio/AMDFamily17.bin")),
                o.gpu.as_deref(),
                o.hardware,
                demand,
            )
        });
        manager.set_demand(demand);
        let mut snapshot = manager.sample();
        let mut sources = manager.statuses();
        let catalogue = o.monitoring || o.editor_bindings.is_some();
        let mut descriptors = if catalogue { manager.descriptors() } else { vec![] };
        let mut reason = Some("采集已关闭".into());
        if need_fps {
            if retry_fps.is_some_and(|deadline| Instant::now() >= deadline) {
                fps = None;
                retry_fps = None;
            }
            let source = fps.get_or_insert_with(|| {
                PresentMonSource::new(
                    Some(resource_root().join("third_party/presentmon/PresentMon.exe")),
                    None,
                )
            });
            source.set_pinned_process(o.pinned.clone());
            let mut extra = SensorSnapshotBuilder::default();
            source.poll_into(&mut extra);
            let extra = extra.build();
            snapshot.values.extend(extra.values);
            snapshot.unavailable.extend(extra.unavailable);
            reason = source.unavailable_reason();
            if reason.is_some() {
                retry_fps.get_or_insert_with(|| Instant::now() + Duration::from_secs(5));
            } else {
                retry_fps = None;
            }
        } else {
            fps = None;
            retry_fps = None;
        }
        sources.push(SensorSourceStatus {
            id: "fps".into(),
            name: "PresentMon".into(),
            reason,
        });
        if catalogue {
            for (id, name, unit) in [
                ("fps.current", "实时帧率", "FPS"),
                ("fps.low1", "1% Low", "FPS"),
                ("fps.process", "目标进程", ""),
                ("fps.reason", "采集状态", ""),
            ] {
                descriptors.push(SensorDescriptor {
                    id: id.into(),
                    name: name.into(),
                    unit: unit.into(),
                    category: "帧率".into(),
                    source: "fps".into(),
                });
            }
        }
        // Hardware enumeration can outlive the page that requested it.
        if !Arc::ptr_eq(&o, &*shared.options.load()) {
            continue;
        }
        shared.readings.store(Arc::new(Readings {
            snapshot,
            descriptors,
            sources,
            gpu: manager.gpu_name(),
        }));
        if !shared.health.load().animated && (o.preview || o.streaming) {
            let _ = display.try_send(());
        }
        if rx.recv_timeout(Duration::from_millis(if need_fps { 500 } else { 1000 }))
            == Err(RecvTimeoutError::Disconnected)
        {
            break;
        }
    }
}

fn display_loop(shared: Arc<Shared>, rx: Receiver<()>) {
    if shared.timings.is_some() {
        run_display(shared, rx, || {
            crate::DisplaySession::start(crate::display::Discard)
        });
    } else {
        run_display(shared, rx, connect);
    }
}
fn run_display<T: opentrcc_devices::LcdTransport>(
    shared: Arc<Shared>,
    rx: Receiver<()>,
    connect: fn() -> Result<crate::DisplaySession<T>, LcdError>,
) {
    let mut health = Health::default();
    let mut session = None;
    let mut renderer = None;
    let mut current = None;
    let mut last_sample = None;
    let mut animated = false;
    let mut updates = false;
    let mut origin = Instant::now();
    let mut retry = origin;
    let mut backoff = 1u64;
    let mut render_error = None;
    loop {
        let o = shared.options.load_full();
        if shared.retry.swap(false, Ordering::Relaxed) && session.is_none() {
            retry = Instant::now();
            backoff = 1;
        }
        if !o.streaming {
            session = None;
            backoff = 1;
            retry = Instant::now();
            health.status = "未推送".into();
            health.connected = false;
        }
        if !o.preview {
            shared.preview.store(None);
        }
        if !o.streaming && !o.preview {
            renderer = None;
            current = None;
            health.animated = false;
            last_sample = None;
            shared.health.store(Arc::new(health.clone()));
            if rx.recv().is_err() {
                break;
            }
            continue;
        }
        if current.as_ref().is_none_or(|prev| !Arc::ptr_eq(prev, &o.theme)) {
            current = Some(o.theme.clone());
            last_sample = None;
            origin = Instant::now();
            updates = o
                .theme
                .doc
                .layers
                .iter()
                .filter(|l| l.visible)
                .any(|l| !l.references_sensor().is_empty() || l.text.contains('{'));
            health.animated = false;
            render_error = None;
            match o.theme.renderer() {
                Ok((r, a)) => {
                    renderer = Some(r);
                    animated = a;
                    health.animated = a;
                }
                Err(e) => {
                    renderer = None;
                    animated = false;
                    session = None;
                    shared.preview.store(None);
                    render_error = Some(e.to_string());
                    shared.log.log(e.to_string());
                }
            }
        }
        if let Some(problem) = &render_error {
            health.status = problem.clone();
            health.connected = false;
        }
        let mut error = None;
        if o.streaming && renderer.is_some() && session.is_none() && Instant::now() >= retry {
            match connect() {
                Ok(display) => {
                    if shared.timings.is_none()
                        && let Err(e) =
                            save_device_profile(&shared.data.join("device-profile.json"), &display.profile)
                    {
                        shared.log.log(e)
                    }
                    session = Some(display);
                    health.connected = true;
                    health.status = if shared.timings.is_some() {
                        "模拟推送"
                    } else {
                        "PM53 已连接"
                    }
                    .into();
                    shared.log.log(&health.status);
                    last_sample = None;
                }
                Err(e) => error = Some(e),
            }
        }
        let sample = shared.readings.load_full();
        let mut frame = None;
        let started = Instant::now();
        if let Some(r) = renderer.as_mut()
            && (o.preview || session.is_some())
            && (animated
                || last_sample.is_none()
                || (updates && last_sample != Some(sample.snapshot.timestamp))
                || (o.preview && shared.preview.load().is_none()))
        {
            match r.render(&o.theme.doc, &sample.snapshot, origin.elapsed()) {
                Ok(next) => {
                    last_sample = Some(sample.snapshot.timestamp);
                    frame = Some(Arc::new(next));
                    health.rendered += 1;
                }
                Err(e) => {
                    render_error = Some(e.to_string());
                    renderer = None;
                    session = None;
                    shared.log.log(e.to_string());
                }
            }
        }
        if let Some(display) = session.as_mut() {
            match display.present(frame.as_deref(), Instant::now()) {
                Ok(true) => {
                    health.sent += 1;
                    backoff = 1;
                }
                Ok(false) => {}
                Err(e) => error = Some(e),
            }
        }
        if let Some(frame) = frame {
            health.frame_ms = started.elapsed().as_secs_f64() * 1000.0;
            if let Some(times) = &shared.timings {
                let mut times = times.lock().unwrap();
                if times.len() < 120_000 {
                    times.push(health.frame_ms);
                }
            }
            if o.preview {
                shared.preview.store(Some(frame));
            }
        }
        if let Some(e) = error {
            session = None;
            health.connected = false;
            health.retries += 1;
            if matches!(
                e,
                LcdError::Busy(_) | LcdError::AccessDenied(_) | LcdError::Protocol(_)
            ) {
                backoff = 15;
            }
            health.status = format!("{e} · {backoff} 秒后重试");
            shared.log.log(&health.status);
            retry = Instant::now() + Duration::from_secs(backoff);
            backoff = (backoff * 2).min(30);
        }
        shared.health.store(Arc::new(health.clone()));
        let wait = if animated && (o.preview || session.is_some()) {
            let interval = opentrcc_protocol::schedule::ANIMATION_INTERVAL.as_micros() as u64;
            Duration::from_micros(interval - origin.elapsed().as_micros() as u64 % interval)
        } else if !o.preview && session.is_none() {
            retry
                .saturating_duration_since(Instant::now())
                .max(Duration::from_secs(1))
        } else {
            session
                .as_ref()
                .map(|s| s.next_keep_alive(Instant::now()))
                .unwrap_or(Duration::from_secs(1))
        };
        if rx.recv_timeout(wait) == Err(RecvTimeoutError::Disconnected) {
            break;
        }
    }
}

#[cfg(test)]
mod demand_tests {
    use super::*;
    fn options() -> Options {
        let library = crate::ThemeLibrary::new("missing-user".into(), "missing-bundle".into());
        Options {
            theme: Arc::new(library.find("overview-320x240").unwrap().clone()),
            preview: false,
            monitoring: false,
            streaming: false,
            fps: true,
            editor_bindings: None,
            pinned: None,
            gpu: None,
            hardware: false,
        }
    }
    #[test]
    fn overview_needs_fps_without_theme_binding_but_hidden_overview_does_not() {
        let mut o = options();
        assert!(!o.sample());
        o.preview = true;
        assert!(o.sample() && o.demand().fps);
        o.preview = false;
        o.streaming = true;
        assert!(!o.demand().fps);
        o.monitoring = true;
        assert!(o.demand().fps);
    }
    #[test]
    fn editor_combines_draft_and_stream_needs_and_keeps_sample_picker() {
        let mut o = options();
        o.editor_bindings = Some(vec!["net.down".into(), "fps.current".into()]);
        let live = o.demand();
        assert!(o.sample() && live.network && live.fps && !live.gpu);
        o.streaming = true;
        let both = o.demand();
        assert!(both.network && both.gpu && both.memory);
        o.streaming = false;
        o.editor_bindings = Some(vec![]);
        let sample = o.demand();
        assert!(o.sample() && !sample.network && !sample.fps && !sample.cpu_hardware && !sample.gpu);
    }
    #[test]
    fn hidden_layers_do_not_activate_sources() {
        let mut o = options();
        o.streaming = true;
        for layer in &mut Arc::make_mut(&mut o.theme).doc.layers {
            layer.visible = false;
        }
        assert_eq!(o.demand(), Demand::default());
    }
}
