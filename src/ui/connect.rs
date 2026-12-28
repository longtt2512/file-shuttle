use super::*;
use qrcode::{Color as Module, EcLevel, QrCode};

impl App {
    pub(super) fn add_device(&mut self, ui: &mut Ui, area: Rect) {
        let c = colors(ui);
        let body = if self.current().is_some() {
            self.heading(ui, area, msg::add_device(), "plus", Screen::Devices)
        } else {
            let header = rect(area, 22., 12., area.width()-44., 64.);
            icon(ui, "app", pos2(header.left()+27., header.center().y), 58., WHITE);
            text(ui, rect(header, 66., 8., header.width()-66., 24.), Align2::LEFT_CENTER, msg::connect_android(), bold(16.), c.ink);
            label(ui, rect(header, 66., 34., header.width()-66., 21.), msg::choose_link(), c.muted);
            rect(area, 22., 86., area.width()-44., area.height()-106.)
        };
        let choices = [
            ("cable.connector", "USB · MTP", msg::mtp_summary(), Screen::Usb(Link::Mtp)),
            ("terminal", "USB · ADB", msg::adb_summary(), Screen::Usb(Link::Usb)),
            ("wifi", "Wi-Fi", msg::wifi_summary(), Screen::Wifi),
        ];
        let h = ((body.height()-85.)/3.).clamp(67., 89.);
        for (index, (icon_name, title, desc, screen)) in choices.into_iter().enumerate() {
            let row = rect(body, 0., h*index as f32, body.width(), h);
            let response = ui.interact(row, ui.scope_id().with(index), Sense::click());
            if response.hovered() || response.has_focus() { ui.painter().rect_filled(row, 5, c.hover); }
            let center = pos2(row.left()+23., row.center().y);
            ui.painter().circle_filled(center, 17., Color32::from_rgb(28, 169, 52));
            icon(ui, icon_name, center, 21., WHITE);
            text(ui, rect(row, 55., h*0.5-22., row.width()-77., 21.), Align2::LEFT_CENTER, title, bold(14.), c.ink);
            label(ui, rect(row, 55., h*0.5+3., row.width()-80., 22.), desc, c.muted);
            icon(ui, "chevron.right", pos2(row.right()-11., row.center().y), 13., c.muted);
            rule(ui, row, h);
            if response.clicked() { self.show(screen); }
        }
        if let Some(err) = self.scan_errors.first() {
            let mut error = line(ui, rect(body, 0., h*3.+4., body.width(), 31.), "scan error");
            error.add(egui::Label::new(RichText::new(err).color(c.red).size(12.)).truncate()).on_hover_text(err);
        }
        let mut footer = line(ui, rect(body, 0., body.height()-29., body.width(), 29.), "connect buttons");
        if button(&mut footer, msg::browse_mac(), true).clicked() { self.show(Screen::Files); }
        footer.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if button(ui, msg::rescan(), !self.scanning).clicked() { self.refresh(); }
        });
    }

    pub(super) fn usb(&mut self, ui: &mut Ui, area: Rect, mode: Link) {
        let mtp = mode == Link::Mtp;
        let title = if mtp { msg::connect_mtp() } else { msg::connect_adb() };
        let body = self.heading(ui, area, title, "cable.connector", Screen::Add);
        let c = colors(ui);
        let steps = if mtp {
            [
                ("lock.open", msg::unlock(), msg::unlock_help()),
                ("folder", msg::choose_transfer(), msg::transfer_help()),
                ("internaldrive", msg::mount(), msg::mount_help()),
            ]
        } else {
            [
                ("gearshape", msg::developer_options(), msg::developer_help()),
                ("cable.connector", msg::usb_debugging(), msg::usb_debugging_help()),
                ("checkmark.shield", msg::authorize_android(), msg::authorize_help()),
            ]
        };
        let step_height = ((body.height() - 44.) / 3.).min(114.);
        for (i, (symbol, headline, help)) in steps.into_iter().enumerate() {
            let row = rect(body, 0., i as f32 * step_height, body.width(), step_height);
            icon(ui, symbol, pos2(row.left()+20., row.center().y-5.), 29., c.muted);
            let mut col = column(ui, rect(row, 55., 6., row.width()-63., row.height()-9.), ("step", i));
            col.label(strong(headline));
            col.label(RichText::new(help).color(c.muted));
            rule(ui, row, row.height());
        }
        let mut row = child(ui, rect(body, 0., body.height()-28., body.width(), 28.), "usb actions", Layout::right_to_left(Align::Center));
        if primary(&mut row, msg::find_devices(), !self.scanning).clicked() { self.refresh(); self.show(Screen::Devices); }
        if !mtp && link(&mut row, "Android Platform-Tools").clicked() {
            open::that_in_background("https://developer.android.com/tools/releases/platform-tools");
        }
    }

    pub(super) fn wireless(&mut self, ui: &mut Ui, area: Rect) {
        let c = colors(ui);
        let body = self.heading(ui, area, msg::connect_wifi(), "wifi", Screen::Add);
        let mut tabs = line(ui, rect(body, 0., 0., body.width(), 28.), "pair methods");
        let mut tab = self.wifi.tab;
        tabs.add_enabled_ui(!self.wifi.busy, |ui| {
            for (mode, title) in [(WifiTab::Qr, msg::qr_code()), (WifiTab::Code, msg::pairing_code()), (WifiTab::Address,msg::ip_address())] {
                let active = mode == tab;
                let title = RichText::new(title).color(if active { WHITE } else { c.ink });
                let button = egui::Button::new(title).min_size(vec2(96., 25.));
                let button = if active { button.fill(ACCENT).stroke(Stroke::NONE) } else { button };
                if ui.add(button).clicked() { tab = mode; }
            }
        });
        if tab != self.wifi.tab {
            self.wifi.tab = tab;
            self.wifi.address.clear();
            self.wifi.code.clear();
            self.wifi.feedback = None;
        }
        let content = rect(body, 0., 44., body.width(), body.height()-89.);
        let mut details = column(ui, content, "pair entry");
        let help = match tab {
            WifiTab::Qr => msg::qr_help(),
            WifiTab::Code => msg::code_help(),
            WifiTab::Address => msg::address_help(),
        };
        details.label(RichText::new(help).color(c.muted));
        details.add_space(8.);
        let mut submit = false;
        if tab == WifiTab::Qr {
            if let Some(qr) = &self.wifi.qr {
                let size = details.available_height().clamp(152., 214.);
                if let Some(tex) = qr_texture(ui.ctx(), qr) {
                    details.vertical_centered(|ui| {
                        let step = (size * ui.ctx().pixels_per_point() / tex.resolution_vec2().x).floor().max(1.);
                        ui.image((tex.id(), tex.resolution_vec2() * step / ui.ctx().pixels_per_point()));
                    });
                }
            }
        } else {
            let pairing = tab == WifiTab::Code;
            let found: Vec<_> = self.wifi.devices.iter().filter(|s| s.pairing == pairing)
                .map(|s| s.address.to_string()).collect();
            details.add_enabled_ui(!self.wifi.busy, |ui| {
                ui.label(strong(if pairing { msg::pair_address() } else { msg::connect_address() }));
                ui.horizontal(|ui| {
                    let response = ui.add(egui::TextEdit::singleline(&mut self.wifi.address).char_limit(94)
                        .desired_width(208.).hint_text(if pairing { "192.168.1.12:37125" } else { "192.168.1.12:5555" })
                        .margin(egui::Margin::symmetric(7,5)));
                    if !pairing { submit |= response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)); }
                    if !found.is_empty() {
                        egui::ComboBox::from_id_salt("nearby").selected_text(msg::discovered()).width(136.)
                            .show_ui(ui, |ui| {
                                for endpoint in &found {
                                    ui.selectable_value(&mut self.wifi.address, endpoint.clone(), endpoint);
                                }
                            });
                    }
                });
                if pairing {
                    ui.add_space(5.);
                    ui.label(strong(msg::pairing_code()));
                    let response = ui.add(egui::TextEdit::singleline(&mut self.wifi.code).char_limit(6).password(true)
                        .desired_width(119.).margin(egui::Margin::symmetric(7,5)));
                    submit |= response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                }
                ui.add_space(6.);
                submit |= primary(ui, if pairing { msg::pair() } else { msg::connect() }, !self.wifi.address.trim().is_empty()).clicked();
            });
        }
        if submit { self.connect_wifi(); }
        let mut bottom = line(ui, rect(body, 0., body.height()-42., body.width(), 42.), "wifi result");
        if self.wifi.busy {
            bottom.spinner();
            bottom.label(msg::connecting());
        } else if let Some(result) = &self.wifi.feedback {
            let (text, color) = match result { Ok(text) => (text, c.ink), Err(text) => (text, c.red) };
            bottom.add(egui::Label::new(RichText::new(text).size(12.).color(color)).wrap()).on_hover_text(text);
        } else if tab == WifiTab::Qr && link(&mut bottom, msg::new_qr()).clicked() {
            self.wifi.qr = Some(QrSession::new());
        }
    }
}

fn qr_texture(ctx: &Context, session: &QrSession) -> Option<egui::TextureHandle> {
    let id = egui::Id::unique(("pairing QR", &session.name));
    if let Some(tex) = ctx.data(|d| d.get_temp(id)) { return Some(tex); }
    let qr = QrCode::with_error_correction_level(session.data(), EcLevel::M).ok()?;
    let width = qr.width() + 8;
    let mut pixels = vec![255; width*width];
    for y in 0..qr.width() {
        for x in 0..qr.width() {
            if qr[(x,y)] == Module::Dark { pixels[(y+4)*width+x+4] = 0; }
        }
    }
    let image = egui::ColorImage::from_gray([width, width], &pixels);
    let texture = ctx.load_texture("pairing", image, egui::TextureOptions::NEAREST);
    ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
    Some(texture)
}
