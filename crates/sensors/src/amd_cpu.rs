use std::path::{Path, PathBuf};

use opentrcc_core::SensorSnapshotBuilder;

use crate::SensorSource;

#[cfg(all(windows, feature = "hardware"))]
pub struct AmdCpuSource {
    reader: pawnio::AmdSmnReader,
    cpu_name: String,
    last_error: Option<String>,
}

#[cfg(all(windows, feature = "hardware"))]
impl AmdCpuSource {
    pub fn open(cpu_name: &str, module_hint: Option<&Path>) -> Result<Self, String> {
        let path = find_module(module_hint).ok_or_else(|| {
            "找不到 AMDFamily17.bin（请检查 third_party/pawnio 或 PAWNIO_MODULE_PATH）".to_string()
        })?;
        let reader =
            pawnio::AmdSmnReader::open_path(&path).map_err(|e| format!("加载 PawnIO CPU 模块失败：{e}"))?;
        Ok(Self {
            reader,
            cpu_name: cpu_name.to_string(),
            last_error: None,
        })
    }

    pub fn read_once(&mut self) -> Result<pawnio::CpuTelemetry, String> {
        let result = self
            .reader
            .read(&self.cpu_name)
            .map_err(|e| format!("读取 CPU 遥测失败：{e}"));
        if let Err(error) = &result {
            self.last_error = Some(error.clone());
        }
        result
    }
}

#[cfg(all(windows, feature = "hardware"))]
impl SensorSource for AmdCpuSource {
    fn id(&self) -> &'static str {
        "amd-cpu"
    }
    fn name(&self) -> &'static str {
        "PawnIO / AMD SMN"
    }
    fn available(&self) -> bool {
        self.last_error.is_none()
    }
    fn unavailable_reason(&self) -> Option<String> {
        self.last_error.clone()
    }
    fn poll(&mut self, builder: &mut SensorSnapshotBuilder) {
        match self.read_once() {
            Ok(value) => {
                self.last_error = None;
                builder.add_number("cpu.voltage.core", value.core_voltage_v.filter(|v| *v > 0.), "V");
                builder.add_number("cpu.power.core", value.core_power_w.filter(|v| *v > 0.), "W");
                builder.add_number("cpu.temp.max", value.max_core_temp_c.filter(|v| *v > 0.), "°C");
                builder.add_number("cpu.temp.headroom", value.tjmax_distance_c, "°C");
                builder.add_number(
                    "cpu.temp.package",
                    value.package_temp_c.filter(|v| *v > 0.0),
                    "°C",
                );
                builder.add_number(
                    "cpu.power.package",
                    value.package_power_w.filter(|v| *v > 0.0),
                    "W",
                );
            }
            Err(_) => {
                builder.mark_unavailable("cpu.temp.package");
                builder.mark_unavailable("cpu.power.package");
            }
        }
    }
}

#[cfg(not(all(windows, feature = "hardware")))]
pub struct AmdCpuSource;
#[cfg(not(all(windows, feature = "hardware")))]
impl AmdCpuSource {
    pub fn open(_cpu_name: &str, _module_hint: Option<&Path>) -> Result<Self, String> {
        Err("未启用硬件传感器特性".into())
    }
}
#[cfg(not(all(windows, feature = "hardware")))]
impl SensorSource for AmdCpuSource {
    fn id(&self) -> &'static str {
        "amd-cpu"
    }
    fn name(&self) -> &'static str {
        "PawnIO / AMD SMN"
    }
    fn available(&self) -> bool {
        false
    }
    fn unavailable_reason(&self) -> Option<String> {
        Some("未启用硬件传感器特性".into())
    }
    fn poll(&mut self, builder: &mut SensorSnapshotBuilder) {
        builder.mark_unavailable("cpu.temp.package");
        builder.mark_unavailable("cpu.power.package");
    }
}

#[cfg(all(windows, feature = "hardware"))]
fn find_module(hint: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = hint.filter(|path| path.is_file()) {
        return Some(path.to_path_buf());
    }
    if let Some(value) = std::env::var_os("PAWNIO_MODULE_PATH") {
        let path = PathBuf::from(value);
        if path.is_file() {
            return Some(path);
        }
    }
    let mut candidates = Vec::new();
    if let Ok(executable) = std::env::current_exe()
        && let Some(directory) = executable.parent()
    {
        candidates.push(directory.join("third_party/pawnio/AMDFamily17.bin"));
        candidates.push(directory.join("AMDFamily17.bin"));
    }
    candidates.push(PathBuf::from("third_party/pawnio/AMDFamily17.bin"));
    if let Some(program_files) = std::env::var_os("ProgramFiles") {
        candidates.push(PathBuf::from(program_files).join("PawnIO/AMDFamily17.bin"));
    }
    candidates.into_iter().find(|path| path.is_file())
}
