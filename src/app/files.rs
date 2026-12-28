use super::*;

impl App {
    pub(super) fn writable(&self, side: Side) -> bool {
        side == Side::Mac || self.disk().is_some_and(|disk| disk.writable)
    }

    pub(super) fn pane(&self, side: Side) -> &Pane {
        match side { Side::Mac => &self.mac, Side::Android => &self.android }
    }

    pub(super) fn pane_mut(&mut self, side: Side) -> &mut Pane {
        match side { Side::Mac => &mut self.mac, Side::Android => &mut self.android }
    }

    pub(super) fn close_file_dialog(&mut self) {
        if matches!(self.dialog, Some(Dialog::Name { .. } | Dialog::Remove { .. })) {
            self.dialog = None;
        }
    }

    fn location_key(&self) -> Option<String> {
        Some(format!("{}:{}", self.selected.as_ref()?, self.disk()?.id()))
    }

    pub(super) fn reset_android(&mut self) {
        if self.preview.as_ref().is_some_and(|p| p.side == Side::Android) {
            self.preview = None;
        }
        let generation = self.android.generation + 1;
        let Some(disk) = self.disk() else {
            self.android = Pane::new(Side::Android, PathBuf::new(), PathBuf::new());
            self.android.generation = generation;
            return;
        };
        let root = disk.root.clone();
        let path = self.location_key().and_then(|key| self.prefs.android_paths.get(&key))
            .filter(|p| fs::within(&root, p)).cloned().unwrap_or_else(|| root.clone());
        self.android = Pane::new(Side::Android, root, path);
        self.android.generation = generation;
        self.navigate(Side::Android, Navigation::Reload);
    }

    pub(super) fn navigate(&mut self, side: Side, action: Navigation) {
        let disk = self.disk().cloned();
        if side == Side::Android && disk.is_none() { return; }
        let pane = self.pane_mut(side);
        if !pane.navigate(action) { return; }
        let generation = pane.generation;
        let path = pane.path.clone();
        let cancel = pane.listing.clone();
        if self.preview.as_ref().is_some_and(|p| p.side == side) {
            self.preview = None;
        }
        self.bus.spawn(async move {
            let result = transfer::list(side, disk.as_ref(), &path, &cancel).await;
            Event::Directory(side, generation, result)
        });
    }

    pub(super) fn loaded(&mut self, side: Side, generation: u64, result: anyhow::Result<Vec<Entry>>) {
        let hidden = self.prefs.show_hidden;
        let missing = result.as_ref().is_err_and(|err| {
            err.downcast_ref::<std::io::Error>().is_some_and(|io| {
                matches!(io.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory)
            })
        });
        if !self.pane_mut(side).finish(generation, result.map_err(message), hidden) { return; }
        let pane = self.pane(side);
        if let Some(err) = &pane.error {
            let fallback = if side == Side::Mac { fs::home() } else { pane.root.clone() };
            let restore = pane.path != fallback && pane.back.is_empty() && missing;
            self.note(err.clone(), true);
            if restore {
                self.navigate(side, Navigation::Open(fallback));
                self.pane_mut(side).back.clear();
            }
        } else if side == Side::Mac {
            self.prefs.mac_path = self.mac.path.clone();
        } else if let Some(key) = self.location_key() {
            self.prefs.android_paths.insert(key, self.android.path.clone());
        }
    }

    pub(super) fn refresh(&mut self) {
        if self.preview_expanded() {
            self.reload_preview();
            return;
        }
        if let Some(mount) = self.current().and_then(|r| r.mounted.as_ref()) { mount.refresh(); }
        self.scan();
        if let Some(id) = self.selected.clone() { self.inspect(&id); }
        if self.screen == Screen::Files {
            self.navigate(Side::Mac, Navigation::Reload);
            self.navigate(Side::Android, Navigation::Reload);
        }
    }

    pub(super) fn set_hidden(&mut self, hidden: bool) {
        self.preview = None;
        self.prefs.show_hidden = hidden;
        self.mac.filter(hidden);
        self.android.filter(hidden);
        self.update_menu();
    }

    pub(super) fn transfer(&mut self, source: Side, paths: Vec<PathBuf>) {
        if self.job.is_some() || self.quitting || paths.is_empty() { return; }
        let Some(remote) = self.disk().cloned() else {
            self.fail(msg::select_device().into());
            return;
        };
        if !self.writable(source.other()) { self.fail(msg::storage_read_only().into()); return; }
        let target = self.pane(source.other());
        if !target.ready() {
            self.fail(msg::destination_busy().into());
            return;
        }
        let batch = Batch { source, remote, paths, dest: target.path.clone() };
        self.preview = None;
        let cancel = CancellationToken::new();
        self.job = Some(Job {
            device: self.selected.clone(), label: source.send_label_fn(), started: Instant::now(),
            cancel: Some(cancel.clone()), progress: Some(Progress::default()),
        });
        let bus = self.bus.clone();
        self.bus.spawn(async move {
            Event::Finished(batch.run(cancel, |progress| bus.send(Event::Progress(progress))).await.map_err(message))
        });
    }

    pub(super) fn edit(&mut self, side: Side, edit: Edit) {
        if self.job.is_some() || self.quitting || !self.pane(side).ready() || !self.writable(side) { return; }
        let disk = self.disk().cloned();
        if side == Side::Android && disk.is_none() { return; }
        let label: fn() -> &'static str = match edit {
            Edit::NewFolder(_) => msg::creating,
            Edit::Rename(..) => msg::renaming,
            Edit::Remove(_) => msg::deleting,
        };
        self.preview = None;
        self.job = Some(Job {
            device: if side == Side::Android { self.selected.clone() } else { None },
            label, started: Instant::now(), cancel: None, progress: None,
        });
        self.bus.spawn(async move { Event::Finished(edit.run(side, disk).await.map_err(message)) });
    }

    pub(super) fn refresh_capacity(&self, generation: u64, disk: Remote) {
        let bus = self.bus.clone();
        tokio::spawn(async move {
            if let Ok(capacity) = disk.capacity().await {
                bus.send(Event::Capacity(generation, disk.id(), capacity));
            }
        });
    }

    pub(super) fn finished(&mut self, result: Outcome<String>) {
        let Some(job) = self.job.take() else { return };
        match result {
            Ok(msg) => self.note(msg, false),
            Err(error) if job.cancel.is_some_and(|c| c.is_cancelled()) => self.note(error, false),
            Err(error) => self.fail(error),
        }
        self.select_default();
        self.navigate(Side::Mac, Navigation::Reload);
        if self.selected == job.device {
            if let Some(row) = self.current() {
                if let Some(mount) = &row.mounted { mount.refresh(); }
                if let Some(disk) = self.disk().cloned() {
                    self.refresh_capacity(row.generation, disk);
                }
            }
            self.navigate(Side::Android, Navigation::Reload);
        }
    }

    pub(super) fn ask_name(&mut self, side: Side, rename: bool) {
        let pane = self.pane(side);
        if self.job.is_some() || !self.writable(side) || !pane.ready() || (rename && pane.selected.len() != 1) { return; }
        let old = if rename { pane.selected_paths().pop() } else { None };
        let value = old.as_ref().and_then(|p| fs::name(p).ok()).unwrap_or_default().to_string();
        self.dialog = Some(Dialog::Name { side, old, value, focus: true });
    }

    pub(super) fn ask_remove(&mut self, side: Side) {
        let pane = self.pane(side);
        if self.job.is_some() || !self.writable(side) || !pane.ready() || pane.selected.is_empty() { return; }
        let items = pane.selection().map(|e| (pane.path.join(&e.name), e.is_dir)).collect();
        self.dialog = Some(Dialog::Remove { side, items });
    }

    pub(super) fn open_entry(&mut self, side: Side, path: PathBuf, dir: bool, preview: bool) {
        if dir && !preview { self.navigate(side, Navigation::Open(path)); return; }
        self.preview = None;
        if side == Side::Mac {
            self.open(path, preview, false);
        } else if let (Some(id), Ok(relative)) = (self.selected.clone(), path.strip_prefix(&self.android.root)) {
            let action = if preview { AfterMount::Preview(relative.into()) } else { AfterMount::Open(relative.into()) };
            self.mount(&id, action);
        }
    }

    pub(super) fn open(&self, path: PathBuf, preview: bool, reveal: bool) {
        let bus = self.bus.clone();
        tokio::spawn(async move {
            let mut cmd = tokio::process::Command::new(if preview { "/usr/bin/qlmanage" } else { "/usr/bin/open" });
            if preview { cmd.arg("-p"); }
            if reveal { cmd.arg("-R"); }
            match cmd.arg(path).output().await {
                Ok(output) if output.status.success() => {}
                Ok(output) => bus.send(Event::OpenError(String::from_utf8_lossy(&output.stderr).trim().to_string())),
                Err(error) => bus.send(Event::OpenError(error.to_string())),
            }
        });
    }
}
