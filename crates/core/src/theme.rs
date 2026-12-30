use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FontSpec {
    pub family: String,
    pub size: f64,
    pub weight: u32,
    #[serde(rename = "letterSpacing")]
    pub letter_spacing: f64,
}

impl Default for FontSpec {
    fn default() -> Self {
        Self {
            family: "Segoe UI".into(),
            size: 24.0,
            weight: 400,
            letter_spacing: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackgroundKind {
    #[default]
    Solid,
    Gradient,
    Image,
    Procedural,
}
impl BackgroundKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Solid => "solid",
            Self::Gradient => "gradient",
            Self::Image => "image",
            Self::Procedural => "procedural",
        }
    }
}
impl Serialize for BackgroundKind {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}
impl<'de> Deserialize<'de> for BackgroundKind {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let key = match value {
            Value::String(s) => s.to_ascii_lowercase(),
            Value::Number(n) => match n.as_u64() {
                Some(0) => "solid".into(),
                Some(1) => "gradient".into(),
                Some(2) => "image".into(),
                Some(3) => "procedural".into(),
                _ => return Err(serde::de::Error::custom("unknown background kind")),
            },
            _ => {
                return Err(serde::de::Error::custom(
                    "background kind must be a string or integer",
                ));
            }
        };
        match key.as_str() {
            "solid" => Ok(Self::Solid),
            "gradient" => Ok(Self::Gradient),
            "image" => Ok(Self::Image),
            "procedural" => Ok(Self::Procedural),
            _ => Err(serde::de::Error::custom(format!(
                "unknown background kind: {key}"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Background {
    pub kind: BackgroundKind,
    pub colors: Vec<String>,
    pub angle: f64,
    pub asset: Option<String>,
    pub fit: String,
    pub dim: f64,
    pub blur: f64,
    pub preset: String,
    pub speed: f64,
    pub zoom: f64,
    #[serde(rename = "offsetX")]
    pub offset_x: f64,
    #[serde(rename = "offsetY")]
    pub offset_y: f64,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}
impl Default for Background {
    fn default() -> Self {
        Self {
            kind: BackgroundKind::Solid,
            colors: vec!["#0B1020".into()],
            angle: 135.0,
            asset: None,
            fit: "cover".into(),
            dim: 0.0,
            blur: 0.0,
            preset: "aurora".into(),
            speed: 1.0,
            zoom: 1.0,
            offset_x: 0.0,
            offset_y: 0.0,
            extra: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Canvas {
    pub width: i32,
    pub height: i32,
    pub background: Background,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}
impl Default for Canvas {
    fn default() -> Self {
        Self {
            width: 320,
            height: 240,
            background: Background::default(),
            extra: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerKind {
    Text,
    Bar,
    Ring,
    Sparkline,
    Image,
    Rect,
}
impl LayerKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Bar => "bar",
            Self::Ring => "ring",
            Self::Sparkline => "sparkline",
            Self::Image => "image",
            Self::Rect => "rect",
        }
    }
}
impl Serialize for LayerKind {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}
impl<'de> Deserialize<'de> for LayerKind {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let key = String::deserialize(deserializer)?.to_ascii_lowercase();
        match key.as_str() {
            "text" => Ok(Self::Text),
            "bar" => Ok(Self::Bar),
            "ring" => Ok(Self::Ring),
            "sparkline" => Ok(Self::Sparkline),
            "image" => Ok(Self::Image),
            "rect" => Ok(Self::Rect),
            _ => Err(serde::de::Error::custom(format!("unknown layer type: {key}"))),
        }
    }
}

fn default_true() -> bool {
    true
}
fn default_opacity() -> f64 {
    1.0
}
fn default_radius() -> f64 {
    4.0
}
fn default_max() -> f64 {
    100.0
}
fn default_samples() -> u32 {
    60
}
fn default_line_width() -> f64 {
    1.5
}
fn default_fill() -> String {
    "#5EEAD4".into()
}
fn default_track() -> String {
    "#1F2937".into()
}
fn default_fill_list() -> Vec<String> {
    vec![default_fill()]
}
fn default_start_angle() -> f64 {
    135.0
}
fn default_sweep_angle() -> f64 {
    270.0
}
fn default_cap() -> String {
    "round".into()
}
fn default_orientation() -> String {
    "horizontal".into()
}
fn default_align() -> String {
    "left".into()
}
fn default_vertical_align() -> String {
    "top".into()
}
fn default_color() -> String {
    "#FFFFFF".into()
}
fn default_text() -> String {
    String::new()
}
fn default_fit() -> String {
    "contain".into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layer {
    #[serde(rename = "type")]
    pub kind: LayerKind,
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub visible: bool,
    pub opacity: f64,

    pub text: String,
    pub font: FontSpec,
    pub color: String,
    pub align: String,
    #[serde(rename = "verticalAlign")]
    pub vertical_align: String,
    pub shadow: bool,
    #[serde(rename = "hideWhenMissing")]
    pub hide_when_missing: bool,

    pub value: String,
    pub min: f64,
    pub max: f64,
    pub track: String,
    pub fill: String,
    pub radius: f64,
    pub orientation: String,
    pub thickness: f64,
    pub fills: Vec<String>,
    #[serde(rename = "startAngle")]
    pub start_angle: f64,
    #[serde(rename = "sweepAngle")]
    pub sweep_angle: f64,
    pub cap: String,

    pub source: String,
    pub samples: u32,
    pub stroke: String,
    #[serde(rename = "lineWidth")]
    pub line_width: f64,
    pub smooth: bool,

    pub asset: String,
    pub fit: String,
    pub tint: Option<String>,

    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}
impl Default for Layer {
    fn default() -> Self {
        Self {
            kind: LayerKind::Text,
            id: String::new(),
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 32.0,
            visible: default_true(),
            opacity: default_opacity(),
            text: default_text(),
            font: FontSpec {
                family: "Segoe UI".into(),
                size: 24.0,
                weight: 400,
                letter_spacing: 0.0,
            },
            color: default_color(),
            align: default_align(),
            vertical_align: default_vertical_align(),
            shadow: false,
            hide_when_missing: false,
            value: String::new(),
            min: 0.0,
            max: default_max(),
            track: default_track(),
            fill: default_fill(),
            radius: default_radius(),
            orientation: default_orientation(),
            thickness: 10.0,
            fills: default_fill_list(),
            start_angle: default_start_angle(),
            sweep_angle: default_sweep_angle(),
            cap: default_cap(),
            source: String::new(),
            samples: default_samples(),
            stroke: default_fill(),
            line_width: default_line_width(),
            smooth: true,
            asset: String::new(),
            fit: default_fit(),
            tint: None,
            extra: BTreeMap::new(),
        }
    }
}

impl Layer {
    pub fn text(id: impl Into<String>, x: f64, y: f64, w: f64, h: f64, text: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            kind: LayerKind::Text,
            x,
            y,
            w,
            h,
            text: text.into(),
            ..Self::default()
        }
    }
    pub fn new(kind: LayerKind) -> Self {
        let id = match kind {
            LayerKind::Text => "text",
            LayerKind::Bar => "bar",
            LayerKind::Ring => "ring",
            LayerKind::Sparkline => "sparkline",
            LayerKind::Image => "image",
            LayerKind::Rect => "rect",
        };
        Self {
            kind,
            id: format!("{id}-1"),
            ..Self::default()
        }
    }
    pub fn references_sensor(&self) -> Vec<String> {
        let template = match self.kind {
            LayerKind::Text => &self.text,
            LayerKind::Bar | LayerKind::Ring => &self.value,
            LayerKind::Sparkline if !self.source.is_empty() => &self.source,
            _ => return Vec::new(),
        };
        tokens(template)
            .into_iter()
            .map(|t| t.split(':').next().unwrap_or("").trim().to_ascii_lowercase())
            .filter(|id| !id.is_empty() && id != "time" && id != "date")
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeDocument {
    #[serde(rename = "schemaVersion")]
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub canvas: Canvas,
    #[serde(with = "wire_layers")]
    pub layers: Vec<Layer>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}
impl Default for ThemeDocument {
    fn default() -> Self {
        Self {
            schema_version: 1,
            id: "untitled".into(),
            name: "Untitled".into(),
            canvas: Canvas::default(),
            layers: Vec::new(),
            extra: BTreeMap::new(),
        }
    }
}
impl ThemeDocument {
    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("主题 ID 不能为空".into());
        }
        let base = self.id.split('.').next().unwrap_or_default().to_ascii_uppercase();
        if self.id.ends_with(['.', ' '])
            || self
                .id
                .chars()
                .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
            || matches!(base.as_str(), "NUL" | "CON" | "AUX" | "PRN")
            || (base.starts_with("COM") || base.starts_with("LPT"))
                && base.len() == 4
                && base.as_bytes()[3].is_ascii_digit()
        {
            return Err("主题 ID 不能作为文件名使用".into());
        }
        if !(1..=1920).contains(&self.canvas.width) || !(1..=1920).contains(&self.canvas.height) {
            return Err("主题画布尺寸须在 1–1920 像素内".into());
        }
        for layer in &self.layers {
            if layer.id.trim().is_empty() {
                return Err("图层 ID 不能为空".into());
            }
            if !layer.x.is_finite() || !layer.y.is_finite() || !layer.w.is_finite() || !layer.h.is_finite() {
                return Err(format!("图层 {} 的坐标或尺寸无效", layer.id));
            }
        }
        Ok(())
    }
    pub fn sensor_ids(&self) -> Vec<String> {
        let mut ids: Vec<_> = self
            .layers
            .iter()
            .filter(|l| l.visible)
            .flat_map(Layer::references_sensor)
            .collect();
        ids.sort();
        ids.dedup();
        ids
    }
    pub fn animated(&self) -> bool {
        self.canvas.background.kind == BackgroundKind::Procedural
    }
}

use crate::binding::tokens;

// Legacy JSON calls both the ring's color stops and a bar's solid paint "fill".
mod wire_layers {
    use super::*;
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Layer>, D::Error> {
        let raw = Vec::<Value>::deserialize(deserializer)?;
        raw.into_iter()
            .map(|mut value| {
                let kind = value["type"].as_str().unwrap_or_default().to_ascii_lowercase();
                if kind == "ring" {
                    let fill = value["fill"].take();
                    if fill.is_array() {
                        value["fills"] = fill;
                    } else if fill.is_string() && value["fills"].is_null() {
                        value["fills"] = Value::Array(vec![fill]);
                    }
                    value.as_object_mut().unwrap().remove("fill");
                } else if kind == "sparkline" && value["fill"].is_null() {
                    value["fill"] = Value::String(String::new());
                } else if kind == "rect" {
                    if value["fill"].is_null() {
                        value["fill"] = Value::String("#B3000000".into())
                    }
                    if value["radius"].is_null() {
                        value["radius"] = 8.into()
                    }
                }
                serde_json::from_value(value).map_err(serde::de::Error::custom)
            })
            .collect()
    }
    pub fn serialize<S: Serializer>(layers: &[Layer], serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeSeq;
        let mut list = serializer.serialize_seq(Some(layers.len()))?;
        for layer in layers {
            let mut obj = serde_json::to_value(layer).map_err(serde::ser::Error::custom)?;
            let colors = obj.as_object_mut().unwrap().remove("fills");
            if layer.kind == LayerKind::Ring {
                obj["fill"] = colors.unwrap_or_default();
            }
            if layer.kind == LayerKind::Sparkline && layer.fill.is_empty() {
                obj["fill"] = Value::Null;
            }
            list.serialize_element(&obj)?;
        }
        list.end()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArgbColor {
    pub a: u8,
    pub r: u8,
    pub g: u8,
    pub b: u8,
}
impl ArgbColor {
    pub const WHITE: Self = Self {
        a: 255,
        r: 255,
        g: 255,
        b: 255,
    };
    pub fn parse(text: Option<&str>, fallback: Self) -> Self {
        let Some(value) = text.map(str::trim).filter(|s| !s.is_empty()) else {
            return fallback;
        };
        match value.to_ascii_lowercase().as_str() {
            "transparent" => {
                return Self {
                    a: 0,
                    r: 0,
                    g: 0,
                    b: 0,
                };
            }
            "black" => {
                return Self {
                    a: 255,
                    r: 0,
                    g: 0,
                    b: 0,
                };
            }
            "white" => return Self::WHITE,
            "red" => {
                return Self {
                    a: 255,
                    r: 255,
                    g: 0,
                    b: 0,
                };
            }
            "green" => {
                return Self {
                    a: 255,
                    r: 0,
                    g: 200,
                    b: 0,
                };
            }
            "blue" => {
                return Self {
                    a: 255,
                    r: 0,
                    g: 0,
                    b: 255,
                };
            }
            "gray" | "grey" => {
                return Self {
                    a: 255,
                    r: 128,
                    g: 128,
                    b: 128,
                };
            }
            _ => {}
        }
        let Some(hex) = value.strip_prefix('#') else {
            return fallback;
        };
        if !hex.is_ascii() {
            return fallback;
        }
        let parse = |s: &str| u8::from_str_radix(s, 16).ok();
        match hex.len() {
            3 => {
                let Some(r) = parse(&hex[0..1]) else {
                    return fallback;
                };
                let Some(g) = parse(&hex[1..2]) else {
                    return fallback;
                };
                let Some(b) = parse(&hex[2..3]) else {
                    return fallback;
                };
                Self {
                    a: 255,
                    r: r * 17,
                    g: g * 17,
                    b: b * 17,
                }
            }
            6 | 8 => {
                let has_alpha = hex.len() == 8;
                let Some(r) = parse(&hex[if has_alpha { 2 } else { 0 }..if has_alpha { 4 } else { 2 }])
                else {
                    return fallback;
                };
                let Some(g) = parse(&hex[if has_alpha { 4 } else { 2 }..if has_alpha { 6 } else { 4 }])
                else {
                    return fallback;
                };
                let Some(b) = parse(&hex[if has_alpha { 6 } else { 4 }..]) else {
                    return fallback;
                };
                Self {
                    a: if has_alpha {
                        parse(&hex[0..2]).unwrap_or(255)
                    } else {
                        255
                    },
                    r,
                    g,
                    b,
                }
            }
            _ => fallback,
        }
    }
    pub fn to_css(self) -> String {
        if self.a == 255 {
            format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
        } else {
            format!("#{:02X}{:02X}{:02X}{:02X}", self.a, self.r, self.g, self.b)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_roundtrip_preserves_common_fields() {
        let theme = ThemeDocument::default();
        let json = serde_json::to_string(&theme).unwrap();
        let parsed: ThemeDocument = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.id, "untitled");
        assert_eq!(parsed.canvas.width, 320);
    }

    #[test]
    fn numeric_background_kind_is_accepted() {
        let bg: Background = serde_json::from_str(r#"{"kind":2,"asset":"a.png"}"#).unwrap();
        assert_eq!(bg.kind, BackgroundKind::Image);
    }

    #[test]
    fn legacy_ring_and_nullable_sparkline_roundtrip() {
        let doc:ThemeDocument=serde_json::from_str(r##"{"layers":[{"type":"ring","id":"r","fill":["#fff","#000"]},{"type":"sparkline","id":"s","fill":null}]}"##).unwrap();
        let json = serde_json::to_value(doc).unwrap();
        assert_eq!(json["layers"][0]["fill"][1], "#000");
        assert!(json["layers"][1]["fill"].is_null());
    }

    #[test]
    fn colors_follow_csharp_argb_order() {
        let c = ArgbColor::parse(Some("#B3000000"), ArgbColor::WHITE);
        assert_eq!((c.a, c.r, c.g, c.b), (0xB3, 0, 0, 0));
    }
}
