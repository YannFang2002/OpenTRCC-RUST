use crate::library::{asset_refs, atomic_write, decode, json_files, old_default};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

#[derive(Default, Debug, Serialize)]
pub struct MigrationReport {
    pub dry_run: bool,
    pub themes: Vec<String>,
    pub skipped: Vec<String>,
    pub errors: Vec<String>,
    pub files: usize,
    pub bytes: u64,
}

/// Publish the asset directory before its JSON. Readers never see half a clip.
fn import_one(path: &Path, user: &Path, dry: bool) -> Result<Option<(String, usize, u64)>> {
    let source = fs::read_to_string(path)?;
    if old_default(&source) {
        return Ok(None);
    }
    let mut doc = decode(&source, path)?;
    let output = user.join(format!("{}.json", doc.id));
    if output.exists() {
        return Ok(None);
    }
    let base = path.parent().context("缺少源目录")?;
    let assets = user.join("assets");
    let mut prefix = doc.id.clone();
    let mut i = 1;
    while assets.join(&prefix).exists() {
        i += 1;
        prefix = format!("{}-{i}", doc.id)
    }
    let mut copies = vec![];
    for (n, asset) in asset_refs(&mut doc).enumerate() {
        let mut src = base.join(&*asset);
        if !src.is_file()
            && let Some(tail) = asset
                .replace('\\', "/")
                .rsplit_once("assets/")
                .map(|(_, v)| v.to_string())
        {
            src = base.join("assets").join(tail)
        }
        ensure!(src.is_file(), "缺少媒体文件 · {}", src.display());
        let rel = if src
            .file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case("meta.json"))
        {
            let seq = opentrcc_media::JpegSequenceProvider::open(&src)?;
            let dir = PathBuf::from(format!("{n}.frames"));
            ensure!(seq.meta().count <= 100_000, "视频帧数过大");
            for idx in 0..seq.meta().count {
                let filename = format!("frame-{idx:05}.jpg");
                copies.push((src.with_file_name(&filename), dir.join(filename)));
            }
            dir.join("meta.json")
        } else {
            let ext = src
                .extension()
                .and_then(|e| e.to_str())
                .context("缺少图片扩展名")?
                .to_ascii_lowercase();
            ensure!(
                matches!(
                    ext.as_str(),
                    "jpeg" | "jpg" | "png" | "gif" | "webp" | "ico" | "bmp"
                ),
                "不支持的图片格式 · {ext}"
            );
            PathBuf::from(format!("{n}.{ext}"))
        };
        *asset = format!("assets/{prefix}/{}", rel.to_string_lossy().replace('\\', "/"));
        copies.push((src, rel));
    }
    let mut total = 0;
    for (src, _) in &copies {
        total += src.metadata().with_context(|| src.display().to_string())?.len()
    }
    if !dry {
        fs::create_dir_all(user)?;
        if !copies.is_empty() {
            fs::create_dir_all(&assets)?;
            let temp = tempfile::tempdir_in(&assets)?;
            for (src, rel) in &copies {
                let to = temp.path().join(rel);
                fs::create_dir_all(to.parent().unwrap())?;
                fs::copy(src, &to).with_context(|| src.display().to_string())?;
            }
            // On Windows an indexer can briefly retain handles to a just-written sequence.
            let dest = assets.join(&prefix);
            for attempt in 0..=5 {
                match fs::rename(temp.path(), &dest) {
                    Ok(()) => break,
                    Err(e)
                        if cfg!(windows)
                            && matches!(e.raw_os_error(), Some(5 | 32 | 33))
                            && attempt < 5
                            && !dest.exists() =>
                    {
                        std::thread::sleep(std::time::Duration::from_millis(20 << attempt));
                    }
                    Err(e) => return Err(e).with_context(|| format!("发布素材目录 {}", dest.display())),
                }
            }
        }
        let backup = user.join("backups/migration").join(format!("{}.json", doc.id));
        if !backup.exists() {
            atomic_write(&backup, source.as_bytes())?;
        }
        let mut tmp = NamedTempFile::new_in(user)?;
        serde_json::to_writer_pretty(&mut tmp, &doc)?;
        tmp.as_file().sync_all()?;
        tmp.persist_noclobber(output)?;
    }
    Ok(Some((doc.id, copies.len(), total)))
}

pub fn migrate(source: &Path, user: &Path, dry: bool) -> Result<MigrationReport> {
    migrate_with_removed(source, user, dry, None)
}
pub fn migrate_with_removed(
    source: &Path,
    user: &Path,
    dry: bool,
    removed: Option<&Path>,
) -> Result<MigrationReport> {
    let source = source.canonicalize()?;
    let user = std::path::absolute(user)?;
    ensure!(source.is_dir(), "源不是目录");
    let ancestor = user.ancestors().find(|p| p.exists()).context("目标目录无效")?;
    ensure!(
        !ancestor.canonicalize()?.starts_with(&source),
        "目标目录不能位于旧主题目录内"
    );
    let mut report = MigrationReport {
        dry_run: dry,
        ..Default::default()
    };
    for file in json_files(&source)? {
        if let Some(stem) = file.file_stem()
            && removed.is_some_and(|r| r.join(stem).is_file())
        {
            report.skipped.push(stem.to_string_lossy().into_owned());
            continue;
        }
        match import_one(&file, &user, dry) {
            Ok(Some((id, files, bytes))) => {
                report.themes.push(id);
                report.files += files;
                report.bytes += bytes;
            }
            Ok(None) => report
                .skipped
                .push(file.file_name().unwrap().to_string_lossy().into_owned()),
            Err(e) => report.errors.push(format!("{} · {e:#}", file.display())),
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dry_run_and_non_destructive_copy() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let from = tmp.path().join("old");
        let to = tmp.path().join("new");
        fs::create_dir(&from)?;
        let image = from.join("图.png");
        fs::write(&image, b"abc")?;
        let original=serde_json::json!({"id":"测试","canvas":{"background":{"kind":2,"asset":image}},"layers":[],"unknown":7}).to_string();
        fs::write(from.join("old.json"), &original)?;
        assert_eq!(migrate(&from, &to, true)?.bytes, 3);
        assert!(!to.exists());
        assert_eq!(migrate(&from, &to, false)?.files, 1);
        assert_eq!(fs::read_to_string(from.join("old.json"))?, original);
        assert_eq!(
            fs::read_to_string(to.join("backups/migration/测试.json"))?,
            original
        );
        let doc = crate::ThemeEntry::open(&to.join("测试.json"))?.doc;
        assert_eq!(doc.extra["unknown"], 7);
        assert_eq!(fs::read(to.join(doc.canvas.background.asset.unwrap()))?, b"abc");
        assert_eq!(migrate(&from, &to, false)?.skipped.len(), 1);
        assert!(migrate(&from, &from.join("new"), false).is_err());
        Ok(())
    }
}
