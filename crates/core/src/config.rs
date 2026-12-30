use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub fn data_directory() -> PathBuf {
    if let Ok(path) = std::env::var("OPENTRCC_DATA_DIRECTORY")
        && !path.trim().is_empty()
    {
        return PathBuf::from(path);
    }
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("OpenTRCC-Rust")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppSettings {
    pub theme_id: Option<String>,
    pub auto_start: bool,
    pub start_streaming_on_launch: bool,
    pub start_in_tray: bool,
    pub show_fps: bool,
    pub pinned_process: Option<String>,
    pub gpu_name: Option<String>,
    pub language: String,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}
impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme_id: None,
            auto_start: false,
            start_streaming_on_launch: false,
            start_in_tray: false,
            show_fps: false,
            pinned_process: None,
            gpu_name: None,
            language: "zh-CN".into(),
            extra: BTreeMap::new(),
        }
    }
}
