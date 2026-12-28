use crate::i18n as msg;
use crate::{fs::{self, Entry}, remote::Remote};
use anyhow::{bail, ensure, Context, Result};
use std::{
    collections::{HashSet, VecDeque},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::{fs::File, task::spawn_blocking};
use tokio_util::sync::CancellationToken;
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side { Mac, Android }

impl Side {
    pub fn other(self) -> Self { if self == Self::Mac { Self::Android } else { Self::Mac } }
    pub fn send_label_fn(self) -> fn() -> &'static str {
        match self { Self::Mac => msg::send, Self::Android => msg::receive }
    }
    pub fn send_label(self) -> &'static str { self.send_label_fn()() }
}

pub async fn list(side: Side, remote: Option<&Remote>, path: &Path, cancel: &CancellationToken) -> Result<Vec<Entry>> {
    ensure!(!cancel.is_cancelled(), msg::transfer_cancelled());
    match side {
        Side::Mac => {
            let path = path.to_path_buf();
            let cancel = cancel.clone();
            spawn_blocking(move || fs::list_dir(&path, &cancel)).await?
        }
        Side::Android => {
            let remote = remote.context(msg::no_android())?;
            tokio::select! {
                _ = cancel.cancelled() => bail!(msg::transfer_cancelled()),
                result = remote.list(path) => result,
            }
        }
    }
}

#[derive(Debug, Clone)]
pub enum Edit {
    NewFolder(PathBuf),
    Rename(PathBuf, PathBuf),
    Remove(Vec<(PathBuf, bool)>),
}

impl Edit {
    pub async fn run(self, side: Side, remote: Option<Remote>) -> Result<String> {
        let phone = || remote.as_ref().context(msg::device_disconnected());
        match self {
            Self::NewFolder(path) => {
                let name = fs::name(&path)?.to_owned();
                match side {
                    Side::Mac => tokio::fs::create_dir(path).await?,
                    Side::Android => phone()?.mkdir(&path).await?,
                }
                Ok(msg::created(name))
            }
            Self::Rename(from, to) => {
                let name = fs::name(&to)?.to_owned();
                match side {
                    Side::Mac => spawn_blocking(move || fs::rename_new(&from, &to)).await??,
                    Side::Android => phone()?.rename(&from, &to, false).await?,
                }
                Ok(msg::renamed(name))
            }
            Self::Remove(items) => {
                let total = items.len();
                for (index, (path, dir)) in items.into_iter().enumerate() {
                    let name = fs::name(&path)?.to_owned();
                    match side {
                        Side::Mac => spawn_blocking(move || fs::trash(&path)).await?,
                        Side::Android => phone()?.remove(&path, dir, true).await,
                    }.with_context(|| msg::delete_failed(index, total, name))?;
                }
                Ok(match side {
                    Side::Mac => msg::trashed(msg::items(total)),
                    Side::Android => msg::removed(msg::items(total)),
                })
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub file: String,
    pub bytes: u64,
    pub total: u64,
    pub index: usize,
    pub count: usize,
}

pub struct Batch {
    pub source: Side,
    pub remote: Remote,
    pub paths: Vec<PathBuf>,
    pub dest: PathBuf,
}

struct Item {
    source: PathBuf,
    relative: PathBuf,
    entry: Entry,
}

struct Plan {
    dest: PathBuf,
    items: Vec<Item>,
}

struct Tracker<F> {
    value: Progress,
    last: Instant,
    send: F,
    cancel: CancellationToken,
}

impl<F: FnMut(Progress)> Tracker<F> {
    fn report(&mut self, bytes: u64, force: bool) -> Result<()> {
        ensure!(!self.cancel.is_cancelled(), msg::transfer_cancelled());
        self.value.bytes = bytes;
        if force || self.last.elapsed() >= Duration::from_millis(70) {
            self.last = Instant::now();
            (self.send)(self.value.clone());
        }
        Ok(())
    }
}

// Reserve names against both the destination and other sources in the same batch.
// Normalize only for comparison. Preserve the user's original spelling on disk.
fn available_name(entry: &Entry, names: &mut HashSet<String>) -> String {
    let original = &entry.name;
    if names.insert(fs::folded(original)) { return original.clone(); }
    let (base, ext) = match original.rfind('.') {
        Some(index) if !entry.is_dir && index > 0 => original.split_at(index),
        _ => (original.as_str(), ""),
    };
    for index in 2.. {
        let suffix = format!(" {index}{ext}");
        let mut base = base;
        while base.len() + suffix.len() > 255 && !base.is_empty() {
            base = &base[..base.char_indices().last().unwrap().0];
        }
        let name = format!("{base}{suffix}");
        if names.insert(fs::folded(&name)) { return name; }
    }
    unreachable!()
}

impl Batch {
    async fn plan(&self, source: &Path, dest: PathBuf, root: Entry, cancel: &CancellationToken) -> Result<Plan> {
        let mut items = Vec::new();
        let mut pending = VecDeque::from([Item { source: source.into(), relative: PathBuf::new(), entry: root }]);
        while let Some(item) = pending.pop_front() {
            ensure!(!cancel.is_cancelled(), msg::transfer_cancelled());
            ensure!(!item.entry.is_link, msg::special_file(item.source.display()));
            if item.entry.is_dir {
                for child in list(self.source, Some(&self.remote), &item.source, cancel).await? {
                    fs::validate_component(&child.name)?;
                    if self.source == Side::Mac && (child.name == ".DS_Store" || child.name.starts_with("._")) {
                        continue;
                    }
                    let target = if self.source == Side::Mac { child.name.nfc().collect() } else { child.name.clone() };
                    if self.source == Side::Mac { fs::validate_name(&target)?; }
                    pending.push_back(Item {
                        source: item.source.join(&child.name),
                        relative: item.relative.join(target), entry: child,
                    });
                }
            }
            items.push(item);
        }
        Ok(Plan { dest, items })
    }

    pub async fn run(
        self, cancel: CancellationToken, send: impl FnMut(Progress) + Send,
    ) -> Result<String> {
        ensure!(!self.paths.is_empty(), msg::empty_selection());
        ensure!(self.dest.is_absolute(), msg::invalid_destination());
        ensure!(!cancel.is_cancelled(), msg::transfer_cancelled());
        let mut tracker = Tracker { value: Progress::default(), last: Instant::now(), send, cancel };
        let mut names: HashSet<_> = list(self.source.other(), Some(&self.remote), &self.dest, &tracker.cancel).await?
            .into_iter().map(|e| fs::folded(&e.name)).collect();
        let mut plans = Vec::new();
        let mut renamed = 0;
        for source in &self.paths {
            ensure!(!tracker.cancel.is_cancelled(), msg::transfer_cancelled());
            let mut entry = match self.source {
                Side::Mac => {
                    let path = source.clone();
                    spawn_blocking(move || fs::local_entry(&path)).await??
                }
                Side::Android => self.remote.metadata(source).await?,
            };
            if self.source == Side::Mac { entry.name = entry.name.nfc().collect(); }
            let target = available_name(&entry, &mut names);
            if self.source == Side::Mac { fs::validate_name(&target)?; }
            if target != entry.name { renamed += 1; }
            let plan = self.plan(source, self.dest.join(target), entry, &tracker.cancel).await?;
            tracker.value.total = plan.items.iter().filter(|item| !item.entry.is_dir)
                .try_fold(tracker.value.total, |total, item| total.checked_add(item.entry.size))
                .context(msg::batch_too_large())?;
            tracker.value.count += plan.items.len();
            plans.push(plan);
        }
        if self.source == Side::Mac {
            ensure!(self.remote.writable, msg::storage_read_only());
            if let Ok((total, free)) = self.remote.capacity().await {
                ensure!(total == 0 || tracker.value.total <= free, msg::out_of_space());
            }
        }
        tracker.report(0, true)?;
        for (i, plan) in plans.iter().enumerate() {
            self.copy(plan, &mut tracker).await
                .with_context(|| msg::copy_failed(i, plans.len(), &plan.items[0].entry.name))?;
        }
        (tracker.send)(tracker.value.clone());
        let size = fs::size_text(tracker.value.total);
        let items = msg::items(plans.len());
        let mut status = match self.source {
            Side::Mac => msg::sent(items, size),
            Side::Android => msg::received(items, size),
        };
        if renamed > 0 {
            status.push_str(" · ");
            status.push_str(&msg::kept_both(renamed));
        }
        Ok(status)
    }

    async fn copy(&self, plan: &Plan, tracker: &mut Tracker<impl FnMut(Progress) + Send>) -> Result<()> {
        let root_is_dir = plan.items[0].entry.is_dir;
        let temp = if self.source == Side::Android {
            Some(tempfile::Builder::new().prefix(".file-shuttle-").tempdir_in(&self.dest)?)
        } else { None };
        let staging = match &temp {
            Some(dir) => dir.path().join("item"),
            None if root_is_dir => self.remote.stage_for(&plan.dest),
            None => plan.dest.clone(),
        };
        let mut made_remote_dir = false;
        let result = async {
            for item in &plan.items {
                let path = if item.relative.as_os_str().is_empty() { staging.clone() } else { staging.join(&item.relative) };
                let start = tracker.value.bytes;
                tracker.value.file.clone_from(&item.entry.name);
                tracker.value.index += 1;
                tracker.report(start, tracker.value.index == 1)?;
                if item.entry.is_dir {
                    match self.source {
                        Side::Mac => {
                            self.remote.mkdir(&path).await?;
                            made_remote_dir = true;
                        }
                        Side::Android => tokio::fs::create_dir(&path).await?,
                    }
                    continue;
                }
                let size = item.entry.size;
                let cancel = tracker.cancel.clone();
                let mut tick = |n| {
                    ensure!(n <= size, msg::source_changed());
                    tracker.report(start + n, false)
                };
                match self.source {
                    Side::Mac => self.remote.upload(&item.source, &path, size, item.entry.modified, false, tick).await?,
                    Side::Android => {
                        let mut output = File::create_new(&path).await?;
                        tokio::select! {
                            _ = cancel.cancelled() => bail!(msg::transfer_cancelled()),
                            result = self.remote.download(&item.source, &mut output, size, &mut tick) => result?,
                        }
                        if item.entry.modified > 0 {
                            output.into_std().await.set_modified(item.entry.time())?;
                        }
                    }
                }
                tracker.report(start + size, false)?;
            }
            tracker.report(tracker.value.bytes, false)?;
            if self.source == Side::Android {
                fs::rename_new(&staging, &plan.dest)?;
            } else if root_is_dir {
                self.remote.rename(&staging, &plan.dest, false).await?;
            }
            Ok(())
        }.await;
        if let (Err(cause), true) = (&result, made_remote_dir) {
            if let Err(err) = self.remote.remove(&staging, true, true).await {
                bail!("{cause:#}. {}", msg::cleanup_failed(staging.display(), format_args!("{err:#}")));
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn collisions_preserve_extension_and_both_copies() {
        let mut names = HashSet::new();
        let mut e = Entry::folder("ảnh.jpg".into());
        e.is_dir = false;
        assert_eq!(available_name(&e, &mut names), "ảnh.jpg");
        e.name = "ẢNH.jpg".into();
        assert_eq!(available_name(&e, &mut names), "ẢNH 2.jpg");
        assert_eq!(available_name(&e, &mut names), "ẢNH 3.jpg");
    }
}
