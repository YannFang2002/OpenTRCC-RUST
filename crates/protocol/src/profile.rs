use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[derive(Default)]
pub enum FrameEncoding {
    #[default]
    Rgb565,
    Jpeg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[derive(Default)]
pub enum Rgb565ByteOrder {
    #[default]
    LittleEndian,
    BigEndian,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[derive(Default)]
pub enum FlipMode {
    #[default]
    None,
    H,
    V,
    Hv,
}
impl FlipMode {
    pub fn horizontal(self) -> bool {
        matches!(self, Self::H | Self::Hv)
    }
    pub fn vertical(self) -> bool {
        matches!(self, Self::V | Self::Hv)
    }
}

fn default_schema() -> u32 {
    1
}
fn default_canvas_width() -> i32 {
    320
}
fn default_canvas_height() -> i32 {
    240
}
fn default_line_width() -> i32 {
    240
}
fn default_line_height() -> i32 {
    320
}
fn default_rotation() -> i32 {
    90
}
fn default_chunk() -> i32 {
    512
}
fn default_fps() -> i32 {
    30
}
fn default_settle() -> i32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DeviceProfile {
    pub schema_version: u32,
    pub product_id: i32,
    pub sub_version: i32,
    pub serial_number: Option<String>,
    pub bcd_device: Option<String>,
    pub canvas_width: i32,
    pub canvas_height: i32,
    pub line_width: i32,
    pub line_height: i32,
    pub encoding: FrameEncoding,
    pub byte_order: Rgb565ByteOrder,
    pub line_rotation: i32,
    pub flip: FlipMode,
    pub chunk_size: i32,
    pub target_fps: i32,
    pub settle_ms: i32,
    pub confirmed_at: Option<String>,
    pub notes: Option<String>,
    #[serde(flatten)]
    pub extra: std::collections::BTreeMap<String, serde_json::Value>,
}
impl Default for DeviceProfile {
    fn default() -> Self {
        Self {
            schema_version: default_schema(),
            product_id: 53,
            sub_version: 0,
            serial_number: None,
            bcd_device: None,
            canvas_width: default_canvas_width(),
            canvas_height: default_canvas_height(),
            line_width: default_line_width(),
            line_height: default_line_height(),
            encoding: FrameEncoding::Rgb565,
            byte_order: Rgb565ByteOrder::LittleEndian,
            line_rotation: default_rotation(),
            flip: FlipMode::None,
            chunk_size: default_chunk(),
            target_fps: default_fps(),
            settle_ms: default_settle(),
            confirmed_at: None,
            notes: None,
            extra: Default::default(),
        }
    }
}
impl DeviceProfile {
    pub fn payload_length(&self) -> usize {
        self.line_width.max(0) as usize
            * self.line_height.max(0) as usize
            * if self.encoding == FrameEncoding::Rgb565 {
                2
            } else {
                0
            }
    }
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=1920).contains(&self.canvas_width) || !(1..=1920).contains(&self.canvas_height) {
            return Err("设备画布尺寸无效".into());
        }
        if ![0, 90, 180, 270].contains(&self.line_rotation) {
            return Err("设备旋转角度必须是 0、90、180 或 270".into());
        }
        let line = if matches!(self.line_rotation, 90 | 270) {
            (self.canvas_height, self.canvas_width)
        } else {
            (self.canvas_width, self.canvas_height)
        };
        if (self.line_width, self.line_height) != line {
            return Err("线序尺寸与旋转角度不匹配".into());
        }
        if !(1..=65536).contains(&self.chunk_size) {
            return Err("设备分块大小必须大于 0".into());
        }
        Ok(())
    }
}

pub struct DeviceCatalog;
impl DeviceCatalog {
    pub fn resolve(product_id: i32, sub_version: i32) -> Option<DeviceProfile> {
        let (width, height, encoding, order, rotation) = match product_id {
            49 => (320, 240, FrameEncoding::Rgb565, Rgb565ByteOrder::BigEndian, 90),
            50 | 51 | 52 | 53 | 58 => (320, 240, FrameEncoding::Rgb565, Rgb565ByteOrder::LittleEndian, 90),
            36 | 37 => (240, 240, FrameEncoding::Rgb565, Rgb565ByteOrder::LittleEndian, 0),
            54 => (360, 360, FrameEncoding::Jpeg, Rgb565ByteOrder::LittleEndian, 0),
            100..=102 => (320, 320, FrameEncoding::Rgb565, Rgb565ByteOrder::BigEndian, 0),
            114 => (1600, 720, FrameEncoding::Jpeg, Rgb565ByteOrder::LittleEndian, 90),
            128 => (1280, 480, FrameEncoding::Jpeg, Rgb565ByteOrder::LittleEndian, 90),
            192 => (1920, 462, FrameEncoding::Jpeg, Rgb565ByteOrder::LittleEndian, 90),
            224 => (854, 480, FrameEncoding::Jpeg, Rgb565ByteOrder::LittleEndian, 0),
            59 => (640, 172, FrameEncoding::Rgb565, Rgb565ByteOrder::LittleEndian, 0),
            _ => return None,
        };
        let rotated = matches!(rotation, 90 | 270);
        Some(DeviceProfile {
            product_id,
            sub_version,
            canvas_width: width,
            canvas_height: height,
            line_width: if rotated { height } else { width },
            line_height: if rotated { width } else { height },
            encoding,
            byte_order: order,
            line_rotation: rotation,
            ..DeviceProfile::default()
        })
    }
    pub fn resolve_or_default(product_id: i32, sub_version: i32) -> DeviceProfile {
        Self::resolve(product_id, sub_version).unwrap_or_else(|| DeviceProfile {
            product_id,
            sub_version,
            ..DeviceProfile::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pm53_is_target_profile() {
        let p = DeviceCatalog::resolve(53, 0).unwrap();
        assert_eq!((p.canvas_width, p.canvas_height), (320, 240));
        assert_eq!((p.line_width, p.line_height), (240, 320));
        assert_eq!(p.line_rotation, 90);
        assert_eq!(p.payload_length(), 153_600);
    }

    #[test]
    fn profile_json_roundtrip_uses_camel_case() {
        let p = DeviceCatalog::resolve(53, 0).unwrap();
        let json = serde_json::to_string(&p).unwrap();
        assert!(json.contains("\"lineRotation\":90"));
        let parsed: DeviceProfile = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.product_id, 53);
    }
}
