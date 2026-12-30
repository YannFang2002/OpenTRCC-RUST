use std::path::Path;

use opentrcc_protocol::DeviceProfile;

pub fn load_device_profile(path: &Path) -> Option<DeviceProfile> {
    let source = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&source).ok()
}

pub fn save_device_profile(path: &Path, profile: &DeviceProfile) -> Result<(), String> {
    profile.validate()?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let temp = path.with_extension("json.tmp");
    let source = serde_json::to_string_pretty(profile).map_err(|e| e.to_string())?;
    std::fs::write(&temp, source).map_err(|e| e.to_string())?;
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{
            MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
        };
        let from: Vec<u16> = temp.as_os_str().encode_wide().chain([0]).collect();
        let to: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        if unsafe {
            MoveFileExW(
                from.as_ptr(),
                to.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        } == 0
        {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        std::fs::rename(&temp, path).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_store_round_trips() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("device-profile.json");
        let profile = DeviceProfile::default();
        save_device_profile(&path, &profile).unwrap();
        save_device_profile(&path, &profile).unwrap();
        assert_eq!(load_device_profile(&path).unwrap().product_id, 53);
    }
}
