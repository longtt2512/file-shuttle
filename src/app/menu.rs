use super::*;
use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;
use tray_icon::{
    menu::{accelerator::{Accelerator, Code, CMD_OR_CTRL}, CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu},
    Icon, TrayIcon, TrayIconBuilder,
};

pub(super) struct Tray {
    status: TrayIcon,
    main: Menu,
}

pub(super) fn hide() {
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm).hide(None);
    }
}

pub(super) fn reveal(ctx: &Context) {
    if let Some(mtm) = MainThreadMarker::new() {
        let app = NSApplication::sharedApplication(mtm);
        app.unhide(None);
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
    }
    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(ViewportCommand::Focus);
    ctx.request_repaint();
}

fn command(id: &str, title: &str, key: Code) -> MenuItem {
    MenuItem::with_id(id, title, true, Some(Accelerator::new(CMD_OR_CTRL, key)))
}

fn main_menu() -> anyhow::Result<Menu> {
    let app = Submenu::with_items("File Shuttle", true, &[
        &PredefinedMenuItem::about(Some(msg::about()), None),
        &PredefinedMenuItem::separator(),
        &command("settings", msg::settings_menu(), Code::Comma),
        &PredefinedMenuItem::separator(),
        &PredefinedMenuItem::hide(Some(msg::hide_app())),
        &PredefinedMenuItem::hide_others(Some(msg::hide_others())),
        &PredefinedMenuItem::show_all(Some(msg::show_all())),
        &PredefinedMenuItem::separator(),
        &command("quit", msg::quit(), Code::KeyQ),
    ])?;
    let device = Submenu::with_items(msg::devices(), true, &[
        &command("devices", msg::devices(), Code::Digit1),
        &command("files", msg::files(), Code::Digit2),
        &command("add", msg::add_device_menu(), Code::KeyN),
        &command("refresh", msg::refresh(), Code::KeyR),
        &PredefinedMenuItem::separator(),
        &PredefinedMenuItem::close_window(Some(msg::close_window())),
    ])?;
    let window = Submenu::with_items(msg::window(), true, &[
        &PredefinedMenuItem::minimize(Some(msg::minimize())),
        &PredefinedMenuItem::zoom(Some(msg::zoom())),
        &command("activity", msg::activity(), Code::KeyL),
    ])?;
    let menu = Menu::with_items(&[&app, &device, &window])?;
    menu.init_for_nsapp();
    Ok(menu)
}

impl Tray {
    pub(super) fn new(bus: Bus) -> anyhow::Result<Self> {
        let pixels = image::load_from_memory(include_bytes!("../../assets/Menu.png"))?.to_rgba8();
        let icon = Icon::from_rgba_with_scale(pixels.into_raw(), 40, 40, 2.0)?;
        let status = TrayIconBuilder::new()
            .with_icon_templated(icon).with_tooltip("File Shuttle")
            .with_menu(Box::new(Menu::new())).build()?;
        let main = main_menu()?;
        MenuEvent::set_event_handler(Some(Arc::new(move |event| {
            if matches!(event.id.0.as_str(), "devices" | "files" | "settings" | "activity" | "add" | "quit") ||
                event.id.0.starts_with("detail|") || event.id.0.starts_with("browse|") {
                reveal(&bus.ctx);
            }
            bus.send(Event::Menu(event.id.0));
        })));
        Ok(Self { status, main })
    }

    fn update(&self, rows: &[Row], prefs: &Preferences) -> anyhow::Result<()> {
        let menu = Menu::new();
        menu.append(&MenuItem::with_id("devices", msg::devices(), true, None))?;
        menu.append(&PredefinedMenuItem::separator())?;
        if rows.is_empty() {
            menu.append(&MenuItem::new(msg::no_devices(), false, None))?;
        }
        let icon = image::load_from_memory(include_bytes!("../../assets/Drive.png"))?
            .thumbnail(32, 32).to_rgba8();
        let icon = tray_icon::menu::Icon::from_rgba(icon.into_raw(), 32, 32)?;
        for row in rows {
            let id = row.device.id();
            let mounted = row.mounted.is_some();
            let available = row.details.is_some() && !row.pending_mount;
            let sub = Submenu::new(row.name(prefs), true);
            sub.set_icon(Some(icon.clone()));
            sub.append(&MenuItem::new(format!("{} · {}", row.link().title(), row.state_label()), false, None))?;
            sub.append(&PredefinedMenuItem::separator())?;
            let mount = if mounted { msg::eject() } else { msg::mount() };
            sub.append(&MenuItem::with_id(format!("mount|{id}"), mount, available, None))?;
            sub.append(&MenuItem::with_id(format!("finder|{id}"), msg::finder(), available, None))?;
            sub.append(&MenuItem::with_id(format!("browse|{id}"), msg::files(), available, None))?;
            sub.append(&MenuItem::with_id(format!("detail|{id}"), msg::device_info(), true, None))?;
            menu.append(&sub)?;
        }
        menu.append(&MenuItem::with_id("add", msg::add_device_menu(), true, None))?;
        menu.append(&PredefinedMenuItem::separator())?;
        menu.append(&MenuItem::with_id("activity", msg::activity(), true, None))?;
        let prefs_menu = Submenu::with_items(msg::settings(), true, &[
            &CheckMenuItem::with_id("auto", msg::auto_mount(), true, prefs.auto_mount, None),
            &CheckMenuItem::with_id("hidden", msg::show_hidden(), true, prefs.show_hidden, None),
            &MenuItem::with_id("settings", msg::all_settings(), true, None),
        ])?;
        menu.append(&prefs_menu)?;
        menu.append(&PredefinedMenuItem::separator())?;
        menu.append(&command("quit", msg::quit(), Code::KeyQ))?;
        self.status.set_menu(Some(Box::new(menu)));
        Ok(())
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        MenuEvent::set_event_handler(None);
    }
}

impl App {
    pub(super) fn change_language(&mut self, language: Language) {
        if self.prefs.language == language { return; }
        self.prefs.language = language;
        language.activate();
        if let Some(tray) = &mut self.tray {
            match main_menu() {
                Ok(menu) => tray.main = menu,
                Err(error) => self.note(msg::menu_error(error), true),
            }
        }
        self.update_menu();
        self.persist();
        self.bus.ctx.request_repaint();
    }

    pub(super) fn update_menu(&self) {
        if let Some(tray) = &self.tray {
            if let Err(error) = tray.update(&self.devices, &self.prefs) {
                eprintln!("Lỗi cập nhật thanh menu: {error}");
            }
        }
    }

    pub(super) fn menu_command(&mut self, command: &str) {
        let (action, id) = command.split_once('|').unwrap_or((command, ""));
        if action == "quit" { self.request_quit(); return; }
        if self.quitting || self.dialog.is_some() { return; }
        match action {
            "devices" => self.show(Screen::Devices),
            "settings" => self.show(Screen::Settings),
            "activity" => self.show(Screen::Activity),
            "add" => self.show(Screen::Add),
            "files" => self.show(Screen::Files),
            "refresh" => self.refresh(),
            "hidden" => self.set_hidden(!self.prefs.show_hidden),
            "auto" => { self.prefs.auto_mount = !self.prefs.auto_mount; self.update_menu(); }
            "mount" => {
                if self.devices.iter().any(|r| r.device.id() == id && r.mounted.is_some()) {
                    self.unmount(id);
                } else { self.mount(id, AfterMount::None); }
            }
            "finder" => self.mount(id, AfterMount::Open(PathBuf::new())),
            "detail" | "browse" if self.job.is_none() => {
                self.select(id.into());
                self.show(if action == "detail" { Screen::Devices } else { Screen::Files });
            }
            _ => {}
        }
    }
}
