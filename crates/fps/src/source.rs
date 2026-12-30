use std::collections::HashSet;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use opentrcc_core::{SensorSnapshotBuilder, SensorValue};

use crate::{FrameRateTracker, PresentMonCsvParser};

const IGNORED: &[&str] = &[
    "dwm",
    "explorer",
    "SearchHost",
    "ShellExperienceHost",
    "ApplicationFrameHost",
    "StartMenuExperienceHost",
    "TextInputHost",
    "OpenTRCC",
    "OpenTRCC-Rust",
    "PresentMon",
];

/// Owns a PresentMon child process and feeds its CSV stream into a tracker.
pub struct PresentMonSource {
    executable: Option<PathBuf>,
    session_name: String,
    tracker: Arc<Mutex<FrameRateTracker>>,
    failure: Arc<Mutex<Option<String>>>,
    stop: Arc<AtomicBool>,
    child: Option<Child>,
    readers: Vec<JoinHandle<()>>,
    started: Instant,
    pinned_process: Option<String>,
    collect_display_sources: bool,
}

impl PresentMonSource {
    pub fn new(executable: Option<PathBuf>, session_name: Option<String>) -> Self {
        let session_name =
            session_name.unwrap_or_else(|| format!("OpenTRCC-Rust-FPS-{}", std::process::id()));
        let tracker = Arc::new(Mutex::new(FrameRateTracker::new(qpc_frequency())));
        let failure = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let mut source = Self {
            executable: executable.or_else(find_executable),
            session_name,
            tracker,
            failure,
            stop,
            child: None,
            readers: Vec::new(),
            started: Instant::now(),
            pinned_process: None,
            collect_display_sources: true,
        };
        source.start();
        source
    }

    pub fn session_name(&self) -> &str {
        &self.session_name
    }

    pub fn set_pinned_process(&mut self, pinned: Option<String>) {
        self.pinned_process = pinned;
    }

    pub fn set_collect_display_sources(&mut self, enabled: bool) {
        self.collect_display_sources = enabled;
    }

    pub fn is_available(&mut self) -> bool {
        self.child
            .as_mut()
            .is_some_and(|child| child.try_wait().ok().flatten().is_none())
            && self.failure.lock().ok().is_some_and(|f| f.is_none())
    }

    pub fn unavailable_reason(&mut self) -> Option<String> {
        if let Ok(failure) = self.failure.lock()
            && let Some(message) = failure.as_ref()
        {
            return Some(message.clone());
        }
        if self.executable.is_none() {
            return Some("找不到 PresentMon.exe".into());
        }
        self.child.as_mut().and_then(|child| {
            child
                .try_wait()
                .ok()
                .flatten()
                .map(|status| format!("PresentMon 已退出，退出码 {status}"))
        })
    }

    pub fn poll_into(&mut self, builder: &mut SensorSnapshotBuilder) {
        if !self.is_available() {
            builder.mark_unavailable("fps.current");
            builder.mark_unavailable("fps.low1");
            builder.add_number("fps.stale", Some(1.0), "");
            builder.add(
                "fps.reason",
                SensorValue::text(
                    self.unavailable_reason().unwrap_or_else(|| "采集不可用".into()),
                    "",
                ),
            );
            return;
        }
        let foreground = foreground_process_id();
        let reading = self
            .tracker
            .lock()
            .map(|mut tracker| tracker.measure(qpc_now(), foreground, self.pinned_process.as_deref()))
            .unwrap_or_default();
        builder.add_number("fps.current", reading.current, "FPS");
        builder.add_number("fps.low1", reading.low_1, "FPS");
        builder.add_number(
            "fps.stale",
            Some(if reading.current.is_some() { 0.0 } else { 1.0 }),
            "",
        );
        if let Some(application) = &reading.application {
            builder.add("fps.process", SensorValue::text(application.clone(), ""));
        }
        if let Some(pinned) = &self.pinned_process {
            builder.add("fps.pinned", SensorValue::text(pinned.clone(), ""));
        }
        if let Some(reason) = reading.unavailable_reason {
            builder.add("fps.reason", SensorValue::text(reason, ""));
        }
        if let Some(chain) = reading.swap_chain {
            builder.add("fps.swapchain", SensorValue::text(chain, ""));
        }
        if !self.collect_display_sources || reading.displays.is_empty() {
            return;
        }
        let active = active_display_sources();
        for (source, fps) in reading.displays {
            if active.as_ref().is_some_and(|ids| !ids.contains(&source)) {
                continue;
            }
            builder.add_number(&format!("fps.d{source}.current"), Some(fps), "FPS");
            builder.add(
                &format!("fps.d{source}.process"),
                SensorValue::text(reading.application.clone().unwrap_or_default(), ""),
            );
        }
    }

    fn start(&mut self) {
        let Some(executable) = self.executable.clone() else {
            return;
        };
        let mut command = Command::new(&executable);
        command
            .args([
                "--output_stdout",
                "--no_console_stats",
                "--session_name",
                &self.session_name,
                "--qpc_time",
                "--write_display_metadata",
                "--track_frame_type",
                "--no_track_gpu",
                "--no_track_input",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        match command.spawn() {
            Ok(mut child) => {
                let stdout = child.stdout.take();
                let stderr = child.stderr.take();
                self.child = Some(child);
                self.started = Instant::now();
                if let Some(stdout) = stdout {
                    let tracker = Arc::clone(&self.tracker);
                    let failure = Arc::clone(&self.failure);
                    let stop = Arc::clone(&self.stop);
                    self.readers.push(thread::spawn(move || {
                        read_stdout(stdout, tracker, failure, stop);
                    }));
                }
                if let Some(stderr) = stderr {
                    let failure = Arc::clone(&self.failure);
                    let stop = Arc::clone(&self.stop);
                    self.readers.push(thread::spawn(move || {
                        let mut reader = BufReader::new(stderr);
                        let mut line = String::new();
                        while !stop.load(Ordering::Relaxed)
                            && reader.read_line(&mut line).is_ok_and(|n| n > 0)
                        {
                            let message = line.trim();
                            if message.to_ascii_lowercase().starts_with("error:")
                                && let Ok(mut failure) = failure.lock()
                            {
                                *failure = Some(message.to_string());
                            }
                            line.clear();
                        }
                    }));
                }
            }
            Err(error) => {
                if let Ok(mut failure) = self.failure.lock() {
                    *failure = Some(format!("启动 PresentMon 失败：{error}"));
                }
            }
        }
    }
}

impl Drop for PresentMonSource {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let Some(mut child) = self.child.take() else {
            return;
        };
        if child.try_wait().ok().flatten().is_none() {
            if let Some(executable) = &self.executable {
                let _ = Command::new(executable)
                    .args([
                        "--terminate_existing_session",
                        "--session_name",
                        &self.session_name,
                    ])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
            let deadline = Instant::now() + Duration::from_millis(600);
            while Instant::now() < deadline && child.try_wait().ok().flatten().is_none() {
                thread::sleep(Duration::from_millis(20));
            }
            if child.try_wait().ok().flatten().is_none() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        for reader in self.readers.drain(..) {
            let _ = reader.join();
        }
    }
}

fn read_stdout(
    stdout: impl std::io::Read,
    tracker: Arc<Mutex<FrameRateTracker>>,
    failure: Arc<Mutex<Option<String>>>,
    stop: Arc<AtomicBool>,
) {
    let mut parser = PresentMonCsvParser::new();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    while !stop.load(Ordering::Relaxed) && reader.read_line(&mut line).is_ok_and(|n| n > 0) {
        if parser.try_read_header(&line) {
            if !parser.has_present_qpc() {
                if let Ok(mut failure) = failure.lock() {
                    *failure = Some("PresentMon 未输出提交时间戳，请使用随附的 2.6 版本".into());
                }
                return;
            }
        } else if let Some(mut frame) = parser.try_parse(&line)
            && !frame.generated
        {
            if frame.application.is_empty() || frame.application == "<unknown>" {
                frame.application = resolve_process_name(frame.process_id);
            }
            let stem = Path::new(&frame.application)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            if !IGNORED.iter().any(|ignored| stem.eq_ignore_ascii_case(ignored))
                && let Ok(mut tracker) = tracker.lock()
            {
                tracker.add(&frame);
            }
        }
        line.clear();
    }
}

fn find_executable() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(executable) = std::env::current_exe()
        && let Some(directory) = executable.parent()
    {
        candidates.push(directory.join("PresentMon.exe"));
        candidates.push(directory.join("third_party/presentmon/PresentMon.exe"));
    }
    candidates.push(PathBuf::from("third_party/presentmon/PresentMon.exe"));
    candidates.into_iter().find(|path| path.is_file())
}

fn resolve_process_name(pid: i32) -> String {
    let mut system = sysinfo::System::new();
    let pid = sysinfo::Pid::from_u32(pid.max(0) as u32);
    system.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::Some(&[pid]),
        true,
        sysinfo::ProcessRefreshKind::nothing(),
    );
    system
        .process(pid)
        .map(|process| process.name().to_string_lossy().to_string())
        .unwrap_or_else(|| format!("PID {}", pid.as_u32()))
}

pub fn foreground_process_id() -> i32 {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
        unsafe {
            let window = GetForegroundWindow();
            if window.is_null() {
                return 0;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(window, &mut pid);
            pid as i32
        }
    }
    #[cfg(not(windows))]
    {
        0
    }
}

fn active_display_sources() -> Option<HashSet<i32>> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Devices::Display::{
            DISPLAYCONFIG_PATH_INFO, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
        };
        let mut path_count = 0u32;
        let mut mode_count = 0u32;
        unsafe {
            if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count) != 0
                || path_count == 0
                || mode_count == 0
            {
                return None;
            }
            let mut paths = vec![std::mem::zeroed::<DISPLAYCONFIG_PATH_INFO>(); path_count as usize];
            let mut modes =
                vec![
                    std::mem::zeroed::<windows_sys::Win32::Devices::Display::DISPLAYCONFIG_MODE_INFO>();
                    mode_count as usize
                ];
            if QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut path_count,
                paths.as_mut_ptr(),
                &mut mode_count,
                modes.as_mut_ptr(),
                std::ptr::null_mut(),
            ) != 0
            {
                return None;
            }
            let mut sources = HashSet::new();
            let mut ambiguous = HashSet::new();
            for path in paths.iter().take(path_count as usize) {
                let id = path.sourceInfo.id as i32;
                if !sources.insert(id) {
                    ambiguous.insert(id);
                }
            }
            sources.retain(|id| !ambiguous.contains(id));
            Some(sources)
        }
    }
    #[cfg(not(windows))]
    {
        None
    }
}

fn qpc_frequency() -> i64 {
    #[cfg(windows)]
    {
        let mut frequency = 0i64;
        unsafe {
            windows_sys::Win32::System::Performance::QueryPerformanceFrequency(&mut frequency);
        }
        frequency.max(1)
    }
    #[cfg(not(windows))]
    {
        1_000_000
    }
}

fn qpc_now() -> i64 {
    #[cfg(windows)]
    {
        let mut value = 0i64;
        unsafe {
            windows_sys::Win32::System::Performance::QueryPerformanceCounter(&mut value);
        }
        value
    }
    #[cfg(not(windows))]
    {
        self::monotonic_fallback()
    }
}

#[cfg(not(windows))]
fn monotonic_fallback() -> i64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_micros() as i64
}
