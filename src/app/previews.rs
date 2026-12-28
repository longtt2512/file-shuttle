use super::*;
use std::sync::atomic::AtomicU64;

#[derive(Clone, Copy)]
pub(super) enum PreviewMode {
    // Let a second click reach the same row before shrinking the list.
    Pending(Instant),
    Inline,
    Expanded,
}

pub(super) struct Preview {
    pub id: u64,
    pub side: Side,
    pub path: PathBuf,
    pub entry: Entry,
    pub mode: PreviewMode,
    pub neighbors: (Option<usize>, Option<usize>),
    pub kind: preview::Kind,
    // Release the native view before deleting its temporary file.
    pub native: Option<preview::NativeView>,
    pub content: Option<Outcome<preview::Content>>,
    pub progress: Arc<AtomicU64>,
    pub copied: Option<Instant>,
    stop: CancellationToken,
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

impl Preview {
    pub(super) fn fail(&mut self, error: String) {
        self.native = None;
        self.stop.cancel();
        self.content = Some(Err(error));
    }
}

impl App {
    pub(super) fn preview_expanded(&self) -> bool {
        matches!(
            self.preview.as_ref().map(|p| p.mode),
            Some(PreviewMode::Expanded)
        )
    }

    pub(super) fn inspect_selection(&mut self, side: Side) {
        let pane = self.pane(side);
        if self.job.is_some() || self.quitting || !pane.ready() {
            self.preview = None;
            return;
        }
        let Some(file) = pane.single_file() else {
            self.preview = None;
            return;
        };
        let mode = match &self.preview {
            Some(p) if p.side == side && p.entry.name == file.name => return,
            Some(p) if p.side == side && matches!(p.mode, PreviewMode::Inline) => {
                PreviewMode::Inline
            }
            _ => {
                let delay = self
                    .bus
                    .ctx
                    .options(|o| o.input_options.max_double_click_delay);
                PreviewMode::Pending(Instant::now() + Duration::from_secs_f64(delay))
            }
        };
        self.start_preview(side, file.clone(), mode);
    }

    pub(super) fn inline_side(&mut self) -> Option<Side> {
        let current = self.preview.as_mut()?;
        let side = current.side;
        match current.mode {
            PreviewMode::Expanded => return None,
            PreviewMode::Inline => {}
            PreviewMode::Pending(when) => {
                let remaining = when.saturating_duration_since(Instant::now());
                if !remaining.is_zero() {
                    self.bus.ctx.request_repaint_after(remaining);
                    return None;
                }
                if self.dialog.is_some()
                    || egui::Popup::is_any_open(&self.bus.ctx)
                    || self.bus.ctx.input(|input| input.pointer.any_down())
                {
                    return None;
                }
                // Let the list handle a pending mouse-up at its original size.
                if self.bus.ctx.input(|input| input.pointer.any_released()) {
                    self.bus.ctx.request_repaint();
                    return None;
                }
                current.mode = PreviewMode::Inline;
                self.pane_mut(side).reveal_selection();
            }
        }
        Some(side)
    }

    pub(super) fn dismiss_preview(&mut self) {
        let Some(mut current) = self.preview.take() else {
            return;
        };
        let pane = self.pane_mut(current.side);
        if matches!(current.mode, PreviewMode::Expanded) && pane.single_file().is_some() {
            current.mode = PreviewMode::Inline;
            pane.reveal_selection();
            self.preview = Some(current);
        }
        self.bus.ctx.request_repaint();
    }

    pub(super) fn preview_selection(&mut self, side: Side) {
        let pane = self.pane(side);
        if !pane.ready() || self.job.is_some() || self.quitting {
            return;
        }
        let entry = if pane.selected.len() == 1 {
            pane.single_file()
        } else {
            pane.selection()
                .find(|entry| !entry.is_dir && !entry.is_link)
        };
        let Some(entry) = entry.cloned() else { return };
        if self
            .preview
            .as_ref()
            .is_some_and(|p| p.side == side && p.entry.name == entry.name)
        {
            // Keep the cache, text scroll position and playback session when resizing.
            let neighbors = pane.preview_neighbors(&entry.name);
            if let Some(current) = &mut self.preview {
                current.neighbors = neighbors;
                current.mode = PreviewMode::Expanded;
            }
            self.bus.ctx.request_repaint();
        } else {
            self.start_preview(side, entry, PreviewMode::Expanded);
        }
    }

    pub(super) fn reload_preview(&mut self) {
        if let Some(current) = &self.preview {
            self.start_preview(current.side, current.entry.clone(), current.mode);
        }
    }

    fn start_preview(&mut self, side: Side, entry: Entry, mode: PreviewMode) {
        let source = match side {
            Side::Mac => preview::Source::Mac,
            Side::Android => {
                let Some(remote) = self.disk() else { return };
                preview::Source::Android(remote.clone())
            }
        };
        let pane = self.pane(side);
        let path = pane.path.join(&entry.name);
        let neighbors = if matches!(mode, PreviewMode::Expanded) {
            pane.preview_neighbors(&entry.name)
        } else {
            (None, None)
        };
        let id = self.next_id();
        let stop = CancellationToken::new();
        let progress = Arc::new(AtomicU64::default());
        self.preview = Some(Preview {
            id,
            side,
            entry,
            mode,
            neighbors,
            kind: preview::Kind::from_path(&path),
            path: path.clone(),
            native: None,
            content: None,
            progress: progress.clone(),
            copied: None,
            stop: stop.clone(),
        });
        let bus = self.bus.clone();
        tokio::spawn(async move {
            let load = async {
                // Avoid fetching every intermediate file when scrolling with the keyboard.
                if !matches!(mode, PreviewMode::Expanded) {
                    tokio::time::sleep(Duration::from_millis(140)).await;
                }
                preview::prepare(source, &path, &progress, stop.clone()).await
            };
            tokio::select! {
                biased;
                _ = stop.cancelled() => {}
                result = load => {
                    bus.send(Event::PreviewLoaded(id, result.map_err(message)));
                }
            }
        });
        self.bus.ctx.request_repaint();
    }

    pub(super) fn preview_loaded(&mut self, id: u64, result: Outcome<preview::Loaded>) {
        let Some(current) = self.preview.as_mut().filter(|p| p.id == id) else {
            return;
        };
        match result {
            Ok(loaded) => {
                current.entry = loaded.entry;
                current.kind = loaded.kind;
                current.content = Some(Ok(loaded.content));
            }
            Err(error) => current.fail(error),
        }
    }

    pub(super) fn step_preview(&mut self, row: usize) {
        let Some(current) = &self.preview else { return };
        let side = current.side;
        let pane = self.pane_mut(side);
        let Some(&index) = pane.visible.get(row) else {
            return;
        };
        let entry = pane.entries[index].clone();
        if !pane.ready() || entry.is_dir || entry.is_link {
            return;
        }
        if pane.selected.len() <= 1 {
            pane.select(index, false, false);
        }
        pane.scroll_to = Some(row);
        self.start_preview(side, entry, PreviewMode::Expanded);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use preview::{Content, Kind, Loaded, Resource};

    #[tokio::test]
    async fn expanding_and_collapsing_preserves_the_loaded_preview() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = App::with_preferences(
            Context::default(),
            Preferences {
                mac_path: dir.path().into(),
                ..Default::default()
            },
        );
        let image = dir.path().join("image.png");
        std::fs::write(&image, include_bytes!("../../assets/AppIcon.png"))?;
        let entry = fs::local_entry(&image)?;
        app.mac.finish(0, Ok(vec![entry.clone()]), false);
        app.mac.select(0, false, false);
        app.bus
            .ctx
            .options_mut(|o| o.input_options.max_double_click_delay = 0.);
        app.inspect_selection(Side::Mac);
        assert_eq!(app.inline_side(), Some(Side::Mac));
        let preview = app.preview.as_ref().unwrap();
        let (id, stop) = (preview.id, preview.stop.clone());
        let cached = tempfile::NamedTempFile::new()?.into_temp_path();
        let path = cached.to_path_buf();
        app.preview_loaded(
            id,
            Ok(Loaded {
                entry,
                kind: Kind::Image,
                content: Content::Native(Resource::Cached(cached)),
            }),
        );

        app.preview_selection(Side::Mac);
        assert!(app.preview_expanded());
        assert_eq!(app.inline_side(), None);
        app.dismiss_preview();
        assert_eq!(app.inline_side(), Some(Side::Mac));
        assert_eq!(app.preview.as_ref().unwrap().id, id);
        assert!(path.exists() && !stop.is_cancelled());

        app.dismiss_preview();
        assert!(app.preview.is_none() && stop.is_cancelled());
        assert!(!path.exists());
        assert_eq!(app.mac.selected_paths(), [image]);
        Ok(())
    }

    #[tokio::test]
    async fn changing_selection_cancels_pending_work_and_keeps_multi_selection(
    ) -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = App::with_preferences(
            Context::default(),
            Preferences {
                mac_path: dir.path().into(),
                ..Default::default()
            },
        );
        let mut entries = vec![Entry::folder("Folder".into())];
        for name in ["a.txt", "b.txt"] {
            let path = dir.path().join(name);
            std::fs::write(&path, name)?;
            entries.push(fs::local_entry(&path)?);
        }
        app.mac.finish(0, Ok(entries), false);
        app.mac.select(0, false, false);
        app.inspect_selection(Side::Mac);
        assert!(app.preview.is_none());

        app.mac.move_selection(true, false);
        app.inspect_selection(Side::Mac);
        let first = app.preview.as_ref().unwrap();
        assert!(matches!(first.mode, PreviewMode::Pending(_)));
        let stop = first.stop.clone();
        app.mac.move_selection(true, true);
        app.inspect_selection(Side::Mac);
        assert!(stop.is_cancelled() && app.preview.is_none());
        let selected = app.mac.selected_paths();
        assert_eq!(selected.len(), 2);
        app.preview_selection(Side::Mac);
        app.step_preview(app.preview.as_ref().unwrap().neighbors.1.unwrap());
        app.dismiss_preview();
        assert!(app.preview.is_none());
        assert_eq!(app.mac.selected_paths(), selected);
        Ok(())
    }

    #[tokio::test]
    async fn disconnect_cancels_pending_android_preview() -> anyhow::Result<()> {
        let root = tempfile::tempdir()?;
        std::fs::write(root.path().join("sample.txt"), "Sample")?;
        let disk = crate::tests::virtual_disk(root.path()).await?;
        let mut app = App::with_preferences(Context::default(), Preferences::default());
        app.screen = Screen::Files;
        app.android = Pane::new(Side::Android, disk.root.clone(), disk.root.clone());
        let entries = disk.list(&disk.root).await?;
        app.android.finish(0, Ok(entries), false);
        app.android.select(0, false, false);
        let device = Device {
            serial: "fixture".into(),
            model: "Test".into(),
            state: State::Ready,
            link: Link::Mtp,
            mtp_location: Some(1),
        };
        app.selected = Some(device.id());
        let mut row = Row::new(device, app.next_id());
        row.details = Some(Details {
            model: "Test".into(),
            version: String::new(),
            disks: vec![disk],
        });
        app.devices.push(row);
        app.preview_selection(Side::Android);
        let stop = app.preview.as_ref().unwrap().stop.clone();
        app.apply_scan(Scan::default(), vec![]);
        assert!(stop.is_cancelled());
        assert!(app.preview.is_none());
        assert!(!app.android.ready());
        Ok(())
    }

    #[tokio::test]
    async fn late_result_after_switch_or_close_cannot_take_over_the_viewer() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let prefs = Preferences {
            mac_path: dir.path().into(),
            ..Default::default()
        };
        let mut app = App::with_preferences(Context::default(), prefs);
        app.screen = Screen::Files;
        let mut files = Vec::new();
        for name in ["first.png", "second.txt", "third.txt"] {
            let path = dir.path().join(name);
            std::fs::write(&path, "sample")?;
            files.push(fs::local_entry(&path)?);
        }
        app.mac.finish(0, Ok(files), false);
        app.mac.select(0, false, false);
        app.mac.select(2, true, false);
        app.preview_selection(Side::Mac);
        let first = app.preview.as_ref().unwrap();
        let (id, cancel, entry) = (first.id, first.stop.clone(), first.entry.clone());
        app.step_preview(first.neighbors.1.unwrap());
        assert!(cancel.is_cancelled());
        let cached = tempfile::NamedTempFile::new()?.into_temp_path();
        let path = cached.to_path_buf();
        app.handle(Event::PreviewLoaded(
            id,
            Ok(Loaded {
                entry,
                kind: Kind::Image,
                content: Content::Native(Resource::Cached(cached)),
            }),
        ));
        assert!(!path.exists());
        let last = app.preview.as_ref().unwrap();
        assert_eq!(last.entry.name, "third.txt");
        assert!(last.content.is_none());
        assert_eq!(app.mac.selected.len(), 2);
        let id = last.id;
        let cancel = last.stop.clone();
        app.show(Screen::Devices);
        assert!(cancel.is_cancelled());
        app.handle(Event::PreviewLoaded(id, Err("late error".into())));
        assert!(app.preview.is_none() && app.dialog.is_none());
        Ok(())
    }
}
