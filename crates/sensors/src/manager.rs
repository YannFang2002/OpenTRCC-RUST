use std::path::Path;
use std::time::Instant;

use opentrcc_core::{SensorDescriptor, SensorSnapshot, SensorSnapshotBuilder, SensorSourceStatus};

use crate::SensorSource;
use crate::amd_cpu::AmdCpuSource;
use crate::amd_gpu::AmdGpuSource;
use crate::system::SystemSource;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Demand {
    pub cpu: bool,
    pub logical: bool,
    pub cpu_hardware: bool,
    pub gpu: bool,
    pub memory: bool,
    pub disk: bool,
    pub disk_io: bool,
    pub network: bool,
    pub foreground: bool,
    pub fps: bool,
}
impl Demand {
    pub fn all() -> Self {
        Self {
            cpu: true,
            logical: true,
            cpu_hardware: true,
            gpu: true,
            memory: true,
            disk: true,
            disk_io: true,
            network: true,
            foreground: true,
            fps: true,
        }
    }
    pub fn for_bindings(ids: impl IntoIterator<Item = String>) -> Self {
        let mut d = Self::default();
        for id in ids {
            match id.as_str() {
                "cpu.load.total" | "cpu.threads" => d.cpu = true,
                id if id.starts_with("cpu.load.thread.") || id.starts_with("cpu.clock.thread.") => {
                    d.logical = true
                }
                id if id.starts_with("cpu.") => d.cpu_hardware = true,
                id if id.starts_with("gpu.") => d.gpu = true,
                id if id.starts_with("mem.") => d.memory = true,
                id if id.starts_with("net.") => d.network = true,
                id if id.starts_with("disk.") => {
                    d.disk = true;
                    d.disk_io |= id
                        .splitn(3, '.')
                        .nth(2)
                        .is_some_and(|suffix| crate::disk::METRICS.iter().any(|m| m.0 == suffix));
                }
                id if id.starts_with("fps.") => d.fps = true,
                "app.foreground" => d.foreground = true,
                _ => {}
            }
        }
        d
    }
}

pub struct SensorManager {
    system: SystemSource,
    cpu: Option<AmdCpuSource>,
    gpu: Option<AmdGpuSource>,
    cpu_reason: Option<String>,
    gpu_reason: Option<String>,
    last_sample: Option<Instant>,
    previous_network: Option<(u64, u64)>,
}
impl SensorManager {
    pub fn new(module_hint: Option<&Path>, preferred_gpu: Option<&str>, enable_hardware: bool) -> Self {
        Self::with_demand(module_hint, preferred_gpu, enable_hardware, Demand::all())
    }
    pub fn with_demand(
        module_hint: Option<&Path>,
        preferred_gpu: Option<&str>,
        enable_hardware: bool,
        demand: Demand,
    ) -> Self {
        let mut system = SystemSource::new();
        system.set_demand(demand);
        let mut cpu = None;
        let mut cpu_reason = None;
        let mut gpu = None;
        let mut gpu_reason = None;
        let cpu_name = system_cpu_brand();
        if enable_hardware && demand.cpu_hardware && cpu_name.to_ascii_lowercase().contains("amd") {
            match AmdCpuSource::open(&cpu_name, module_hint) {
                Ok(source) => cpu = Some(source),
                Err(reason) => cpu_reason = Some(reason),
            }
        } else {
            cpu_reason = Some(
                if enable_hardware {
                    "当前主题未使用 AMD CPU 遥测或处理器不支持"
                } else {
                    "硬件传感器已禁用"
                }
                .into(),
            );
        }
        if enable_hardware && demand.gpu {
            match AmdGpuSource::open(preferred_gpu) {
                Ok(source) => gpu = Some(source),
                Err(reason) => gpu_reason = Some(reason),
            }
        } else {
            gpu_reason = Some(
                if enable_hardware {
                    "当前主题未使用 GPU 遥测"
                } else {
                    "硬件传感器已禁用"
                }
                .into(),
            );
        }
        Self {
            system,
            cpu,
            gpu,
            cpu_reason,
            gpu_reason,
            last_sample: None,
            previous_network: None,
        }
    }

    pub fn set_demand(&mut self, demand: Demand) {
        self.system.set_demand(demand);
    }
    pub fn sample(&mut self) -> SensorSnapshot {
        let now = Instant::now();
        let elapsed = self.last_sample.map_or(1.0, |previous| {
            now.duration_since(previous).as_secs_f64().max(0.001)
        });
        self.last_sample = Some(now);
        let mut builder = SensorSnapshotBuilder::default();
        self.system.poll(&mut builder);
        if let (Some(rx), Some(tx)) = (builder.number("net.rx.bytes"), builder.number("net.tx.bytes")) {
            let previous = self.previous_network.replace((rx as u64, tx as u64));
            if let Some((old_rx, old_tx)) = previous {
                let down = (rx - old_rx as f64).max(0.0) / elapsed / 1_048_576.0;
                let up = (tx - old_tx as f64).max(0.0) / elapsed / 1_048_576.0;
                builder.add_number("net.down", Some(down), "MB/s");
                builder.add_number("net.up", Some(up), "MB/s");
            } else {
                builder.add_number("net.down", Some(0.0), "MB/s");
                builder.add_number("net.up", Some(0.0), "MB/s");
            }
        }
        if let Some(source) = self.cpu.as_mut() {
            source.poll(&mut builder);
            self.cpu_reason = source.unavailable_reason();
        } else {
            builder.mark_unavailable("cpu.temp.package");
            builder.mark_unavailable("cpu.power.package");
        }
        if let Some(source) = self.gpu.as_mut() {
            source.poll(&mut builder);
            self.gpu_reason = source.unavailable_reason();
        } else {
            builder.mark_unavailable("gpu.temp.core");
            builder.mark_unavailable("gpu.load.core");
        }
        builder.build()
    }

    pub fn descriptors(&self) -> Vec<SensorDescriptor> {
        let defs = [
            ("cpu.temp.package", "CPU 封装温度", "°C", "amd-cpu", "CPU"),
            ("cpu.load.total", "CPU 总占用", "%", "system", "CPU"),
            ("cpu.power.package", "CPU 封装功耗", "W", "amd-cpu", "CPU"),
            ("cpu.threads", "逻辑处理器数量", "", "system", "CPU"),
            ("cpu.temp.max", "最高核心温度", "°C", "amd-cpu", "CPU"),
            ("cpu.temp.headroom", "温度余量", "°C", "amd-cpu", "CPU"),
            ("cpu.voltage.core", "CPU 核心电压", "V", "amd-cpu", "CPU"),
            ("cpu.power.core", "CPU 核心功耗", "W", "amd-cpu", "CPU"),
            ("gpu.power.board", "整卡功耗", "W", "amd-gpu", "GPU"),
            ("gpu.temp.intake", "进风温度", "°C", "amd-gpu", "GPU"),
            ("gpu.voltage.core", "GPU 核心电压", "mV", "amd-gpu", "GPU"),
            ("gpu.mem.total", "总显存", "GB", "amd-gpu", "GPU"),
            ("gpu.mem.free", "可用显存", "GB", "amd-gpu", "GPU"),
            ("gpu.mem.load", "显存占用", "%", "amd-gpu", "GPU"),
            ("gpu.temp.core", "GPU 核心温度", "°C", "amd-gpu", "GPU"),
            ("gpu.temp.hotspot", "GPU 热点温度", "°C", "amd-gpu", "GPU"),
            ("gpu.load.core", "GPU 核心占用", "%", "amd-gpu", "GPU"),
            ("gpu.power.package", "GPU 功耗", "W", "amd-gpu", "GPU"),
            ("gpu.mem.used", "显存已用", "GB", "amd-gpu", "GPU"),
            ("gpu.fan.rpm", "GPU 风扇", "RPM", "amd-gpu", "GPU"),
            ("gpu.clock.core", "GPU 核心频率", "MHz", "amd-gpu", "GPU"),
            ("gpu.clock.memory", "GPU 显存频率", "MHz", "amd-gpu", "GPU"),
            ("mem.load", "内存占用", "%", "system", "内存"),
            ("mem.used.gb", "已用内存", "GB", "system", "内存"),
            ("mem.total.gb", "总内存", "GB", "system", "内存"),
            ("mem.free.gb", "可用内存", "GB", "system", "内存"),
            ("mem.commit.limit", "提交上限", "GB", "system", "内存"),
            ("mem.commit.free", "可用提交量", "GB", "system", "内存"),
            ("net.rx.bytes", "网络接收累计", "B", "system", "网络"),
            ("net.tx.bytes", "网络发送累计", "B", "system", "网络"),
            ("net.down", "网络下行", "MB/s", "system", "网络"),
            ("net.up", "网络上行", "MB/s", "system", "网络"),
            ("uptime.hours", "系统运行时间", "h", "system", "系统"),
            ("app.foreground", "前台应用", "", "system", "系统"),
        ];
        let mut out = defs
            .into_iter()
            .map(|(id, name, unit, source, category)| SensorDescriptor {
                id: id.into(),
                name: name.into(),
                unit: unit.into(),
                source: source.into(),
                category: category.into(),
            })
            .collect();
        self.system.extend_descriptors(&mut out);
        out
    }

    pub fn statuses(&self) -> Vec<SensorSourceStatus> {
        vec![
            SensorSourceStatus {
                id: "system".into(),
                name: "Windows 系统计数器".into(),
                reason: None,
            },
            SensorSourceStatus {
                id: "amd-cpu".into(),
                name: "PawnIO / AMD SMN".into(),
                reason: self.cpu_reason.clone(),
            },
            SensorSourceStatus {
                id: "amd-gpu".into(),
                name: "AMD ADLX".into(),
                reason: self.gpu_reason.clone(),
            },
        ]
    }

    pub fn gpu_name(&self) -> Option<String> {
        self.gpu.as_ref().map(|source| source.info().name.clone())
    }
}

fn system_cpu_brand() -> String {
    use windows_sys::Win32::System::Registry::*;
    let mut text = [0u16; 128];
    let mut len = size_of_val(&text) as u32;
    let path = windows_sys::w!("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0");
    if unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            path,
            windows_sys::w!("ProcessorNameString"),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            text.as_mut_ptr().cast(),
            &mut len,
        )
    } != 0
    {
        return String::new();
    }
    String::from_utf16_lossy(&text[..(len as usize / 2).saturating_sub(1)])
        .trim()
        .into()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disk_rates_are_opt_in() {
        assert!(!Demand::for_bindings(["disk.c.free.gb".into()]).disk_io);
        for (suffix, ..) in crate::disk::METRICS {
            let d = Demand::for_bindings([format!("disk.c.{suffix}"), "disk.d.load".into()]);
            assert!(d.disk && d.disk_io && !d.cpu_hardware && !d.gpu);
        }
    }
    #[test]
    fn cpu_load_does_not_open_hardware() {
        let d = Demand::for_bindings(["cpu.load.total".into(), "mem.load".into()]);
        assert!(d.cpu && d.memory && !d.logical && !d.cpu_hardware && !d.gpu && !d.fps);
    }
}
