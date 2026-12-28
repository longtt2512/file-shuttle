use super::*;

impl App {
    pub(super) fn current(&self) -> Option<&Row> {
        let id = self.selected.as_deref()?;
        self.devices.iter().find(|d| d.device.id() == id)
    }

    pub(super) fn disk(&self) -> Option<&Remote> { self.current()?.disk(&self.prefs) }

    pub(super) fn scan(&mut self) {
        if self.scanning { return; }
        self.scanning = true;
        let mounts: Vec<_> = self.devices.iter().filter(|r| !r.pending_mount)
            .filter_map(|r| Some((r.generation, r.mounted.clone()?))).collect();
        self.bus.spawn(async move {
            let scan = device::scan().await;
            let ejected = mounts.into_iter().filter_map(|(id, mount)| (!mount.active()).then_some(id)).collect();
            Event::Devices(scan, ejected)
        });
    }

    pub(super) fn apply_scan(&mut self, scan: Scan, ejected: Vec<u64>) {
        self.scanning = false;
        self.next_scan = Instant::now() + Duration::from_secs(3);
        if self.scan_errors != scan.errors {
            for err in &scan.errors { self.note(err.clone(), true); }
            self.scan_errors = scan.errors.clone();
        }
        let old_selected = self.current().map(|r| r.generation);
        let watching_emulator = self.current().is_some_and(|r| r.device.emulator()) && self.screen == Screen::Devices;
        let mut old = std::mem::take(&mut self.devices);
        let mut changed = false;
        let mut new_connection = None;
        for mut device in scan.devices {
            let existing = old.iter().position(|r| {
                if r.device.id() != device.id() || r.device.state != device.state { return false; }
                if r.link() == Link::Mtp {
                    return r.device.mtp_location == device.mtp_location || scan.mtp_failed;
                }
                r.device.link == device.link || scan.adb_failed
            });
            if let Some(position) = existing {
                let mut row = old.remove(position);
                if scan.mtp_failed { device.mtp_location = row.device.mtp_location; }
                if !scan.adb_failed && device != row.device {
                    row.use_mtp = row.link() == Link::Mtp && device.link == Link::Usb;
                    row.device = device;
                    changed = true;
                }
                if ejected.contains(&row.generation) && !row.pending_mount {
                    row.mounted = None;
                    self.note(msg::ejected_finder(row.name(&self.prefs)), false);
                    changed = true;
                }
                self.devices.push(row);
            } else {
                changed = true;
                if device.state == State::Ready && !device.emulator() {
                    let requested = match self.screen {
                        Screen::Usb(link) => device.link == link || (link == Link::Mtp && device.mtp_location.is_some()),
                        Screen::Add => true,
                        Screen::Wifi => device.link == Link::Wifi && (self.wifi.busy || matches!(self.wifi.feedback, Some(Ok(_)))),
                        _ => watching_emulator,
                    };
                    if requested { new_connection = Some(device.id()); }
                }
                self.note(format!("{} · {}", device.model, device.link.title()), false);
                let generation = self.next_id();
                self.devices.push(Row::new(device, generation));
            }
        }
        for row in old {
            // A failed scan is distinct from a confirmed disconnect.
            let failed = if row.link() == Link::Mtp { scan.mtp_failed } else { scan.adb_failed };
            if failed
                && !self.devices.iter().any(|d| d.device.id() == row.device.id()) {
                self.devices.push(row);
                continue;
            }
            changed = true;
            self.note(msg::disconnected(row.name(&self.prefs)), false);
            if let Some(mount) = row.mounted {
                tokio::spawn(async move { let _ = mount.unmount().await; });
            }
        }
        if !changed && (self.current().is_some() || self.devices.is_empty()) { return; }
        if self.current().map(|row| row.generation) != old_selected {
            if let Some(job) = &self.job {
                if let Some(cancel) = &job.cancel { cancel.cancel(); }
            }
            self.close_file_dialog();
            self.selected = None;
            self.reset_android();
        }
        if let Some(id) = new_connection.filter(|_| self.job.is_none()) {
            self.select(id);
            if matches!(self.screen, Screen::Usb(Link::Mtp)) && self.current().is_some_and(|r| r.link() == Link::Usb) {
                self.change_link(true);
            }
            if matches!(self.screen, Screen::Add | Screen::Usb(_) | Screen::Wifi) { self.show(Screen::Devices); }
        }
        self.select_default();
        let ids: Vec<_> = self.devices.iter().filter(|r| r.device.state == State::Ready &&
            !r.probing && r.details.is_none() && r.error.is_none() &&
            (r.link() != Link::Mtp || self.prefs.auto_mount || Some(r.device.id()) == self.selected))
            .map(|r| r.device.id()).collect();
        for id in ids { self.inspect(&id); }
        self.update_menu();
    }

    pub(super) fn select_default(&mut self) {
        if self.current().is_some() || self.job.is_some() { return; }
        let preferred = self.devices.iter().min_by_key(|row| {
            (row.device.state != State::Ready, row.device.emulator(), Some(row.device.id()) != self.prefs.selected)
        });
        if let Some(row) = preferred { self.select(row.device.id()); }
    }

    pub(super) fn inspect(&mut self, id: &str) {
        let Some(row) = self.devices.iter_mut().find(|row| row.device.id() == id) else { return };
        if row.probing || row.device.state != State::Ready {
            return;
        }
        if row.details.is_some() && (row.link() == Link::Mtp || row.pending_mount || row.mounted.is_some()) {
            if let Some(disk) = row.disk(&self.prefs).cloned() {
                let generation = row.generation;
                self.refresh_capacity(generation, disk);
            }
            return;
        }
        row.probing = true;
        row.error = None;
        let generation = row.generation;
        let mut device = row.device.clone();
        device.link = row.link();
        self.bus.spawn(async move {
            let result = tokio::time::timeout(Duration::from_secs(30), device.inspect()).await
                .map_err(|_| msg::device_timeout().to_string())
                .and_then(|result| result.map_err(message));
            Event::Inspected(generation, result)
        });
    }

    pub(super) fn inspected(&mut self, generation: u64, result: Outcome<Details>) {
        let Some(row) = self.devices.iter_mut().find(|r| r.generation == generation) else { return };
        row.probing = false;
        let id = row.device.id();
        let first = row.details.is_none();
        let previous_disk = row.disk(&self.prefs).map(Remote::id);
        match result {
            Ok(details) => {
                row.details = Some(details);
                row.error = None;
                let selected = self.selected.as_deref() == Some(&id);
                let disk_changed = previous_disk != row.disk(&self.prefs).map(Remote::id);
                let auto_mount = self.prefs.auto_mount && !row.auto_tried && !self.quitting;
                row.auto_tried = true;
                if selected && (first || disk_changed) {
                    self.alias = row.name(&self.prefs).into();
                    self.reset_android();
                }
                if auto_mount { self.mount(&id, AfterMount::None); }
            }
            Err(error) => {
                row.error = Some(error.clone());
                self.note(error, true);
                if first && self.selected.as_deref() == Some(&id) { self.reset_android(); }
            }
        }
        self.update_menu();
    }

    pub(super) fn select(&mut self, id: String) {
        if self.selected.as_ref() == Some(&id) || self.job.is_some() { return; }
        if self.screen == Screen::Devices && self.current().is_some() { self.save_alias(); }
        let Some(row) = self.devices.iter().find(|r| r.device.id() == id) else { return };
        let need_details = row.details.is_none();
        self.alias = row.name(&self.prefs).into();
        self.selected = Some(id.clone());
        self.prefs.selected = Some(id.clone());
        self.close_file_dialog();
        self.reset_android();
        if need_details { self.inspect(&id); }
    }

    pub(super) fn change_link(&mut self, mtp: bool) {
        let Some(id) = self.selected.clone() else { return };
        let generation = self.next_id();
        let Some(row) = self.devices.iter_mut().find(|r| r.device.id() == id) else { return };
        if row.pending_mount || row.mounted.is_some() || self.job.is_some() || row.device.mtp_location.is_none() { return; }
        row.generation = generation;
        row.use_mtp = mtp;
        row.probing = false;
        row.details = None;
        row.error = None;
        self.reset_android();
        self.inspect(&id);
    }

    pub(super) fn save_alias(&mut self) {
        let Some(row) = self.current() else { return };
        let model = row.model().to_owned();
        let id = row.device.id();
        let name = self.alias.trim();
        if name.is_empty() || name == model {
            self.prefs.names.remove(&id);
            self.alias = model;
        } else {
            self.prefs.names.insert(id, name.to_string());
            self.alias = name.to_string();
        }
        self.update_menu();
    }

    pub(super) fn mount(&mut self, id: &str, open: AfterMount) {
        let Some(row) = self.devices.iter_mut().find(|row| row.device.id() == id) else { return };
        if row.pending_mount || self.quitting { return; }
        if let Some(mount) = &row.mounted {
            let path = mount.path.clone();
            self.after_mount(&path, open);
            return;
        }
        let Some(disk) = row.disk(&self.prefs).cloned() else { return };
        let generation = row.generation;
        let name = row.name(&self.prefs).to_string();
        row.pending_mount = true;
        self.update_menu();
        self.bus.spawn(async move {
            let result = Mount::start(&name, disk).await.map(Arc::new).map_err(message);
            Event::Mounted(generation, result, open)
        });
    }

    pub(super) fn mounted(&mut self, generation: u64, result: Outcome<Arc<Mount>>, open: AfterMount) {
        let Some(row) = self.devices.iter_mut().find(|r| r.generation == generation) else {
            if let Ok(mount) = result { tokio::spawn(async move { let _ = mount.unmount().await; }); }
            return;
        };
        row.pending_mount = false;
        match result {
            Ok(mount) => {
                let path = mount.path.clone();
                let id = row.device.id();
                let name = row.name(&self.prefs).to_string();
                row.mounted = Some(mount);
                self.note(msg::mounted_finder(name), false);
                if self.quitting { self.unmount(&id); } else { self.after_mount(&path, open); }
            }
            Err(error) => self.fail(error),
        }
        self.update_menu();
    }

    fn after_mount(&self, base: &Path, action: AfterMount) {
        match action {
            AfterMount::None => {}
            AfterMount::Open(path) => self.open(base.join(path), false, false),
            AfterMount::Preview(path) => self.open(base.join(path), true, false),
            AfterMount::Reveal(path) => self.open(base.join(path), false, true),
        }
    }

    pub(super) fn unmount(&mut self, id: &str) {
        let Some(row) = self.devices.iter_mut().find(|row| row.device.id() == id) else { return };
        if row.pending_mount { return; }
        let Some(mount) = row.mounted.clone() else { return };
        let generation = row.generation;
        row.pending_mount = true;
        self.update_menu();
        self.bus.spawn(async move { Event::Unmounted(generation, mount.unmount().await.map_err(message)) });
    }

    pub(super) fn unmounted(&mut self, generation: u64, result: Outcome<()>) {
        let Some(row) = self.devices.iter_mut().find(|row| row.generation == generation) else { return };
        row.pending_mount = false;
        match result {
            Ok(_) => {
                row.mounted = None;
                let name = row.name(&self.prefs).to_owned();
                self.note(msg::ejected(name), false);
            }
            Err(error) => {
                self.quitting = false;
                menu::reveal(&self.bus.ctx);
                self.fail(error);
            }
        }
        self.update_menu();
    }

    pub(super) fn discover_wifi(&mut self) {
        let wifi = &mut self.wifi;
        if wifi.busy || wifi.scanning || wifi.last.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) { return; }
        let generation = wifi.generation;
        wifi.last = Some(Instant::now());
        wifi.scanning = true;
        self.bus.spawn(async move { Event::WifiServices(generation, wifi::services().await.map_err(message)) });
    }

    pub(super) fn found_services(&mut self, generation: u64, result: Outcome<Vec<Service>>) {
        if generation != self.wifi.generation { return; }
        self.wifi.scanning = false;
        match result {
            Err(error) => self.wifi.feedback = Some(Err(error)),
            Ok(services) => {
                self.wifi.devices = services;
                if self.wifi.busy || self.wifi.tab != WifiTab::Qr { return; }
                if let Some(qr) = &self.wifi.qr {
                    if let Some(service) = self.wifi.devices.iter().find(|s| s.pairing && s.name == qr.name) {
                        self.wifi.address = service.address.to_string();
                        self.wifi.code = qr.password.clone();
                        self.connect_wifi();
                    }
                }
            }
        }
    }

    pub(super) fn connect_wifi(&mut self) {
        let wifi = &mut self.wifi;
        if wifi.busy { return; }
        let pairing = wifi.tab != WifiTab::Address;
        let addr = match wifi::address(&wifi.address, pairing) {
            Ok(addr) => addr,
            Err(e) => { wifi.feedback = Some(Err(e.to_string())); return; }
        };
        if wifi.tab == WifiTab::Code && (wifi.code.len() != 6 || !wifi.code.bytes().all(|b| b.is_ascii_digit())) {
            wifi.feedback = Some(Err(msg::invalid_code().into()));
            return;
        }
        let code = std::mem::take(&mut wifi.code);
        let generation = wifi.generation;
        wifi.feedback = None;
        wifi.busy = true;
        self.bus.spawn(async move {
            let result = if pairing { wifi::pair(addr, &code).await } else { wifi::connect(addr).await };
            Event::WifiResult(generation, result.map_err(message))
        });
    }

    pub(super) fn disconnect_wifi(&mut self) {
        let Some(row) = self.current() else { return };
        if row.link() != Link::Wifi || row.pending_mount || row.mounted.is_some() || self.job.is_some() { return; }
        let serial = row.device.serial.clone();
        let generation = self.wifi.generation;
        self.wifi.busy = true;
        self.bus.spawn(async move { Event::WifiResult(generation, wifi::disconnect(&serial).await.map_err(message)) });
    }

    pub(super) fn wireless_result(&mut self, generation: u64, result: Outcome<WifiAction>) {
        if generation == self.wifi.generation {
            self.wifi.busy = false;
            self.wifi.feedback = Some(result.clone().map(WifiAction::message));
            if self.wifi.tab == WifiTab::Qr { self.wifi.qr = Some(QrSession::new()); }
        }
        match result {
            Ok(action) => {
                self.note(action.message(), false);
                self.scan();
                if generation == self.wifi.generation && self.screen == Screen::Wifi
                    && matches!(action, WifiAction::Connected(_)) {
                    self.show(Screen::Devices);
                }
            }
            Err(text) if self.screen == Screen::Wifi || generation != self.wifi.generation => self.note(text, true),
            Err(text) => self.fail(text),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(serial: &str, generation: u64, state: State) -> Row {
        Row::new(Device {
            serial: serial.into(), model: "Phone".into(), state, link: Link::Usb,
            mtp_location: None,
        }, generation)
    }

    #[tokio::test]
    async fn unplug_during_transfer_cancels_before_selecting_another_device() {
        let mut app = App::with_preferences(Context::default(), Preferences::default());
        let first = row("one", 10, State::Ready);
        let second = row("two", 11, State::Unauthorized);
        app.selected = Some(first.device.id());
        let remaining = second.device.clone();
        app.devices = vec![first, second];
        let cancel = CancellationToken::new();
        app.job = Some(Job {
            device: app.selected.clone(), label: msg::send, started: Instant::now(),
            cancel: Some(cancel.clone()), progress: None,
        });
        app.android.loading = true;
        let old_generation = app.android.generation;
        app.apply_scan(Scan { devices: vec![remaining.clone()], ..Scan::default() }, vec![]);
        assert!(cancel.is_cancelled());
        assert!(!app.android.loading);
        assert!(app.selected.is_none());
        app.loaded(Side::Android, old_generation, Ok(vec![Entry::folder("stale".into())]));
        assert!(app.android.entries.is_empty());
        app.finished(Err("Đã hủy".into()));
        assert_eq!(app.selected, Some(remaining.id()));
        assert!(app.disk().is_none());
        assert!(app.dialog.is_none());
    }

    #[tokio::test]
    async fn scan_error_or_mtp_toggle_does_not_detach_active_adb() {
        let mut app = App::with_preferences(Context::default(), Preferences::default());
        let mut phone = row("oppo", 7, State::Ready);
        phone.details = Some(Details { model: "OPPO".into(), version: "17".into(), disks: Vec::new() });
        app.selected = Some(phone.device.id());
        let mut with_mtp = phone.device.clone();
        with_mtp.mtp_location = Some(9);
        app.devices.push(phone);
        app.apply_scan(Scan { adb_failed: true, errors: vec!["Timeout".into()], ..Scan::default() }, vec![]);
        assert_eq!(app.current().unwrap().generation, 7);
        app.apply_scan(Scan { devices: vec![with_mtp], ..Scan::default() }, vec![]);
        let current = app.current().unwrap();
        assert_eq!(current.device.mtp_location, Some(9));
        assert_eq!(current.generation, 7);
        assert_eq!(current.model(), "OPPO");
    }
}
