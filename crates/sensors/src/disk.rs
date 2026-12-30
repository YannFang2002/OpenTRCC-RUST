//! Local Windows logical-volume counters. Never change diskperf settings.
use opentrcc_core::SensorSnapshotBuilder;
use windows_sys::Win32::System::Performance::*;

// Binding suffix, display name, unit, English PDH name, conversion factor.
pub(super) const METRICS: &[(&str, &str, &str, &str, f64)] = &[
    (
        "read.mib",
        "读取速度",
        "MiB/s",
        "Disk Read Bytes/sec",
        1. / 1048576.,
    ),
    (
        "write.mib",
        "写入速度",
        "MiB/s",
        "Disk Write Bytes/sec",
        1. / 1048576.,
    ),
    ("read.iops", "每秒读操作", "IOPS", "Disk Reads/sec", 1.),
    ("write.iops", "每秒写操作", "IOPS", "Disk Writes/sec", 1.),
    ("read.ms", "平均读延迟", "ms", "Avg. Disk sec/Read", 1000.),
    ("write.ms", "平均写延迟", "ms", "Avg. Disk sec/Write", 1000.),
    ("queue", "当前队列长度", "", "Current Disk Queue Length", 1.),
    ("busy", "活动时间", "%", "% Idle Time", 1.),
];

pub(super) struct VolumeQuery {
    query: isize,
    counters: Vec<(isize, String, usize)>,
}
impl VolumeQuery {
    pub fn open(drives: &[(char, u64, u64)]) -> Option<Self> {
        let mut handle = 0;
        // SAFETY: null data source means the live local system. The returned
        // handle owns all counters until it is closed by Drop on this thread.
        if unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut handle) } != 0 {
            return None;
        }
        let mut out = Self {
            query: handle,
            counters: vec![],
        };
        for (drive, _, _) in drives {
            for (i, (suffix, _, _, name, _)) in METRICS.iter().enumerate() {
                let path: Vec<u16> = format!(r"\LogicalDisk({drive}:)\{name}")
                    .encode_utf16()
                    .chain([0])
                    .collect();
                let mut counter = 0;
                // SAFETY: path is NUL terminated and remains alive across the call.
                if unsafe { PdhAddEnglishCounterW(handle, path.as_ptr(), 0, &mut counter) } == 0 {
                    out.counters.push((
                        counter,
                        format!("disk.{}.{suffix}", drive.to_ascii_lowercase()),
                        i,
                    ));
                }
            }
        }
        (!out.counters.is_empty()).then_some(out)
    }
    pub fn sample(&self, b: &mut SensorSnapshotBuilder) {
        // SAFETY: the query and its counters are owned together. Only inspect
        // the double after both the API result and CStatus indicate valid data.
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return;
        }
        for (counter, id, i) in &self.counters {
            let (suffix, _, unit, _, factor) = METRICS[*i];
            let mut result = std::mem::MaybeUninit::<PDH_FMT_COUNTERVALUE>::zeroed();
            let value = unsafe {
                if PdhGetFormattedCounterValue(
                    *counter,
                    PDH_FMT_DOUBLE,
                    std::ptr::null_mut(),
                    result.as_mut_ptr(),
                ) != 0
                {
                    continue;
                }
                let value = result.assume_init();
                if !matches!(value.CStatus, PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA) {
                    continue;
                }
                value.Anonymous.doubleValue
            };
            if !value.is_finite() || value < 0. {
                continue;
            }
            let sample = if suffix == "busy" {
                (100. - value).clamp(0., 100.)
            } else {
                value * factor
            };
            b.add_number(id, Some(sample), unit);
        }
    }
}
impl Drop for VolumeQuery {
    fn drop(&mut self) {
        // SAFETY: no copies of the owning query escape.
        unsafe {
            PdhCloseQuery(self.query);
        }
    }
}
