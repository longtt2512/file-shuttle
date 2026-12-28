mod connections;
mod files;
mod menu;
mod previews;
#[path = "ui/mod.rs"]
mod ui;

use crate::{
    i18n::{self as msg, Language},
    device::{self, Details, Device, Link, Scan, State}, finder::Mount, fs::{self, Entry},
    pane::{Navigation, Pane}, prefs::Preferences, preview, remote::Remote,
    transfer::{self, Batch, Edit, Progress, Side},
    wifi::{self, QrSession, Service, WifiAction},
};
use egui::{Context, ViewportCommand};
use previews::{Preview, PreviewMode};
use std::{
    collections::VecDeque, future::Future, path::{Path, PathBuf},
    sync::{mpsc, Arc}, time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

type Outcome<T> = Result<T, String>;

fn message(err: anyhow::Error) -> String { format!("{err:#}") }

#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Devices, Add, Usb(Link), Wifi, Files, Settings, Activity,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum WifiTab { #[default] Qr, Code, Address }

#[derive(Default)]
struct Wireless {
    tab: WifiTab,
    address: String,
    code: String,
    qr: Option<QrSession>,
    devices: Vec<Service>,
    scanning: bool,
    busy: bool,
    last: Option<Instant>,
    feedback: Option<Outcome<String>>,
    generation: u64,
}

struct Row {
    device: Device,
    details: Option<Details>,
    error: Option<String>,
    probing: bool,
    generation: u64,
    mounted: Option<Arc<Mount>>,
    pending_mount: bool,
    auto_tried: bool,
    use_mtp: bool,
}

impl Row {
    fn new(device: Device, generation: u64) -> Self {
        Self {
            device, details: None, error: None, probing: false, generation,
            mounted: None, pending_mount: false, auto_tried: false, use_mtp: false,
        }
    }

    fn link(&self) -> Link { if self.use_mtp { Link::Mtp } else { self.device.link } }

    fn model(&self) -> &str {
        self.details.as_ref().map(|d| d.model.as_str()).filter(|s| !s.is_empty())
            .unwrap_or(&self.device.model)
    }

    fn name<'a>(&'a self, prefs: &'a Preferences) -> &'a str {
        prefs.names.get(&self.device.id()).map_or(self.model(), String::as_str)
    }

    fn disk(&self, prefs: &Preferences) -> Option<&Remote> {
        let details = self.details.as_ref()?;
        let choice = prefs.storage.get(&self.device.id());
        details.disks.iter().find(|d| Some(&d.id()) == choice).or_else(|| details.disks.first())
    }

    fn state_label(&self) -> &'static str {
        if self.pending_mount {
            return if self.mounted.is_some() { msg::ejecting() } else { msg::mounting() };
        }
        if self.mounted.is_some() { return msg::mounted(); }
        if self.error.is_some() { return msg::needs_attention(); }
        match self.device.state {
            State::Offline => msg::offline(),
            State::Unauthorized => msg::unauthorized(),
            State::Ready if self.probing && self.details.is_none() => msg::connecting(),
            State::Ready => msg::connected(),
        }
    }
}

enum AfterMount { None, Open(PathBuf), Preview(PathBuf), Reveal(PathBuf) }

enum Event {
    Devices(Scan, Vec<u64>),
    Inspected(u64, Outcome<Details>),
    Mounted(u64, Outcome<Arc<Mount>>, AfterMount),
    Unmounted(u64, Outcome<()>),
    Directory(Side, u64, anyhow::Result<Vec<Entry>>),
    PreviewLoaded(u64, Outcome<preview::Loaded>),
    Progress(Progress),
    Finished(Outcome<String>),
    Capacity(u64, String, (u64, u64)),
    WifiServices(u64, Outcome<Vec<Service>>),
    WifiResult(u64, Outcome<WifiAction>),
    Menu(String),
    OpenError(String),
}

#[derive(Clone)]
struct Bus {
    tx: mpsc::Sender<Event>,
    ctx: Context,
}

impl Bus {
    fn send(&self, event: Event) {
        if self.tx.send(event).is_ok() { self.ctx.request_repaint(); }
    }

    fn spawn(&self, work: impl Future<Output = Event> + Send + 'static) {
        let bus = self.clone();
        tokio::spawn(async move { bus.send(work.await); });
    }
}

struct Job {
    device: Option<String>,
    label: fn() -> &'static str,
    cancel: Option<CancellationToken>,
    progress: Option<Progress>,
    started: Instant,
}

enum Dialog {
    Name { side: Side, old: Option<PathBuf>, value: String, focus: bool },
    Remove { side: Side, items: Vec<(PathBuf, bool)> },
    Error(String),
}

struct Note {
    time: String,
    message: String,
    error: bool,
}

pub struct App {
    bus: Bus,
    events: mpsc::Receiver<Event>,
    prefs: Preferences,
    saved: Preferences,
    screen: Screen,
    previous: Screen,
    devices: Vec<Row>,
    selected: Option<String>,
    alias: String,
    scanning: bool,
    scan_errors: Vec<String>,
    next_scan: Instant,
    generation: u64,
    mac: Pane,
    android: Pane,
    active: Side,
    preview: Option<Preview>,
    wifi: Wireless,
    dialog: Option<Dialog>,
    job: Option<Job>,
    notes: VecDeque<Note>,
    tray: Option<menu::Tray>,
    quitting: bool,
    device_size: egui::Vec2,
    browser_size: egui::Vec2,
}

impl App {
    pub fn new(ctx: Context) -> Self {
        let prefs = Preferences::load();
        prefs.language.activate();
        ui::setup(&ctx, prefs.appearance);
        let mut app = Self::with_preferences(ctx, prefs);
        match menu::Tray::new(app.bus.clone()) {
            Ok(tray) => app.tray = Some(tray),
            Err(err) => app.note(msg::menu_error(format_args!("{err:#}")), true),
        }
        app.update_menu();
        app.scan();
        app
    }

    fn with_preferences(ctx: Context, prefs: Preferences) -> Self {
        let (tx, events) = mpsc::channel();
        let bus = Bus { tx, ctx };
        // A recently disconnected Finder volume can block a filesystem probe.
        // Resolve the saved folder in the background when we first list it.
        let mac_path = if fs::within(Path::new("/"), &prefs.mac_path) {
            prefs.mac_path.clone()
        } else { fs::home() };
        Self {
            bus, events, saved: prefs.clone(), prefs,
            screen: Screen::Devices, previous: Screen::Devices,
            devices: Vec::new(), selected: None, alias: String::new(),
            scanning: false, scan_errors: Vec::new(), next_scan: Instant::now(), generation: 0,
            mac: Pane::new(Side::Mac, "/".into(), mac_path),
            android: Pane::new(Side::Android, PathBuf::new(), PathBuf::new()),
            active: Side::Mac, preview: None, wifi: Wireless::default(), dialog: None, job: None,
            notes: VecDeque::new(), tray: None, quitting: false,
            device_size: egui::vec2(824., 554.), browser_size: egui::vec2(1100., 690.),
        }
    }

    fn next_id(&mut self) -> u64 {
        self.generation += 1;
        self.generation
    }

    fn note(&mut self, message: String, error: bool) {
        let time = chrono::Local::now().format("%H:%M:%S").to_string();
        self.notes.push_front(Note { time, message, error });
        self.notes.truncate(150);
    }

    fn fail(&mut self, error: String) {
        self.preview = None;
        self.note(error.clone(), true);
        self.dialog = Some(Dialog::Error(error));
    }

    fn show(&mut self, screen: Screen) {
        if self.preview.take().is_some() { self.bus.ctx.request_repaint(); }
        if screen == self.screen { return; }
        if self.screen == Screen::Devices && self.current().is_some() { self.save_alias(); }
        if self.screen == Screen::Wifi {
            let generation = self.wifi.generation + 1;
            self.wifi = Wireless { generation, ..Default::default() };
        }
        let ctx = self.bus.ctx.clone();
        let viewport = ctx.input(|i| i.viewport().clone());
        if !viewport.fullscreen.unwrap_or(false) && !viewport.maximized.unwrap_or(false) {
            let size = viewport.inner_rect.map(|r| r.size());
            if self.screen == Screen::Files {
                if let Some(size) = size { self.browser_size = size; }
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(self.device_size));
            } else if screen == Screen::Files {
                if let Some(size) = size { self.device_size = size; }
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(self.browser_size));
            }
        }
        if !matches!(self.screen, Screen::Activity | Screen::Settings) { self.previous = self.screen; }
        self.screen = screen;
        self.dialog = None;
        if screen == Screen::Wifi { self.wifi.qr = Some(QrSession::new()); }
        if screen == Screen::Files {
            self.navigate(Side::Mac, Navigation::Reload);
            self.navigate(Side::Android, Navigation::Reload);
        }
        ctx.request_repaint();
    }

    fn persist(&mut self) {
        if self.saved != self.prefs {
            match self.prefs.save() {
                Ok(()) => self.saved.clone_from(&self.prefs),
                Err(err) => self.note(msg::save_error(format_args!("{err:#}")), true),
            }
        }
    }

    fn handle(&mut self, ev: Event) {
        match ev {
            Event::Devices(scan, ejected) => self.apply_scan(scan, ejected),
            Event::Inspected(generation, result) => self.inspected(generation, result),
            Event::Mounted(generation, result, open) => self.mounted(generation, result, open),
            Event::Unmounted(generation, result) => self.unmounted(generation, result),
            Event::Directory(side, generation, result) => self.loaded(side, generation, result),
            Event::PreviewLoaded(id, result) => self.preview_loaded(id, result),
            Event::Progress(progress) => {
                if let Some(job) = &mut self.job { job.progress = Some(progress); }
            }
            Event::Finished(result) => self.finished(result),
            Event::Capacity(generation, id, (total, free)) => {
                if let Some(disk) = self.devices.iter_mut().find(|r| r.generation == generation)
                    .and_then(|r| r.details.as_mut()).and_then(|details| details.disks.iter_mut().find(|d| d.id() == id))
                {
                    disk.free = free;
                    disk.total = total;
                }
            }
            Event::WifiServices(generation, result) => self.found_services(generation, result),
            Event::WifiResult(generation, result) => self.wireless_result(generation, result),
            Event::Menu(item) => self.menu_command(&item),
            Event::OpenError(err) => self.fail(err),
        }
    }

    fn request_quit(&mut self) {
        if self.job.is_some() {
            self.fail(msg::quit_busy().into());
            return;
        }
        self.preview = None;
        self.quitting = true;
        let ids: Vec<_> = self.devices.iter()
            .filter(|d| d.mounted.is_some() && !d.pending_mount).map(|d| d.device.id()).collect();
        for id in ids { self.unmount(&id); }
        self.bus.ctx.request_repaint();
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        while let Ok(event) = self.events.try_recv() { self.handle(event); }
        if self.quitting && self.devices.iter().all(|d| d.mounted.is_none() && !d.pending_mount) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            if self.preview_expanded() {
                self.dismiss_preview();
            } else if self.prefs.quit_on_close || self.tray.is_none() {
                self.request_quit();
            } else {
                self.preview = None;
                menu::hide();
            }
        }
        if !self.quitting && Instant::now() >= self.next_scan && !self.scanning {
            self.persist();
            self.scan();
        }
        if self.screen == Screen::Wifi { self.discover_wifi(); }
        ctx.request_repaint_after(if self.screen == Screen::Wifi {
            Duration::from_millis(800)
        } else { Duration::from_secs(3) });
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) { self.render(ui, frame); }

    fn on_exit(&mut self) {
        self.preview = None;
        self.persist();
        self.tray.take();
        self.devices.clear();
    }
}
