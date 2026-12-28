mod theme;
mod browser;
mod list;
mod connect;
mod devices;
mod viewer;

use super::*;
use crate::prefs::Appearance;
use egui::{pos2, vec2, Align, Align2, Color32, FontId, Layout, Rect, RichText, ScrollArea, Sense, Stroke, Ui};
use theme::*;

pub(super) use theme::setup;

impl App {
    pub(super) fn render(&mut self, ui: &mut Ui, frame: &eframe::Frame) {
        let c = colors(ui);
        let bounds = ui.max_rect();
        ui.painter().rect_filled(bounds, 0, c.canvas);
        let title = match self.screen {
            Screen::Devices => msg::devices(),
            Screen::Files => msg::files(),
            Screen::Add | Screen::Usb(_) | Screen::Wifi => msg::add_device(),
            Screen::Settings => msg::settings(),
            Screen::Activity => msg::activity(),
        };
        let bar = rect(bounds, 0., 0., bounds.width(), 36.);
        text(ui, bar, Align2::CENTER_CENTER, title, bold(13.), c.ink);
        rule(ui, bar, bar.height());
        let drag = ui.interact(bar, ui.scope_id().with("titlebar"), Sense::click_and_drag());
        if drag.drag_started() { ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag); }
        if drag.double_clicked() {
            let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        }
        let body = rect(bounds, 0., 37., bounds.width(), bounds.height() - 37.);
        self.body(ui, body, frame);
        self.dialogs(ui.ctx());
    }

    fn body(&mut self, ui: &mut Ui, area: Rect, frame: &eframe::Frame) {
        if self.screen == Screen::Files {
            let inline = self.browser(ui, area);
            self.viewer(ui, inline, frame);
        } else {
            let bottom = if self.job.is_some() { 51. } else { 0. };
            self.devices(ui, rect(area, 0., 0., area.width(), area.height()-bottom));
            if bottom > 0. {
                self.status(ui, rect(area, 0., area.height()-bottom, area.width(), bottom));
            }
        }
    }
}

impl App {
    fn dialogs(&mut self, ctx: &Context) {
        let Some(mut dialog) = self.dialog.take() else { return };
        let mut accept = false;
        let mut cancel = false;
        let frame = egui::Frame::window(&ctx.global_style()).inner_margin(20);
        let modal = egui::Modal::new(egui::Id::unique("file sheet")).frame(frame).show(ctx, |ui| {
            ui.set_width(390.);
            let c = colors(ui);
            match &mut dialog {
                Dialog::Error(error) => {
                    ui.heading(msg::cannot_complete());
                    ui.add_space(4.);
                    ScrollArea::vertical().max_height(230.).show(ui, |ui| {
                        ui.add(egui::Label::new(&*error).selectable(true).wrap());
                    });
                    ui.add_space(6.);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        cancel = primary(ui, msg::close(), true).clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if button(ui, msg::copy_error(), true).clicked() { ui.ctx().copy_text(error.clone()); }
                    });
                }
                Dialog::Name { side, old, value, focus } => {
                    ui.heading(if old.is_some() { msg::rename() } else { msg::new_folder() });
                    let pane = self.pane(*side);
                    ui.add(egui::Label::new(RichText::new(pane.path.to_string_lossy()).size(12.).color(c.muted)).truncate());
                    ui.add_space(4.);
                    let mut edit = egui::TextEdit::singleline(value).hint_text(msg::enter_name())
                        .id_salt("filename").desired_width(f32::INFINITY)
                        .margin(egui::Margin::symmetric(7, 6)).show(ui);
                    let submit = !*focus && edit.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if *focus {
                        *focus = false;
                        edit.response.request_focus();
                        let n = old.as_ref().and_then(|p| p.file_stem()).and_then(|n| n.to_str())
                            .map_or(value.chars().count(), |name| name.chars().count());
                        edit.state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                            egui::text::CCursor::new(0), egui::text::CCursor::new(n))));
                        edit.state.store(ctx, edit.response.id);
                    }
                    let unchanged = old.as_ref().is_some_and(|p| p.file_name().is_some_and(|n| n == value.as_str()));
                    let proposed = fs::folded(value);
                    let existing = !unchanged && pane.entries.iter().any(|entry| fs::folded(&entry.name) == proposed);
                    let error = fs::validate_name(value).err();
                    let valid = !unchanged && !existing && error.is_none();
                    if !value.is_empty() && (error.is_some() || existing) {
                        let msg = error.map_or_else(|| msg::name_taken().into(), |err| err.to_string());
                        ui.colored_label(c.red, msg);
                    }
                    ui.add_space(6.);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let title = if old.is_some() { msg::rename() } else { msg::create() };
                        accept = primary(ui, title, valid).clicked() || (valid && submit);
                        cancel = button(ui, msg::cancel(), true).clicked();
                    });
                }
                Dialog::Remove { side, items } => {
                    let mac = *side == Side::Mac;
                    ui.heading(if mac { msg::confirm_trash() } else { msg::confirm_delete() });
                    let target = if mac { msg::mac() } else { self.current().map(|r| r.name(&self.prefs)).unwrap_or("Android") };
                    ui.label(msg::items_on(msg::items(items.len()), target));
                    ScrollArea::vertical().max_height(138.).show(ui, |ui| {
                        for (path, dir) in items.iter() {
                            ui.horizontal(|ui| {
                                let (slot, _) = ui.allocate_exact_size(vec2(18.,18.), Sense::hover());
                                icon(ui, if *dir { "folder" } else { "doc" }, slot.center(), 15., c.muted);
                                ui.add(egui::Label::new(fs::name(path).unwrap_or("")).truncate());
                            });
                        }
                    });
                    if !mac { ui.label(msg::delete_warning()); }
                    ui.add_space(8.);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let title = if mac { msg::trash() } else { msg::delete_permanently() };
                        accept = ui.add(egui::Button::new(RichText::new(title).color(WHITE))
                            .fill(Color32::from_rgb(198, 42, 38)).stroke(Stroke::NONE)).clicked();
                        cancel = button(ui, msg::cancel(), true).clicked();
                    });
                }
            }
        });
        if cancel || modal.should_close() { return; }
        if !accept {
            self.dialog = Some(dialog);
            return;
        }
        match dialog {
            Dialog::Name { side, old, value, .. } => {
                let new = self.pane(side).path.join(value);
                let edit = if let Some(old) = old { Edit::Rename(old, new) } else { Edit::NewFolder(new) };
                self.edit(side, edit);
            }
            Dialog::Remove { side, items } => self.edit(side, Edit::Remove(items)),
            Dialog::Error(_) => {}
        }
    }
}
