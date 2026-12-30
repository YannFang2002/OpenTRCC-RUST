//! Opt-in self terminating workload. No HID or PresentMon, no user profile writes.
use super::*;
use std::{ffi::OsString, fs::File, io::Write};
use windows_sys::Win32::{
    Foundation::FILETIME,
    System::{ProcessStatus::*, Threading::*},
};
const PHASES: &[&str] = &[
    "cold-tray",
    "overview",
    "editor",
    "hidden",
    "static",
    "animation",
    "live-window",
    "restored-tray",
    "stopped",
];

pub struct Profile {
    dir: tempfile::TempDir,
    report: File,
    theme: Option<Arc<ThemeEntry>>,
    pub sensors: bool,
    phase: usize,
    start: Instant,
    duration: Duration,
    animation_duration: Duration,
    next: Instant,
    ui: Vec<f64>,
}
impl Profile {
    pub fn data(&self) -> PathBuf {
        self.dir.path().into()
    }
    pub fn parse(args: &[OsString]) -> anyhow::Result<Option<Self>> {
        let value = |key: &str| args.windows(2).find(|a| a[0] == key).map(|a| &a[1]);
        if !args.iter().any(|s| s == "--profile-run") {
            return Ok(None);
        }
        let dest =
            PathBuf::from(value("--profile-run").ok_or_else(|| anyhow::anyhow!("请指定测试输出目录"))?);
        let seconds = |arg, default| -> anyhow::Result<Duration> {
            let n = value(arg)
                .map(|s| s.to_string_lossy().parse::<u64>())
                .transpose()?
                .unwrap_or(default);
            anyhow::ensure!((2..=86400).contains(&n), "测试时长应在 2 到 86400 秒之间");
            Ok(Duration::from_secs(n))
        };
        let duration = seconds("--phase-seconds", 5)?;
        let animation_duration = seconds("--seconds", duration.as_secs())?;
        let theme = value("--theme")
            .map(|p| ThemeEntry::open(&PathBuf::from(p)))
            .transpose()?;
        if let Some(t) = &theme {
            anyhow::ensure!(t.renderer()?.1, "请提供动态主题文件");
        }
        std::fs::create_dir_all(&dest)?;
        let mut report = File::create_new(dest.join("samples.csv"))?;
        writeln!(
            report,
            "phase,seconds,ws_mib,private_mib,cpu_ms,handles,rendered,sent,frame_p95_ms,ui_p95_ms,ui_frames,connected,process_ms"
        )?;
        let start = Instant::now();
        Ok(Some(Self {
            dir: tempfile::tempdir()?,
            report,
            theme: theme.map(Arc::new),
            sensors: args.iter().any(|s| s == "--profile-sensors"),
            phase: 0,
            start,
            duration,
            animation_duration,
            next: start,
            ui: Vec::new(),
        }))
    }
    pub fn frame(&mut self, elapsed: Duration) {
        if self.ui.len() < 10000 {
            self.ui.push(elapsed.as_secs_f64() * 1000.);
        }
    }
    pub fn tick(&mut self, d: &mut Desktop) -> anyhow::Result<Instant> {
        let now = Instant::now();
        if now < self.next || d.quitting {
            return Ok(self.next);
        }
        let elapsed = self.start.elapsed();
        let phase = PHASES[self.phase];
        let limit = if phase == "animation" {
            self.animation_duration
        } else {
            self.duration
        };
        let h = d.client.health();
        let end = elapsed >= limit;
        let metrics = process()?;
        let (mut frame_p95, mut ui_p95) = (0., 0.);
        if end {
            frame_p95 = p95(&mut d.client.take_timings());
            ui_p95 = p95(&mut self.ui);
        }
        writeln!(
            self.report,
            "{phase},{:.3},{:.2},{:.2},{:.2},{},{},{},{:.3},{:.3},{},{},{:.2}",
            elapsed.as_secs_f64(),
            metrics.ws,
            metrics.private,
            metrics.cpu,
            metrics.handles,
            h.rendered,
            h.sent,
            frame_p95,
            ui_p95,
            self.ui.len(),
            h.connected,
            metrics.age_ms
        )?;
        if end {
            if d.streaming {
                anyhow::ensure!(h.connected && frame_p95 > 0., "模拟显示失败 · {}", h.status);
            }
            if !d.hidden {
                anyhow::ensure!(!self.ui.is_empty(), "未绘制页面 · {phase}");
            }
            self.phase += 1;
            self.ui.clear();
            self.start = Instant::now();
            match PHASES.get(self.phase).copied() {
                Some("overview") => d.restore(),
                Some("editor") => d.switch(2),
                Some("hidden" | "restored-tray") => d.hide(),
                Some("static") => {
                    d.streaming = true;
                    d.configure();
                }
                Some("animation") => {
                    d.active = self
                        .theme
                        .take()
                        .unwrap_or_else(|| Arc::new(d.library.find("aurora-320x240").unwrap().clone()));
                    d.configure();
                }
                Some("live-window") => {
                    d.switch(0);
                    d.restore();
                }
                Some("stopped") => {
                    d.streaming = false;
                    d.configure();
                }
                _ => d.close(),
            }
        }
        self.next = if end {
            self.start
        } else {
            (now + Duration::from_millis(250)).min(self.start + limit)
        };
        Ok(self.next)
    }
}
fn p95(data: &mut [f64]) -> f64 {
    if data.is_empty() {
        return 0.;
    }
    let index = (data.len() * 95).div_ceil(100) - 1;
    *data.select_nth_unstable_by(index, f64::total_cmp).1
}
pub struct Process {
    pub age_ms: f64,
    pub ws: f64,
    pub private: f64,
    pub cpu: f64,
    pub handles: u32,
}
pub fn process() -> std::io::Result<Process> {
    // SAFETY: contiguous Windows structures with exact byte lengths. The
    // process pseudo-handle belongs to this process and must not be closed.
    unsafe {
        let p = GetCurrentProcess();
        let mut mem: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        mem.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let mut created: FILETIME = std::mem::zeroed();
        let (mut exited, mut kernel, mut user) = (created, created, created);
        let mut handles = 0;
        if GetProcessMemoryInfo(p, (&raw mut mem).cast(), mem.cb) == 0
            || GetProcessTimes(p, &mut created, &mut exited, &mut kernel, &mut user) == 0
            || GetProcessHandleCount(p, &mut handles) == 0
        {
            return Err(std::io::Error::last_os_error());
        }
        let millis =
            |t: FILETIME| (((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64) as f64 / 10000.;
        let mut now = created;
        windows_sys::Win32::System::SystemInformation::GetSystemTimeAsFileTime(&mut now);
        Ok(Process {
            age_ms: millis(now) - millis(created),
            ws: mem.WorkingSetSize as f64 / 1048576.,
            private: mem.PrivateUsage as f64 / 1048576.,
            cpu: millis(kernel) + millis(user),
            handles,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nearest_rank() {
        let mut times = (1..=20).rev().map(f64::from).collect::<Vec<_>>();
        assert_eq!(p95(&mut times), 19.);
        assert_eq!(p95(&mut []), 0.);
    }
}
