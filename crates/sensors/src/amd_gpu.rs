use opentrcc_core::SensorSnapshotBuilder;

use crate::SensorSource;

#[derive(Debug, Clone)]
pub struct AmdGpuInfo {
    pub name: String,
    pub total_vram_mb: u32,
}

#[cfg(all(windows, feature = "hardware"))]
pub struct AmdGpuSource {
    gpu: adlx_lite::Gpu,
    _helper: adlx_lite::AdlxHelper,
    info: AmdGpuInfo,
    last_error: Option<String>,
}

#[cfg(all(windows, feature = "hardware"))]
impl AmdGpuSource {
    pub fn open(preferred_name: Option<&str>) -> Result<Self, String> {
        let helper = adlx_lite::AdlxHelper::new().map_err(|e| format!("初始化 AMD ADLX 失败：{e}"))?;
        let gpus = helper
            .system()
            .gpus()
            .map_err(|e| format!("枚举 AMD GPU 失败：{e}"))?;
        let mut candidates = Vec::new();
        for gpu in gpus.iter() {
            let name = gpu.name().unwrap_or("AMD GPU").trim().to_string();
            let total_vram_mb = gpu.total_vram().unwrap_or(0);
            candidates.push((gpu, AmdGpuInfo { name, total_vram_mb }));
        }
        if candidates.is_empty() {
            return Err("ADLX 未报告可监控的 AMD GPU".into());
        }
        let preferred = preferred_name.map(str::trim).filter(|s| !s.is_empty());
        let selected_index = preferred
            .and_then(|wanted| {
                candidates
                    .iter()
                    .position(|(_, info)| info.name.eq_ignore_ascii_case(wanted))
            })
            .or_else(|| {
                candidates.iter().position(|(_, info)| {
                    let lower = info.name.to_ascii_lowercase();
                    (lower.contains("rx ") || lower.contains("radeon pro")) && !lower.contains("graphics")
                })
            })
            .unwrap_or(0);
        let (gpu, info) = candidates.swap_remove(selected_index);
        Ok(Self {
            _helper: helper,
            gpu,
            info,
            last_error: None,
        })
    }

    pub fn info(&self) -> &AmdGpuInfo {
        &self.info
    }

    pub fn sample(&mut self) -> Result<GpuReading, String> {
        let services = self
            ._helper
            .system()
            .performance_monitoring_services()
            .map_err(|e| format!("获取 ADLX 性能服务失败：{e}"))?;
        let metrics = services
            .current_gpu_metrics(&self.gpu)
            .map_err(|e| format!("读取 AMD GPU 指标失败：{e}"))?;
        let reading = GpuReading {
            board_w: metrics.total_board_power().ok().filter(|v| *v > 0.),
            intake_c: metrics.intake_temperature().ok().filter(|v| *v > 0.),
            voltage_mv: metrics.voltage().ok().filter(|v| *v > 0).map(f64::from),
            temperature_c: metrics.temperature().ok().filter(|v| *v > 0.0),
            hotspot_c: metrics.hotspot_temperature().ok().filter(|v| *v > 0.0),
            usage_percent: metrics.usage().ok(),
            power_w: metrics.power().ok().filter(|v| *v > 0.0),
            used_vram_gb: metrics.vram().ok().filter(|v| *v >= 0).map(|v| v as f64 / 1024.0),
            fan_rpm: metrics.fan_speed().ok().filter(|v| *v >= 0).map(|v| v as f64),
            core_mhz: metrics.clock_speed().ok().filter(|v| *v > 0).map(|v| v as f64),
            memory_mhz: metrics
                .vram_clock_speed()
                .ok()
                .filter(|v| *v > 0)
                .map(|v| v as f64),
        };
        self.last_error = None;
        Ok(reading)
    }
}

#[derive(Debug, Clone, Default)]
pub struct GpuReading {
    pub board_w: Option<f64>,
    pub intake_c: Option<f64>,
    pub voltage_mv: Option<f64>,
    pub temperature_c: Option<f64>,
    pub hotspot_c: Option<f64>,
    pub usage_percent: Option<f64>,
    pub power_w: Option<f64>,
    pub used_vram_gb: Option<f64>,
    pub fan_rpm: Option<f64>,
    pub core_mhz: Option<f64>,
    pub memory_mhz: Option<f64>,
}

#[cfg(all(windows, feature = "hardware"))]
impl SensorSource for AmdGpuSource {
    fn id(&self) -> &'static str {
        "amd-gpu"
    }
    fn name(&self) -> &'static str {
        "AMD ADLX"
    }
    fn available(&self) -> bool {
        self.last_error.is_none()
    }
    fn unavailable_reason(&self) -> Option<String> {
        self.last_error.clone()
    }
    fn poll(&mut self, builder: &mut SensorSnapshotBuilder) {
        match self.sample() {
            Ok(value) => {
                let total = (self.info.total_vram_mb > 0).then_some(self.info.total_vram_mb as f64 / 1024.);
                builder.add_number("gpu.power.board", value.board_w, "W");
                builder.add_number("gpu.temp.intake", value.intake_c, "°C");
                builder.add_number("gpu.voltage.core", value.voltage_mv, "mV");
                builder.add_number("gpu.mem.total", total, "GB");
                let used_total = value.used_vram_gb.zip(total);
                builder.add_number("gpu.mem.free", used_total.map(|(v, t)| (t - v).max(0.)), "GB");
                builder.add_number("gpu.mem.load", used_total.map(|(v, t)| v / t * 100.), "%");
                builder.add_number("gpu.temp.core", value.temperature_c, "°C");
                builder.add_number("gpu.temp.hotspot", value.hotspot_c, "°C");
                builder.add_number("gpu.load.core", value.usage_percent, "%");
                builder.add_number("gpu.power.package", value.power_w, "W");
                builder.add_number("gpu.mem.used", value.used_vram_gb, "GB");
                builder.add_number("gpu.fan.rpm", value.fan_rpm, "RPM");
                builder.add_number("gpu.clock.core", value.core_mhz, "MHz");
                builder.add_number("gpu.clock.memory", value.memory_mhz, "MHz");
            }
            Err(error) => {
                self.last_error = Some(error);
                for id in [
                    "gpu.temp.core",
                    "gpu.temp.hotspot",
                    "gpu.load.core",
                    "gpu.power.package",
                    "gpu.mem.used",
                    "gpu.fan.rpm",
                    "gpu.clock.core",
                    "gpu.clock.memory",
                ] {
                    builder.mark_unavailable(id);
                }
            }
        }
    }
}

#[cfg(not(all(windows, feature = "hardware")))]
pub struct AmdGpuSource {
    info: AmdGpuInfo,
}
#[cfg(not(all(windows, feature = "hardware")))]
impl AmdGpuSource {
    pub fn open(_preferred_name: Option<&str>) -> Result<Self, String> {
        Err("未启用硬件传感器特性".into())
    }
}
#[cfg(not(all(windows, feature = "hardware")))]
impl SensorSource for AmdGpuSource {
    fn id(&self) -> &'static str {
        "amd-gpu"
    }
    fn name(&self) -> &'static str {
        "AMD ADLX"
    }
    fn available(&self) -> bool {
        false
    }
    fn unavailable_reason(&self) -> Option<String> {
        Some("未启用硬件传感器特性".into())
    }
    fn poll(&mut self, builder: &mut SensorSnapshotBuilder) {
        builder.mark_unavailable("gpu.temp.core");
        builder.mark_unavailable("gpu.load.core");
        let _ = &self.info;
    }
}
