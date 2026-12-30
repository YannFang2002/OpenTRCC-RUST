use std::collections::BTreeMap;

use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SensorDescriptor {
    pub id: String,
    pub name: String,
    pub unit: String,
    pub source: String,
    pub category: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SensorValue {
    pub number: Option<f64>,
    pub text: Option<String>,
    pub unit: String,
}
impl SensorValue {
    pub fn number(value: f64, unit: impl Into<String>) -> Option<Self> {
        value.is_finite().then(|| Self {
            number: Some(value),
            text: None,
            unit: unit.into(),
        })
    }
    pub fn text(value: impl Into<String>, unit: impl Into<String>) -> Self {
        Self {
            number: None,
            text: Some(value.into()),
            unit: unit.into(),
        }
    }
    pub fn is_missing(&self) -> bool {
        self.number.is_none() && self.text.is_none()
    }
    pub fn display(&self, format: &str) -> String {
        if let Some(number) = self.number {
            return crate::binding::format_number(number, format, &self.unit);
        }
        self.text.clone().unwrap_or_else(|| "—".into())
    }
}

#[derive(Debug, Clone)]
pub struct SensorSnapshot {
    pub timestamp: DateTime<Local>,
    pub values: BTreeMap<String, SensorValue>,
    pub unavailable: Vec<String>,
}
impl Default for SensorSnapshot {
    fn default() -> Self {
        Self {
            timestamp: Local::now(),
            values: BTreeMap::new(),
            unavailable: Vec::new(),
        }
    }
}
impl SensorSnapshot {
    pub fn find(&self, id: &str) -> Option<&SensorValue> {
        self.values
            .get(id)
            .or_else(|| self.values.get(&id.to_ascii_lowercase()))
    }
    pub fn sample(time: DateTime<Local>) -> Self {
        let mut values = BTreeMap::new();
        for (id, value, unit) in [
            ("cpu.temp.package", 62.0, "°C"),
            ("cpu.load.total", 37.0, "%"),
            ("cpu.power.package", 88.4, "W"),
            ("gpu.temp.core", 58.0, "°C"),
            ("gpu.load.core", 74.0, "%"),
            ("gpu.mem.used", 6.8, "GB"),
            ("mem.load", 41.0, "%"),
            ("fps.current", 144.0, "FPS"),
            ("fps.low1", 118.0, "FPS"),
            ("net.down", 12.4, "MB/s"),
        ] {
            values.insert(id.into(), SensorValue::number(value, unit).unwrap());
        }
        Self {
            timestamp: time,
            values,
            unavailable: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SensorSourceStatus {
    pub id: String,
    pub name: String,
    pub reason: Option<String>,
}

#[derive(Debug, Default)]
pub struct SensorSnapshotBuilder {
    values: BTreeMap<String, SensorValue>,
    unavailable: Vec<String>,
}
impl SensorSnapshotBuilder {
    pub fn add(&mut self, id: &str, value: SensorValue) {
        self.values.insert(id.to_ascii_lowercase(), value);
    }
    pub fn add_number(&mut self, id: &str, value: Option<f64>, unit: &str) {
        match value.and_then(|n| SensorValue::number(n, unit)) {
            Some(v) => self.add(id, v),
            None => self.mark_unavailable(id),
        }
    }
    pub fn mark_unavailable(&mut self, id: &str) {
        self.values.remove(id);
        if !self.unavailable.iter().any(|v| v.eq_ignore_ascii_case(id)) {
            self.unavailable.push(id.into());
        }
    }
    pub fn value(&self, id: &str) -> Option<&SensorValue> {
        self.values
            .get(id)
            .or_else(|| self.values.get(&id.to_ascii_lowercase()))
    }
    pub fn number(&self, id: &str) -> Option<f64> {
        self.value(id).and_then(|value| value.number)
    }
    pub fn build(self) -> SensorSnapshot {
        SensorSnapshot {
            timestamp: Local::now(),
            values: self.values,
            unavailable: self.unavailable,
        }
    }
}
