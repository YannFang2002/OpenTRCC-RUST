use crate::{Demand, SensorSource};
use opentrcc_core::{SensorDescriptor, SensorSnapshotBuilder, SensorValue};
use std::time::{Duration, Instant};
use windows_sys::{
    Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessorPerformanceInformation},
    Win32::{
        NetworkManagement::IpHelper::*,
        Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives},
        System::{
            Power::*,
            SystemInformation::*,
            Threading::{ALL_PROCESSOR_GROUPS, GetActiveProcessorCount},
            WindowsProgramming::{DRIVE_FIXED, SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION as Counter},
        },
    },
};
const GB: f64 = 1073741824.;

pub struct SystemSource {
    previous: Vec<Counter>,
    count: usize,
    demand: Demand,
    disk: Vec<(char, u64, u64)>,
    io: Option<crate::disk::VolumeQuery>,
    tried_io: bool,
    next_disk: Instant,
}
impl SystemSource {
    pub fn new() -> Self {
        // SAFETY: documented constant requests the total across all processor groups.
        let count = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) as usize }.max(1);
        Self {
            count,
            previous: Vec::new(),
            demand: Demand::all(),
            disk: vec![],
            io: None,
            tried_io: false,
            next_disk: Instant::now(),
        }
    }
    pub fn set_demand(&mut self, demand: Demand) {
        if !demand.disk_io {
            self.io = None;
            self.tried_io = false;
        }
        self.demand = demand;
    }
    fn processor(&mut self, b: &mut SensorSnapshotBuilder) {
        let count = self.count;
        b.add_number("cpu.threads", Some(count as f64), "");
        // SAFETY: both APIs write arrays of the corresponding Win32 structures. All
        // fields are integers. Only consume records fully returned on success.
        let mut data = vec![unsafe { std::mem::zeroed::<Counter>() }; count];
        let mut len = 0;
        if unsafe {
            NtQuerySystemInformation(
                SystemProcessorPerformanceInformation,
                data.as_mut_ptr().cast(),
                size_of_val(&data[..]) as u32,
                &mut len,
            )
        } >= 0
        {
            data.truncate(len as usize / size_of::<Counter>());
            if !data.is_empty() && self.previous.len() == data.len() {
                let (mut idle, mut total) = (0, 0);
                for (i, (a, z)) in self.previous.iter().zip(&data).enumerate() {
                    let idle_delta = (z.IdleTime - a.IdleTime).max(0) as u64;
                    let total_delta =
                        ((z.KernelTime - a.KernelTime) + (z.UserTime - a.UserTime)).max(0) as u64;
                    idle += idle_delta;
                    total += total_delta;
                    if self.demand.logical {
                        b.add_number(
                            &format!("cpu.load.thread.{}", i + 1),
                            usage(idle_delta, total_delta),
                            "%",
                        );
                    }
                }
                b.add_number("cpu.load.total", usage(idle, total), "%");
            }
            self.previous = data;
        }
        if self.demand.logical {
            let mut power = vec![unsafe { std::mem::zeroed::<PROCESSOR_POWER_INFORMATION>() }; count];
            if unsafe {
                CallNtPowerInformation(
                    ProcessorInformation,
                    std::ptr::null(),
                    0,
                    power.as_mut_ptr().cast(),
                    size_of_val(&power[..]) as u32,
                )
            } == 0
            {
                for (i, p) in power.iter().enumerate() {
                    b.add_number(
                        &format!("cpu.clock.thread.{}", i + 1),
                        (p.CurrentMhz > 0).then_some(p.CurrentMhz as f64),
                        "MHz",
                    );
                }
            }
        }
    }
    pub fn extend_descriptors(&self, descriptors: &mut Vec<SensorDescriptor>) {
        let mut add = |id: String, name: String, unit: &str, category: &str| {
            descriptors.push(SensorDescriptor {
                id,
                name,
                unit: unit.into(),
                category: category.into(),
                source: "system".into(),
            })
        };
        for (drive, _, _) in &self.disk {
            for (suffix, name, unit) in [
                ("load", "使用率", "%"),
                ("free.gb", "可用空间", "GB"),
                ("total.gb", "容量", "GB"),
            ]
            .into_iter()
            .chain(crate::disk::METRICS.iter().map(|m| (m.0, m.1, m.2)))
            {
                add(
                    format!("disk.{}.{suffix}", drive.to_ascii_lowercase()),
                    format!("{drive} 盘 · {name}"),
                    unit,
                    "磁盘",
                );
            }
        }
        // The catalogue is independent of the counters needed by the current draft.
        for i in 1..=self.count {
            add(
                format!("cpu.load.thread.{i}"),
                format!("逻辑处理器 {i} · 负载"),
                "%",
                "CPU",
            );
            add(
                format!("cpu.clock.thread.{i}"),
                format!("逻辑处理器 {i} · 系统报告频率"),
                "MHz",
                "CPU",
            );
        }
    }
}
fn usage(idle: u64, total: u64) -> Option<f64> {
    (total > 0).then(|| total.saturating_sub(idle) as f64 * 100. / total as f64)
}
impl Default for SystemSource {
    fn default() -> Self {
        Self::new()
    }
}
impl SensorSource for SystemSource {
    fn id(&self) -> &'static str {
        "system"
    }
    fn name(&self) -> &'static str {
        "Windows 系统计数器"
    }
    fn available(&self) -> bool {
        true
    }
    fn unavailable_reason(&self) -> Option<String> {
        None
    }
    fn poll(&mut self, b: &mut SensorSnapshotBuilder) {
        let demand = self.demand;
        if demand.cpu || demand.logical {
            self.processor(b);
        }
        if demand.memory {
            let mut info: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
            info.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
            if unsafe { GlobalMemoryStatusEx(&mut info) } != 0 && info.ullTotalPhys > 0 {
                let used = info.ullTotalPhys.saturating_sub(info.ullAvailPhys) as f64;
                b.add_number("mem.load", Some(used * 100. / info.ullTotalPhys as f64), "%");
                b.add_number("mem.used.gb", Some(used / GB), "GB");
                b.add_number("mem.total.gb", Some(info.ullTotalPhys as f64 / GB), "GB");
                b.add_number("mem.free.gb", Some(info.ullAvailPhys as f64 / GB), "GB");
                b.add_number("mem.commit.limit", Some(info.ullTotalPageFile as f64 / GB), "GB");
                b.add_number("mem.commit.free", Some(info.ullAvailPageFile as f64 / GB), "GB");
            }
        }
        if demand.network
            && let Some((rx, tx)) = network()
        {
            b.add_number("net.rx.bytes", Some(rx as f64), "B");
            b.add_number("net.tx.bytes", Some(tx as f64), "B");
        }
        b.add_number(
            "uptime.hours",
            Some(unsafe { GetTickCount64() } as f64 / 3600000.),
            "h",
        );
        if demand.foreground {
            match foreground_application() {
                Ok(name) => b.add("app.foreground", SensorValue::text(name, "")),
                Err(_) => b.mark_unavailable("app.foreground"),
            }
        }
        if demand.disk {
            if Instant::now() >= self.next_disk {
                let next = disks();
                if self.disk.iter().map(|d| d.0).ne(next.iter().map(|d| d.0)) || self.io.is_none() {
                    self.io = None;
                    self.tried_io = false;
                }
                self.disk = next;
                self.next_disk = Instant::now() + Duration::from_secs(15);
            }
            if demand.disk_io && !self.tried_io {
                self.tried_io = true;
                self.io = crate::disk::VolumeQuery::open(&self.disk);
            }
            if let Some(io) = &self.io {
                io.sample(b);
            }
            for (drive, total, free) in &self.disk {
                let prefix = format!("disk.{}", drive.to_ascii_lowercase());
                b.add_number(
                    &format!("{prefix}.load"),
                    Some(100. * total.saturating_sub(*free) as f64 / *total as f64),
                    "%",
                );
                b.add_number(&format!("{prefix}.free.gb"), Some(*free as f64 / GB), "GB");
                b.add_number(&format!("{prefix}.total.gb"), Some(*total as f64 / GB), "GB");
            }
        }
    }
}
fn disks() -> Vec<(char, u64, u64)> {
    let mut out = vec![];
    let mask = unsafe { GetLogicalDrives() };
    for i in 0..26 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let drive = b'A' + i;
        let root = [drive as u16, 58, 92, 0];
        let (mut total, mut free) = (0, 0);
        // SAFETY: null-terminated drive root and two live u64 output parameters.
        if unsafe { GetDriveTypeW(root.as_ptr()) } == DRIVE_FIXED
            && unsafe { GetDiskFreeSpaceExW(root.as_ptr(), std::ptr::null_mut(), &mut total, &mut free) } != 0
            && total > 0
        {
            out.push((drive as char, total, free));
        }
    }
    out
}
fn network() -> Option<(u64, u64)> {
    // SAFETY: GetIfTable2 allocates NumEntries rows immediately following the
    // header. Borrow them only until FreeMibTable releases the allocation.
    unsafe {
        let mut table = std::ptr::null_mut();
        if GetIfTable2(&mut table) != 0 || table.is_null() {
            return None;
        }
        let rows = std::slice::from_raw_parts(
            std::ptr::addr_of!((*table).Table).cast::<MIB_IF_ROW2>(),
            (*table).NumEntries as usize,
        );
        let sums = rows
            .iter()
            .filter(|row| row.Type != IF_TYPE_SOFTWARE_LOOPBACK)
            .fold((0u64, 0u64), |(rx, tx), row| {
                (rx.saturating_add(row.InOctets), tx.saturating_add(row.OutOctets))
            });
        FreeMibTable(table.cast());
        Some(sums)
    }
}

#[cfg(windows)]
fn foreground_application() -> Result<String, String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    unsafe {
        let window = GetForegroundWindow();
        if window.is_null() {
            return Err("当前没有前台窗口".into());
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(window, &mut pid);
        if pid == 0 {
            return Err("无法获取前台窗口 PID".into());
        }
        use windows_sys::Win32::{
            Foundation::CloseHandle,
            System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW},
        };
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return Err(format!("无法访问进程 {pid}"));
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(handle);
        if ok == 0 {
            return Err("无法读取前台进程名称".into());
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        Ok(std::path::Path::new(&path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned())
    }
}

#[cfg(not(windows))]
fn foreground_application() -> Result<String, String> {
    Err("仅支持 Windows".into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn cpu_delta_never_invents_idle_data() {
        assert_eq!(super::usage(0, 0), None);
        assert_eq!(super::usage(60, 100), Some(40.));
        assert_eq!(super::usage(105, 100), Some(0.));
    }
}
