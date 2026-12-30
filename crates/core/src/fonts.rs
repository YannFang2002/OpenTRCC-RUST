//! Fixed set of Windows fonts shared by the editor, display and UI. Memory is
//! file-backed and faulted in by glyph, with no heap copy of the TTC files.
use memmap2::Mmap;
use std::{
    fs::{File, OpenOptions},
    path::PathBuf,
    sync::OnceLock,
};

struct Face {
    data: Mmap,
    _file: File,
}

fn map(name: &str) -> Option<Face> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1 | 4); // FILE_SHARE_READ | FILE_SHARE_DELETE, no concurrent writers
    }
    let directory = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into()));
    let file = options.open(directory.join("Fonts").join(name)).ok()?;
    // SAFETY: only allowlisted system fonts on Windows. The open handle denies writes
    // throughout the mapping's lifetime, including when the path gets replaced.
    let data = unsafe { Mmap::map(&file) }.ok()?;
    Some(Face { data, _file: file })
}

pub fn system_face(name: &str) -> Option<&'static [u8]> {
    const FILES: &[&str] = &[
        "msyh.ttc",
        "msyhbd.ttc",
        "simhei.ttf",
        "simsun.ttc",
        "msjh.ttc",
        "segoeui.ttf",
        "segoeuib.ttf",
        "seguisb.ttf",
        "seguisym.ttf",
        "consola.ttf",
        "consolab.ttf",
        "arial.ttf",
        "arialbd.ttf",
        "bahnschrift.ttf",
    ];
    static FACES: [OnceLock<Option<Face>>; FILES.len()] = [const { OnceLock::new() }; FILES.len()];
    if !cfg!(windows) {
        return None;
    }
    let index = FILES.iter().position(|file| file.eq_ignore_ascii_case(name))?;
    FACES[index]
        .get_or_init(|| map(FILES[index]))
        .as_ref()
        .map(|face| &face.data[..])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_mapped_fonts_are_shared() {
        assert!(system_face("../msyh.ttc").is_none());
        if let Some(first) = system_face("segoeui.ttf") {
            assert!(std::ptr::eq(first, system_face("SEGOEUI.TTF").unwrap()));
        }
    }
}
