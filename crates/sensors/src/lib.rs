pub mod amd_cpu;
pub mod amd_gpu;
mod disk;
pub mod manager;
pub mod system;

pub use amd_cpu::AmdCpuSource;
pub use amd_gpu::{AmdGpuInfo, AmdGpuSource};
pub use manager::{Demand, SensorManager};

use opentrcc_core::SensorSnapshotBuilder;

pub trait SensorSource {
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn available(&self) -> bool;
    fn unavailable_reason(&self) -> Option<String>;
    fn poll(&mut self, builder: &mut SensorSnapshotBuilder);
}

pub fn cpu_usage_percent(idle_delta: u64, kernel_delta: u64, user_delta: u64) -> f64 {
    let total = kernel_delta.saturating_add(user_delta);
    if total == 0 {
        return 0.0;
    }
    let busy = total.saturating_sub(idle_delta);
    (busy as f64 / total as f64 * 100.0).clamp(0.0, 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_usage_matches_system_times_definition() {
        assert!((cpu_usage_percent(75, 100, 25) - 40.0).abs() < 1e-6);
        assert_eq!(cpu_usage_percent(0, 0, 0), 0.0);
    }
}
