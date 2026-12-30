use anyhow::{Context, Result, bail, ensure};
use opentrcc_core::{AppSettings, BackgroundKind, LayerKind, ThemeDocument};
use opentrcc_renderer::ThemeRenderer;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

const DEFAULTS: [&str; 4] = [
    include_str!("../../../themes/builtin/overview-320x240.json"),
    include_str!("../../../themes/builtin/game-320x240.json"),
    include_str!("../../../themes/builtin/horizon-320x240.json"),
    include_str!("../../../themes/builtin/aurora-320x240.json"),
];
const OLD_DEFAULTS: &str = include_str!("legacy-defaults.txt");

pub fn atomic_write(path: &Path, data: &[u8]) -> Result<()> {
    let parent = path.parent().context("没有父目录")?;
    fs::create_dir_all(parent)?;
    let mut temp = NamedTempFile::new_in(parent)?;
    temp.write_all(data)?;
    temp.as_file().sync_all()?;
    let temporary = temp.into_temp_path();
    replace_file(&temporary, path)?;
    temporary.keep().ok();
    Ok(())
}
fn replace_file(source: &Path, destination: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{
            MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
        };
        let from: Vec<u16> = source.as_os_str().encode_wide().chain([0]).collect();
        let to: Vec<u16> = destination.as_os_str().encode_wide().chain([0]).collect();
        if unsafe {
            MoveFileExW(
                from.as_ptr(),
                to.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        } == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        fs::rename(source, destination)?;
        Ok(())
    }
}
pub fn load_settings(data: &Path) -> Result<AppSettings> {
    match fs::read(data.join("settings.json")) {
        Ok(json) => Ok(serde_json::from_slice(&json).context("设置文件格式无效")?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(AppSettings::default()),
        Err(e) => Err(e.into()),
    }
}
pub fn save_settings(data: &Path, settings: &AppSettings) -> Result<()> {
    atomic_write(&data.join("settings.json"), &serde_json::to_vec_pretty(settings)?)
}

pub fn resource_root() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    let base = exe.parent().unwrap_or(Path::new("."));
    if !base.join("third_party").is_dir()
        && let Some(target) = base.parent().filter(|p| p.ends_with("target"))
        && let Some(root) = target.parent().filter(|p| p.join("themes").is_dir())
    {
        return root.into();
    }
    base.into()
}

#[derive(Debug, Clone)]
pub struct ThemeEntry {
    pub doc: ThemeDocument,
    pub base: PathBuf,
    pub file: Option<PathBuf>,
}

impl ThemeEntry {
    pub fn open(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path).with_context(|| path.display().to_string())?;
        let doc = decode(&text, path)?;
        Ok(Self {
            doc,
            base: path.parent().unwrap_or(Path::new(".")).into(),
            file: Some(path.into()),
        })
    }
    pub fn renderer(&self) -> Result<(ThemeRenderer, bool)> {
        let mut renderer = ThemeRenderer::new(&self.base);
        let bg = &self.doc.canvas.background;
        let mut animated = self.doc.animated();
        if bg.kind == BackgroundKind::Image
            && let Some(asset) = bg.asset.as_deref().filter(|v| !v.is_empty())
        {
            ensure!(self.base.join(asset).is_file(), "背景文件不存在 · {asset}");
            let frames = opentrcc_media::create_provider(Path::new(asset), &self.base)?;
            animated = frames.is_some();
            renderer.set_background_frames(frames);
        }
        Ok((renderer, animated))
    }
}
pub(crate) fn decode(text: &str, path: &Path) -> Result<ThemeDocument> {
    let json: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))?;
    ensure!(
        json.get("canvas").is_some() && json.get("layers").is_some(),
        "缺少画布或图层"
    );
    let missing = json
        .get("id")
        .and_then(|v| v.as_str())
        .is_none_or(|v| v.trim().is_empty());
    let mut doc: ThemeDocument = serde_json::from_value(json)?;
    if missing {
        doc.id = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
    doc.validate().map_err(anyhow::Error::msg)?;
    Ok(doc)
}
pub(crate) fn old_default(text: &str) -> bool {
    let normalized = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    if DEFAULTS
        .iter()
        .any(|d| d.replace("\r\n", "\n").trim() == normalized.trim())
    {
        return true;
    }
    let fingerprint = format!("{:X}", Sha256::digest(normalized.trim().as_bytes()));
    // Older distributions shipped additional presets (waves, pulse, etc.).
    // Skip a historical default only when a bundled replacement actually exists.
    OLD_DEFAULTS.lines().any(|s| s.trim() == fingerprint)
        && serde_json::from_str::<serde_json::Value>(&normalized).is_ok_and(|old| {
            DEFAULTS.iter().any(|doc| {
                serde_json::from_str::<serde_json::Value>(doc).is_ok_and(|new| new["id"] == old["id"])
            })
        })
}
pub(crate) fn json_files(root: &Path) -> Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for item in fs::read_dir(root).with_context(|| root.display().to_string())? {
        let path = item?.path();
        if path.is_file() && path.extension().is_some_and(|s| s.eq_ignore_ascii_case("json")) {
            paths.push(path)
        }
    }
    paths.sort();
    Ok(paths)
}
pub(crate) fn asset_refs(doc: &mut ThemeDocument) -> impl Iterator<Item = &mut String> {
    doc.canvas
        .background
        .asset
        .iter_mut()
        .chain(
            doc.layers
                .iter_mut()
                .filter(|l| l.kind == LayerKind::Image)
                .map(|l| &mut l.asset),
        )
        .filter(|v| !v.trim().is_empty())
}
pub struct ThemeLibrary {
    pub user: PathBuf,
    pub bundle: PathBuf,
    pub entries: Vec<ThemeEntry>,
    pub errors: Vec<String>,
}
impl ThemeLibrary {
    pub fn new(user: PathBuf, bundle: PathBuf) -> Self {
        let mut lib = Self {
            user,
            bundle,
            entries: vec![],
            errors: vec![],
        };
        lib.reload();
        lib
    }
    pub fn reload(&mut self) {
        self.errors.clear();
        self.entries = DEFAULTS
            .iter()
            .map(|text| ThemeEntry {
                doc: decode(text, Path::new("builtin")).expect("invalid bundled theme"),
                file: None,
                base: self.user.clone(),
            })
            .collect();
        for root in [&self.bundle, &self.user] {
            if !root.is_dir() {
                continue;
            }
            let files = match json_files(root) {
                Ok(files) => files,
                Err(e) => {
                    self.errors.push(format!("{e:#}"));
                    continue;
                }
            };
            for path in files {
                let load = || -> Result<Option<ThemeEntry>> {
                    let text = fs::read_to_string(&path)?;
                    if old_default(&text) {
                        return Ok(None);
                    }
                    let mut doc = decode(&text, &path)?;
                    if root != &self.user && self.user.join("removed").join(&doc.id).exists() {
                        return Ok(None);
                    }
                    let fallback = if root == &self.user {
                        &self.bundle
                    } else {
                        &self.user
                    };
                    for asset in asset_refs(&mut doc) {
                        if !root.join(&*asset).is_file() && fallback.join(&*asset).is_file() {
                            *asset = fallback.join(&*asset).to_string_lossy().into_owned()
                        }
                    }
                    Ok(Some(ThemeEntry {
                        doc,
                        base: root.clone(),
                        file: Some(path.clone()),
                    }))
                };
                match load() {
                    Ok(Some(entry)) => {
                        if let Some(index) = self
                            .entries
                            .iter()
                            .position(|e| e.doc.id.eq_ignore_ascii_case(&entry.doc.id))
                        {
                            self.entries[index] = entry
                        } else {
                            self.entries.push(entry)
                        }
                    }
                    Ok(None) => {}
                    Err(e) => self.errors.push(format!("{} · {e:#}", path.display())),
                }
            }
        }
    }
    pub fn find(&self, id: &str) -> Option<&ThemeEntry> {
        self.entries.iter().find(|e| e.doc.id.eq_ignore_ascii_case(id))
    }
    pub fn active(&self, settings: &AppSettings) -> &ThemeEntry {
        settings
            .theme_id
            .as_deref()
            .and_then(|id| self.find(id))
            .unwrap_or(&self.entries[0])
    }
    pub fn new_id(&self, name: &str) -> String {
        let slug = name
            .split(|c: char| !c.is_alphanumeric())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("-")
            .to_lowercase();
        let slug: String = slug.chars().take(70).collect();
        let base = format!("{}-320x240", if slug.is_empty() { "theme" } else { &slug });
        let mut id = base.clone();
        let mut i = 2;
        while self.find(&id).is_some() || self.user.join(format!("{id}.json")).exists() {
            id = format!("{base}-{i}");
            i += 1
        }
        id
    }
    pub fn save(&mut self, doc: &ThemeDocument) -> Result<()> {
        doc.validate().map_err(anyhow::Error::msg)?;
        let path = match self.find(&doc.id) {
            Some(e) if e.file.is_none() => bail!("内置主题请另存为副本"),
            Some(e) if e.base == self.user => e.file.clone().unwrap(),
            _ => self.user.join(format!("{}.json", doc.id)),
        };
        atomic_write(&path, &serde_json::to_vec_pretty(doc)?)?;
        self.reload();
        Ok(())
    }
    pub fn delete(&mut self, id: &str) -> Result<()> {
        let entry = self.find(id).context("没有找到主题")?;
        let file = entry.file.as_ref().context("内置主题无法删除")?;
        if entry.base == self.bundle || self.bundle.join(format!("{id}.json")).is_file() {
            atomic_write(&self.user.join("removed").join(&entry.doc.id), id.as_bytes())?;
        }
        if entry.base == self.user {
            atomic_write(
                &self.user.join("backups/deleted").join(format!(
                    "{}-{}.json",
                    entry.doc.id,
                    chrono::Local::now().timestamp_millis()
                )),
                &fs::read(file)?,
            )?;
            fs::remove_file(file)?;
        }
        self.reload();
        Ok(())
    }
}

#[cfg(test)]
mod atomic_tests {
    use super::*;
    #[test]
    fn packaged_defaults_remain_read_only() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let bundle = temp.path().join("bundle");
        fs::create_dir(&bundle)?;
        for (i, doc) in DEFAULTS.iter().enumerate() {
            fs::write(bundle.join(format!("{i}.json")), doc)?;
        }
        let lib = ThemeLibrary::new(temp.path().join("user"), bundle);
        assert_eq!(lib.entries.len(), 4);
        assert!(lib.entries.iter().all(|e| e.file.is_none()));
        Ok(())
    }
    #[test]
    fn settings_replace_existing_file() -> Result<()> {
        let dir = tempfile::tempdir()?;
        save_settings(dir.path(), &AppSettings::default())?;
        let next = AppSettings {
            language: "zh-TW".into(),
            ..Default::default()
        };
        save_settings(dir.path(), &next)?;
        assert_eq!(load_settings(dir.path())?.language, "zh-TW");
        Ok(())
    }
}
