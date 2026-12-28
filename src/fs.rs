use crate::i18n as msg;
use anyhow::{bail, ensure, Context, Result};
use chrono::{DateTime, Local};
use objc2_foundation::{NSFileManager, NSString, NSURL};
use std::{
    ffi::CString,
    os::unix::ffi::OsStrExt,
    path::{Component, Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: i64,
    pub is_link: bool,
}

impl Entry {
    pub fn folder(name: String) -> Self {
        Self { name, is_dir: true, is_link: false, size: 0, modified: 0 }
    }

    pub fn date(&self) -> String {
        if self.modified == 0 {
            return "—".into();
        }
        DateTime::from_timestamp(self.modified, 0)
            .map(|dt| dt.with_timezone(&Local).format("%d/%m/%y  %H:%M").to_string())
            .unwrap_or_else(|| "—".into())
    }

    pub fn size_text(&self) -> String {
        if self.is_dir { "—".into() } else { size_text(self.size) }
    }

    pub fn time(&self) -> SystemTime {
        UNIX_EPOCH + std::time::Duration::from_secs(self.modified.max(0) as u64)
    }
}

pub fn size_text(bytes: u64) -> String {
    humansize::format_size(bytes, humansize::DECIMAL)
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

pub fn text(path: &Path) -> Result<&str> {
    path.to_str().context(msg::invalid_utf8())
}

pub fn name(path: &Path) -> Result<&str> {
    let name = path.file_name().and_then(|s| s.to_str()).context(msg::invalid_name())?;
    validate_component(name)?;
    Ok(name)
}

// An existing filename can be all whitespace or exceed 255 UTF-8 bytes on APFS.
// Keep such entries visible even though Android may reject a new name like this.
pub fn validate_component(name: &str) -> Result<()> {
    ensure!(!name.is_empty() && name != "." && name != "..", msg::name_required());
    ensure!(!name.contains(['/', '\0']), msg::invalid_characters());
    Ok(())
}

pub fn validate_name(name: &str) -> Result<()> {
    validate_component(name)?;
    ensure!(!name.trim().is_empty(), msg::name_required());
    ensure!(name.len() <= 255, msg::name_too_long());
    Ok(())
}

/// Path checks are also applied to values restored from preferences and Finder.
pub fn within(root: &Path, path: &Path) -> bool {
    root.is_absolute() && path.strip_prefix(root).is_ok_and(|tail| {
        tail.components().all(|part| matches!(part, Component::Normal(_)))
    })
}

pub fn folded(s: &str) -> String {
    s.nfc().flat_map(char::to_lowercase).collect()
}

pub fn search_key(s: &str) -> String {
    s.nfd().filter(|&c| !is_combining_mark(c)).flat_map(char::to_lowercase)
        .map(|c| if c == 'đ' { 'd' } else { c }).collect()
}

pub fn local_entry(path: &Path) -> Result<Entry> {
    let metadata = path.symlink_metadata()?;
    Ok(Entry {
        name: name(path)?.into(),
        is_dir: metadata.is_dir(),
        is_link: metadata.is_symlink() || !(metadata.is_file() || metadata.is_dir()),
        size: if metadata.is_dir() { 0 } else { metadata.len() },
        modified: metadata.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs() as i64),
    })
}

pub fn list_dir(path: &Path, cancel: &tokio_util::sync::CancellationToken) -> Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for item in std::fs::read_dir(path).with_context(|| msg::cannot_read(path.display()))? {
        ensure!(!cancel.is_cancelled(), msg::transfer_cancelled());
        let path = item?.path();
        match local_entry(&path) {
            Ok(entry) => entries.push(entry),
            Err(e) if e.downcast_ref::<std::io::Error>().is_some_and(|err| err.kind() == std::io::ErrorKind::NotFound) => {}
            Err(e) => return Err(e.context(msg::cannot_read(path.display()))),
        }
    }
    Ok(entries)
}

pub fn trash(path: &Path) -> Result<()> {
    name(path)?;
    let path = NSString::from_str(text(path)?);
    let url = NSURL::fileURLWithPath(&path);
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|e| anyhow::anyhow!("{}", e.localizedDescription()))
}

/// Atomically claim the destination on macOS, including case-insensitive volumes.
pub fn rename_new(from: &Path, to: &Path) -> Result<()> {
    let src = CString::new(from.as_os_str().as_bytes())?;
    let dst = CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: both C strings live across this call and neither is modified.
    if unsafe { libc::renamex_np(src.as_ptr(), dst.as_ptr(), libc::RENAME_EXCL) } != 0 {
        bail!(std::io::Error::last_os_error());
    }
    Ok(())
}

type Shortcut = (fn() -> &'static str, &'static str, &'static str);

pub const MAC_LINKS: &[Shortcut] = &[
    (msg::home, "", "house"),
    (msg::downloads, "Downloads", "arrow.down.circle"),
    (msg::desktop, "Desktop", "desktopcomputer"),
    (msg::documents, "Documents", "doc"),
    (msg::pictures, "Pictures", "photo"),
    (msg::music, "Music", "music.note"),
    (msg::movies, "Movies", "film"),
];

pub const ANDROID_LINKS: &[Shortcut] = &[
    (msg::storage, "", "internaldrive"),
    (msg::camera, "DCIM/Camera", "camera"),
    (msg::downloads, "Download", "arrow.down.circle"),
    (msg::pictures, "Pictures", "photo"),
    (msg::music, "Music", "music.note"),
    (msg::movies, "Movies", "film"),
    (msg::documents, "Documents", "doc"),
];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn protect_roots_and_preserve_names() {
        let root = Path::new("/storage/emulated/0");
        assert!(within(root, &root.join("Ảnh/ảnh chụp.jpg")));
        assert!(!within(root, &root.join("../../data")));
        assert!(!within(root, Path::new("/storage/emulated/01")));
        for s in [".", "..", "a/../b", "", "\0", "   "] {
            assert!(validate_name(s).is_err());
        }
        assert_eq!(search_key("ĐÀ Nẵng"), "da nang");
        assert_ne!(folded("ĐÀ Nẵng"), folded("da nang"));
        assert_eq!(folded("ẢNH"), folded("A\u{0309}nh"));
    }

    #[test]
    fn rename_does_not_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("a");
        let to = dir.path().join("b");
        std::fs::write(&from, "a").unwrap();
        std::fs::write(&to, "b").unwrap();
        assert!(rename_new(&from, &to).is_err());
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "b");
    }
}
