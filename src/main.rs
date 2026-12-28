mod adb;
mod app;
mod device;
mod finder;
mod fs;
mod i18n;
mod mtp;
mod pane;
mod prefs;
mod preview;
mod remote;
mod transfer;
mod wifi;

#[cfg(test)]
mod tests;

#[tokio::main(worker_threads = 4)]
async fn main() -> eframe::Result {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("File Shuttle")
        .with_app_id("com.fileshuttle.app")
        .with_inner_size([824., 554.])
        .with_min_inner_size([746., 504.])
        .with_fullsize_content_view(true)
        .with_titlebar_shown(false)
        .with_title_shown(false);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/AppIcon.png")) {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions { viewport, centered: true, ..Default::default() };
    eframe::run_native("File Shuttle", options, Box::new(|cc| Ok(Box::new(app::App::new(cc.egui_ctx.clone())))))
}
