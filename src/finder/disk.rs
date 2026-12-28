use super::file::Handle;
use crate::{fs::{self, Entry}, remote::Remote};
use dav_server::{
    davpath::DavPath,
    fs::{DavDirEntry, DavFile, DavFileSystem, DavMetaData, FsError, FsFuture, FsResult, FsStream, OpenOptions, ReadDirMeta},
    memfs::MemFs,
};
use futures_util::stream;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};
use unicode_normalization::UnicodeNormalization;

type Listing = Arc<HashMap<String, Entry>>;

#[derive(Default)]
struct Cache {
    dirs: HashMap<PathBuf, (Instant, Listing)>,
    revision: u64,
}

#[derive(Clone)]
pub(super) struct Disk {
    pub remote: Remote,
    cache: Arc<Mutex<Cache>>,
    presentation: Arc<MemFs>,
    changes: Arc<tokio::sync::Mutex<()>>,
}

pub(super) fn map_error(err: anyhow::Error) -> FsError {
    if let Some(err) = err.downcast_ref::<std::io::Error>() { return err.into(); }
    let msg = err.to_string();
    if msg.contains("No such file") { return FsError::NotFound; }
    if msg.contains("File exists") { return FsError::Exists; }
    if msg.contains("No space left") { return FsError::InsufficientStorage; }
    if msg.contains("Permission denied") { return FsError::Forbidden; }
    eprintln!("Finder: {err:#}");
    FsError::GeneralFailure
}

// Keep Finder's per-folder layout settings in memory. They don't belong in Android storage.
fn layout_file(path: &DavPath) -> Option<DavPath> {
    if !matches!(path.file_name(), Some(".DS_Store" | "._.DS_Store")) { return None; }
    let key: String = path.as_bytes().iter().map(|b| format!("{b:02x}")).collect();
    DavPath::new(&format!("/{key}")).ok()
}

impl Disk {
    pub fn new(remote: Remote) -> Self {
        Self {
            remote, cache: Default::default(), presentation: Arc::from(MemFs::new()),
            changes: Default::default(),
        }
    }

    pub fn invalidate(&self) {
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.dirs.clear();
        cache.revision += 1;
    }

    async fn listing(&self, path: &Path) -> FsResult<Listing> {
        let revision = {
            let cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((when, entries)) = cache.dirs.get(path) {
                if when.elapsed() < Duration::from_secs(2) { return Ok(entries.clone()); }
            }
            cache.revision
        };
        let items = self.remote.list(path).await.map_err(map_error)?;
        let mut entries = HashMap::with_capacity(items.len());
        for entry in items {
            if entry.is_link || matches!(entry.name.as_str(), ".DS_Store" | "._.DS_Store") || entry.name.starts_with(".file-shuttle-") { continue; }
            let key: String = entry.name.nfc().collect();
            // Never silently return the wrong file when two names normalize alike.
            if entries.insert(key, entry).is_some() { return Err(FsError::Exists); }
        }
        let entries = Arc::new(entries);
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if cache.revision == revision {
            if cache.dirs.len() >= 48 { cache.dirs.clear(); }
            cache.dirs.insert(path.to_owned(), (Instant::now(), entries.clone()));
        }
        Ok(entries)
    }

    /// Walk from the selected storage root, using the exact spelling on Android.
    /// Finder may request a decomposed Unicode equivalent of a displayed name.
    async fn resolve(&self, path: &DavPath) -> FsResult<(PathBuf, Option<Entry>)> {
        let mut full = self.remote.root.clone();
        let mut found = Some(Entry::folder(self.remote.label()));
        for part in path.as_rel_ospath() {
            let name = part.to_str().ok_or(FsError::Forbidden)?;
            fs::validate_component(name).map_err(|_| FsError::Forbidden)?;
            if !found.as_ref().is_some_and(|e| e.is_dir) { return Err(FsError::NotFound); }
            if name.starts_with(".file-shuttle-") || matches!(name, ".Spotlight-V100" | ".fseventsd" | ".Trashes" | ".DocumentRevisions-V100") {
                return Err(FsError::Forbidden);
            }
            let key: String = name.nfc().collect();
            let entries = self.listing(&full).await?;
            found = entries.get(&key).cloned();
            full.push(found.as_ref().map_or(key.as_str(), |entry| &entry.name));
        }
        Ok((full, found))
    }

    async fn existing(&self, path: &DavPath) -> FsResult<(PathBuf, Entry)> {
        let (path, entry) = self.resolve(path).await?;
        Ok((path, entry.ok_or(FsError::NotFound)?))
    }

    async fn remove(&self, path: &DavPath, dir: bool) -> FsResult<()> {
        let _guard = self.changes.lock().await;
        let (full, item) = self.existing(path).await?;
        if item.is_dir != dir || full == self.remote.root { return Err(FsError::Forbidden); }
        let result = self.remote.remove(&full, dir, false).await;
        self.invalidate();
        result.map_err(map_error)
    }

    async fn move_item(&self, from: &DavPath, to: &DavPath, replace: bool) -> FsResult<()> {
        let _guard = self.changes.lock().await;
        let (source, entry) = self.existing(from).await?;
        let (dest, existing) = self.resolve(to).await?;
        if existing.is_some_and(|old| !replace || old.is_dir || entry.is_dir) { return Err(FsError::Exists); }
        let result = self.remote.rename(&source, &dest, replace).await;
        self.invalidate();
        result.map_err(map_error)
    }

    pub async fn commit(&self, temp: &Path, path: &Path, size: u64, expected: Option<&Entry>) -> FsResult<()> {
        let _guard = self.changes.lock().await;
        if let Some(previous) = expected {
            let current = self.remote.metadata(path).await.map_err(map_error)?;
            if previous.size != current.size || previous.modified != current.modified || current.is_link || current.is_dir {
                return Err(FsError::Exists);
            }
        }
        let result = self.remote.upload(temp, path, size, 0, expected.is_some(), |_| Ok(())).await;
        self.invalidate();
        result.map_err(map_error)
    }
}

impl DavFileSystem for Disk {
    fn open<'a>(&'a self, path: &'a DavPath, options: OpenOptions) -> FsFuture<'a, Box<dyn DavFile>> {
        Box::pin(async move {
            if let Some(key) = layout_file(path) {
                return self.presentation.open(&key, options).await;
            }
            let (full, entry) = self.resolve(path).await?;
            if entry.is_some() && options.create_new { return Err(FsError::Exists); }
            if entry.is_none() && !(options.create || options.create_new) { return Err(FsError::NotFound); }
            if entry.as_ref().is_some_and(|e| e.is_dir) || (options.write && !self.remote.writable) {
                return Err(FsError::Forbidden);
            }
            let file = Handle::open(self.clone(), full, entry, options).await?;
            Ok(Box::new(file) as Box<dyn DavFile>)
        })
    }

    fn read_dir<'a>(&'a self, path: &'a DavPath, _: ReadDirMeta) -> FsFuture<'a, FsStream<Box<dyn DavDirEntry>>> {
        Box::pin(async move {
            let (dir, item) = self.existing(path).await?;
            if !item.is_dir { return Err(FsError::NotFound); }
            let entries = self.listing(&dir).await?;
            let list: Vec<_> = entries.values().cloned()
                .map(|entry| Ok(Box::new(entry) as Box<dyn DavDirEntry>)).collect();
            Ok(Box::pin(stream::iter(list)) as FsStream<_>)
        })
    }

    fn metadata<'a>(&'a self, path: &'a DavPath) -> FsFuture<'a, Box<dyn DavMetaData>> {
        Box::pin(async move {
            if let Some(key) = layout_file(path) { return self.presentation.metadata(&key).await; }
            let (_, entry) = self.existing(path).await?;
            Ok(Box::new(entry) as Box<dyn DavMetaData>)
        })
    }

    fn symlink_metadata<'a>(&'a self, path: &'a DavPath) -> FsFuture<'a, Box<dyn DavMetaData>> {
        self.metadata(path)
    }

    fn create_dir<'a>(&'a self, path: &'a DavPath) -> FsFuture<'a, ()> {
        Box::pin(async move {
            let _guard = self.changes.lock().await;
            let (full, entry) = self.resolve(path).await?;
            if entry.is_some() { return Err(FsError::Exists); }
            self.remote.mkdir(&full).await.map_err(map_error)?;
            self.invalidate();
            Ok(())
        })
    }

    fn remove_dir<'a>(&'a self, path: &'a DavPath) -> FsFuture<'a, ()> {
        Box::pin(self.remove(path, true))
    }

    fn remove_file<'a>(&'a self, path: &'a DavPath) -> FsFuture<'a, ()> {
        Box::pin(async move {
            if let Some(key) = layout_file(path) { return self.presentation.remove_file(&key).await; }
            self.remove(path, false).await
        })
    }

    fn rename<'a>(&'a self, from: &'a DavPath, to: &'a DavPath) -> FsFuture<'a, ()> {
        Box::pin(self.move_item(from, to, false))
    }

    fn rename_replace<'a>(&'a self, from: &'a DavPath, to: &'a DavPath) -> FsFuture<'a, ()> {
        Box::pin(self.move_item(from, to, true))
    }

    fn copy<'a>(&'a self, from: &'a DavPath, to: &'a DavPath) -> FsFuture<'a, ()> {
        Box::pin(async move {
            let (source, entry) = self.existing(from).await?;
            let (dest, existing) = self.resolve(to).await?;
            let (file, temp) = tempfile::NamedTempFile::new()?.into_parts();
            let mut file = tokio::fs::File::from_std(file);
            self.remote.download(&source, &mut file, entry.size, |_| Ok(())).await.map_err(map_error)?;
            self.commit(&temp, &dest, entry.size, existing.as_ref()).await
        })
    }

    fn get_quota(&self) -> FsFuture<'_, (u64, Option<u64>)> {
        Box::pin(async move {
            let (total, free) = self.remote.capacity().await.map_err(map_error)?;
            if total == 0 { return Err(FsError::NotImplemented); }
            Ok((total.saturating_sub(free), Some(total)))
        })
    }
}

impl DavDirEntry for Entry {
    fn name(&self) -> Vec<u8> { self.name.as_bytes().to_vec() }
    fn metadata(&self) -> FsFuture<'_, Box<dyn DavMetaData>> {
        Box::pin(async move { Ok(Box::new(self.clone()) as Box<dyn DavMetaData>) })
    }
}

impl DavMetaData for Entry {
    fn len(&self) -> u64 { if self.is_dir { 0 } else { self.size } }
    fn modified(&self) -> FsResult<SystemTime> { Ok(self.time()) }
    fn is_dir(&self) -> bool { self.is_dir }
    fn is_symlink(&self) -> bool { self.is_link }
}
