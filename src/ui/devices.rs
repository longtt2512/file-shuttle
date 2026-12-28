use super::*;

impl App {
    pub(super) fn devices(&mut self, ui: &mut Ui, area: Rect) {
        let c = colors(ui);
        let inset = area.shrink2(vec2(20., 19.));
        let width = (inset.width() * 0.30).clamp(210., 260.);
        let list = rect(inset, 0., 0., width, inset.height());
        let detail = rect(inset, width + 11., 0., inset.width() - width - 11., inset.height());
        self.sidebar(ui, list);
        box_fill(ui.painter(), detail, 7, c.panel, c.rule);
        let mut body = column(ui, detail.shrink(1.), "details");
        let inner = body.max_rect();
        match self.screen {
            Screen::Settings => self.settings(&mut body, inner),
            Screen::Activity => self.activity(&mut body, inner),
            Screen::Wifi => self.wireless(&mut body, inner),
            Screen::Usb(mode) => self.usb(&mut body, inner, mode),
            Screen::Add => self.add_device(&mut body, inner),
            _ if self.current().is_some() => self.info(&mut body, inner),
            _ if self.scanning && self.notes.is_empty() => {
                body.centered_and_justified(|ui| ui.spinner());
            }
            _ => self.add_device(&mut body, inner),
        }
    }

    fn sidebar(&mut self, ui: &mut Ui, area: Rect) {
        let c = colors(ui);
        box_fill(ui.painter(), area, 4, c.field, c.border);
        let list = rect(area, 1., 1., area.width() - 2., area.height() - 32.);
        let mut body = column(ui, list, "devices");
        body.spacing_mut().item_spacing.y = 0.;
        let mut pick = None;
        let mut open = false;
        ScrollArea::vertical().auto_shrink([false, false]).show(&mut body, |ui| {
            for row in &self.devices {
                let id = row.device.id();
                let selected = self.selected.as_ref() == Some(&id) && self.screen == Screen::Devices;
                let (slot, response) = ui.allocate_exact_size(vec2(ui.available_width(), 49.), Sense::click());
                let ink = if selected { WHITE } else { c.ink };
                if selected || response.hovered() {
                    ui.painter().rect_filled(slot, 0, if selected { ACCENT } else { c.hover });
                }
                icon(ui, "drive", pos2(slot.left() + 23., slot.center().y), 34., WHITE);
                text(ui, rect(slot, 45., 5., slot.width()-69., 19.), Align2::LEFT_CENTER,
                    row.name(&self.prefs), bold(13.), ink);
                let protocol = row.link().title();
                let w = if row.link() == Link::Wifi { 37. } else { 30. };
                let tag = rect(slot, 45., 26., w, 15.);
                ui.painter().rect_filled(tag, 3, if selected { WHITE } else { c.link });
                text(ui, tag, Align2::CENTER_CENTER, protocol, bold(10.), if selected { ACCENT } else { WHITE });
                small(ui, rect(slot, 50. + w, 24., slot.width()-w-70., 19.), row.state_label(),
                    if selected { WHITE } else { c.muted });
                let dot = if row.mounted.is_some() { GREEN }
                    else if row.error.is_some() || row.device.state == State::Unauthorized { Color32::from_rgb(245,163,29) }
                    else if row.device.state == State::Offline { c.muted }
                    else if selected { Color32::from_white_alpha(126) } else { c.border };
                ui.painter().circle_filled(pos2(slot.right()-14., slot.center().y), 4.4, dot);
                let row_name = row.name(&self.prefs);
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ListBoxOption, true, row_name));
                if response.clicked() && self.job.is_none() {
                    open = response.double_clicked() && row.disk(&self.prefs).is_some();
                    pick = Some(id);
                }
                response.on_hover_text(format!("{} · {}", row_name, row.device.serial));
            }
            if self.devices.is_empty() {
                ui.add_space(20.);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(if self.scanning { msg::scanning() } else { msg::no_devices() }).color(c.muted));
                });
            }
        });
        if let Some(id) = pick {
            self.select(id.clone());
            self.show(Screen::Devices);
            if open { self.mount(&id, AfterMount::Open(PathBuf::new())); }
        }
        let strip = rect(area, 1., area.height()-31., area.width()-2., 30.);
        ui.painter().rect_filled(strip, 2, c.canvas);
        rule(ui, strip, 0.);
        let mut tools = line(ui, strip.shrink2(vec2(3., 0.)), "device controls");
        tools.spacing_mut().item_spacing.x = 2.;
        if icon_button(&mut tools, "plus", msg::add_device(), self.job.is_none()).clicked() {
            self.show(Screen::Add);
        }
        let can_disconnect = self.current().is_some_and(|d| d.link() == Link::Wifi && !d.pending_mount && d.mounted.is_none())
            && !self.wifi.busy && self.job.is_none();
        if icon_button(&mut tools, "minus", msg::disconnect_hint(), can_disconnect).clicked() {
            self.disconnect_wifi();
        }
        if icon_button(&mut tools, "arrow.clockwise", msg::refresh_devices(), !self.scanning).clicked() { self.refresh(); }
        tools.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_button(ui, "gearshape", msg::settings(), true).clicked() { self.show(Screen::Settings); }
            if icon_button(ui, "clock.arrow.circlepath", msg::activity(), true).clicked() { self.show(Screen::Activity); }
            if icon_button(ui, "wifi", msg::connect_wifi(), self.job.is_none()).clicked() { self.show(Screen::Wifi); }
        });
    }

    fn info(&mut self, ui: &mut Ui, area: Rect) {
        let Some(row) = self.current() else { return };
        let c = colors(ui);
        let id = row.device.id();
        let serial = row.device.serial.clone();
        let link_type = row.link();
        let state = row.device.state;
        let state_label = row.state_label();
        let pending = row.pending_mount;
        let probing = row.probing;
        let mounted = row.mounted.is_some();
        let error = row.error.clone();
        let disk = self.disk().cloned();
        let storages = row.details.as_ref().map(|d| d.disks.clone()).unwrap_or_default();
        let version = row.details.as_ref().map(|d| d.version.clone()).unwrap_or_default();
        let switchable = row.device.link == Link::Usb && row.device.mtp_location.is_some();
        let inner = area.shrink2(vec2(23., 20.));
        let x = 116.;
        let width = inner.width() - x;
        let value = |y, h| rect(inner, x, y, width, h);
        let key = |ui: &Ui, y, name| {
            text(ui, rect(inner, 0., y, x-10., 26.), Align2::RIGHT_CENTER, name, FontId::proportional(13.), c.ink);
        };
        key(ui, 4., msg::device_name());
        let mut name = line(ui, value(4., 26.), "device name");
        let response = name.add(egui::TextEdit::singleline(&mut self.alias).id_salt(("alias", &id))
            .char_limit(48).margin(egui::Margin::symmetric(6, 4)).desired_width(width.min(271.) - 12.));
        if response.lost_focus() { self.save_alias(); }
        key(ui, 38., msg::serial_number());
        let mut field = line(ui, value(38.,26.), "serial");
        field.add(egui::Label::new(strong(serial.clone())).selectable(true).truncate()).on_hover_text(&serial);
        key(ui, 71., msg::drive());
        if let Some(storage) = disk.as_ref() {
            let mut row = line(ui, value(71., 26.), "storage");
            if storages.len() > 1 {
                let mut choice = storage.id();
                egui::ComboBox::from_id_salt("storage").selected_text(storage.label()).width(width.min(220.))
                    .show_ui(&mut row, |ui| {
                        for other in &storages {
                            ui.add_enabled_ui(!mounted && !pending && self.job.is_none(), |ui| {
                                ui.selectable_value(&mut choice, other.id(), other.label());
                            });
                        }
                    }).response.on_hover_text(msg::eject_first());
                if choice != storage.id() {
                    self.prefs.storage.insert(id.clone(), choice);
                    self.reset_android();
                }
            } else { row.label(storage.label()); }
            if !storage.writable { row.label(RichText::new(msg::read_only()).color(c.muted).size(12.)); }
            if storage.total > 0 {
                let used = storage.total.saturating_sub(storage.free);
                let track = rect(inner, x, 103., width.min(271.), 6.);
                ui.painter().rect_filled(track, 3, c.border);
                let length = track.width() * (used as f64 / storage.total as f64) as f32;
                let bar = rect(track, 0., 0., length, track.height());
                ui.painter().rect_filled(bar, 3, if storage.free < storage.total / 12 { c.red } else { GREEN });
                let detail = msg::storage_usage(fs::size_text(used), fs::size_text(storage.total),
                    fs::size_text(storage.free));
                small(ui, value(116., 18.), &detail, c.muted);
                ui.interact(value(100., 34.), ui.scope_id().with("storage info"), Sense::hover()).on_hover_text(detail);
            } else { small(ui, value(105., 22.), msg::no_capacity(), c.muted); }
        } else if probing { ui.place(value(71.,26.), egui::Spinner::new().size(16.)); }
        else { label(ui, value(71., 26.), msg::unavailable(), c.muted); }
        rule(ui, inner, 153.);
        key(ui, 170., msg::status());
        let mut state_ui = line(ui, value(170., 26.), "state");
        if pending || probing { state_ui.add(egui::Spinner::new().size(15.)); }
        state_ui.label(strong(state_label));
        let mut connection = match link_type {
            Link::Usb if serial.starts_with("emulator-") => msg::emulator().to_string(),
            Link::Usb => "USB · ADB".to_string(),
            Link::Mtp => "USB · MTP".to_string(),
            Link::Wifi => "Wi-Fi · ADB".to_string(),
        };
        if !version.is_empty() { connection.push_str(&format!(" · Android {version}")); }
        label(ui, value(195., 20.), &connection, c.ink);
        let mut extra = column(ui, value(229., (inner.height()-274.).max(63.)), "connection details");
        let hint = match state {
            State::Unauthorized => Some(msg::allow_debugging().to_string()),
            State::Offline => Some(msg::check_link().to_string()),
            State::Ready => error,
        };
        if let Some(hint) = hint {
            extra.add(egui::Label::new(RichText::new(hint.clone()).size(12.).color(c.red)).truncate()).on_hover_text(hint);
            if button(&mut extra, msg::retry(), !probing).clicked() { self.refresh(); }
        } else if disk.is_some() && extra.checkbox(&mut self.prefs.auto_mount, msg::auto_mount_info()).changed() {
            self.update_menu();
        }
        if switchable && !mounted && !pending && self.job.is_none() && !probing {
            let to_mtp = link_type != Link::Mtp;
            if link(&mut extra, if to_mtp { msg::switch_mtp() } else { msg::switch_adb() }).clicked() { self.change_link(to_mtp); }
        } else if link_type == Link::Wifi && !mounted && !self.wifi.busy && !pending && self.job.is_none()
            && link(&mut extra, msg::disconnect_wifi()).clicked() { self.disconnect_wifi(); }

        let footer = rect(inner, 0., inner.height()-30., inner.width(), 30.);
        let mut buttons = child(ui, footer, "actions", Layout::right_to_left(Align::Center));
        let available = disk.is_some() && !pending && self.job.is_none() && !self.quitting;
        if primary(&mut buttons, if mounted { msg::eject() } else { msg::mount() }, available).clicked() {
            if mounted { self.unmount(&id); } else { self.mount(&id, AfterMount::None); }
        }
        if button(&mut buttons, msg::finder(), available).on_hover_text(msg::open_in_finder()).clicked() {
            self.mount(&id, AfterMount::Open(PathBuf::new()));
        }
        buttons.with_layout(Layout::left_to_right(Align::Center), |ui| {
            if button(ui, msg::files(), true).clicked() { self.show(Screen::Files); }
        });
    }

    pub(super) fn heading(&mut self, ui: &mut Ui, area: Rect, title: &str, symbol: &str, back: Screen) -> Rect {
        let header = rect(area, 10., 0., area.width()-20., 47.);
        let mut controls = line(ui, header, "section header");
        if icon_button(&mut controls, "chevron.left", msg::back(), true).clicked() { self.show(back); }
        let (r, _) = controls.allocate_exact_size(vec2(24.,24.), Sense::hover());
        ui.painter().circle_filled(r.center(), 12., Color32::from_rgb(25,172,56));
        icon(ui, symbol, r.center(), 15., WHITE);
        controls.label(strong(title));
        rule(ui, area, 47.);
        rect(area, 20., 63., area.width()-40., area.height()-81.)
    }

    fn settings(&mut self, ui: &mut Ui, area: Rect) {
        let body = self.heading(ui, area, msg::settings(), "gearshape", self.previous);
        let mut content = column(ui, body, "settings");
        ScrollArea::vertical().auto_shrink([false, false]).show(&mut content, |ui| {
            self.settings_controls(ui);
        });
    }

    fn settings_controls(&mut self, ui: &mut Ui) {
        let mut language = self.prefs.language;
        ui.label(strong(msg::language()));
        ui.horizontal(|ui| {
            ui.radio_value(&mut language, Language::Vietnamese, "Tiếng Việt");
            ui.radio_value(&mut language, Language::English, "English");
        });
        self.change_language(language);
        ui.add_space(6.);
        ui.label(strong(msg::appearance()));
        ui.horizontal(|ui| {
            for (theme, title) in [(Appearance::System,msg::system()),(Appearance::Light,msg::light()),(Appearance::Dark,msg::dark())] {
                if ui.radio_value(&mut self.prefs.appearance, theme, title).changed() {
                    appearance(ui.ctx(), theme);
                }
            }
        });
        ui.add_space(7.);
        ui.separator();
        ui.label(strong(msg::devices_finder()));
        if ui.checkbox(&mut self.prefs.auto_mount, msg::auto_mount_settings()).changed() { self.update_menu(); }
        if ui.checkbox(&mut self.prefs.show_hidden, msg::hidden_settings()).changed() { self.set_hidden(self.prefs.show_hidden); }
        let mut keep = !self.prefs.quit_on_close;
        if ui.checkbox(&mut keep, msg::keep_running()).changed() { self.prefs.quit_on_close = !keep; }
        ui.add_space(7.);
        ui.separator();
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(54.,54.), Sense::hover());
            icon(ui, "app", r.center(), 54., WHITE);
            ui.vertical(|ui| {
                ui.label(strong(format!("File Shuttle {}", env!("CARGO_PKG_VERSION"))));
                if link(ui, msg::connection_guide()).clicked() {
                    open::that_in_background("https://developer.android.com/tools/adb#wireless");
                }
            });
        });
    }

    fn activity(&mut self, ui: &mut Ui, area: Rect) {
        let body = self.heading(ui, area, msg::activity(), "clock", self.previous);
        let c = colors(ui);
        let mut content = column(ui, body, "activity");
        if self.notes.is_empty() { content.label(msg::no_activity()); return; }
        ScrollArea::vertical().auto_shrink([false, false]).show(&mut content, |ui| {
            for note in &self.notes {
                ui.horizontal_top(|ui| {
                    ui.label(RichText::new(&note.time).size(12.).color(c.muted));
                    ui.add(egui::Label::new(RichText::new(&note.message).color(if note.error { c.red } else { c.ink })).wrap().selectable(true));
                });
                ui.separator();
            }
        });
    }
}
