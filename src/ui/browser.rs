use super::*;
use egui::{Key, Modifiers, Pos2, Vec2};

pub(super) fn primary_button(input: &egui::InputState, down: bool) -> Option<(Pos2, Modifiers)> {
    input.raw.events.iter().rev().find_map(|event| match event {
        egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers }
            if *pressed == down => Some((*pos, *modifiers)),
        _ => None,
    })
}

// egui skips drag_started when the first movement and release arrive together.
// Remember the press until normal drag handling takes over or the button goes up.
fn quick_drag_origin(ui: &Ui, interactive: bool) -> Option<Pos2> {
    let id = ui.scope_id().with("file press");
    if !interactive || egui::Popup::is_any_open(ui.ctx()) || ui.ctx().dragged_id().is_some()
        || ui.input(|i| i.key_pressed(Key::Escape) || !i.focused) {
        ui.data_mut(|data| data.remove::<Pos2>(id));
        return None;
    }
    if let Some((pos, _)) = ui.input(|i| primary_button(i, true)) {
        ui.data_mut(|data| data.insert_temp(id, pos));
    }
    if !ui.input(|i| i.pointer.primary_released()) { return None; }
    let origin = ui.data_mut(|data| data.remove_temp::<Pos2>(id));
    origin.filter(|_| ui.input(|i| !i.pointer.any_click() && !i.pointer.any_down()))
}

#[derive(Clone)]
pub(super) struct Drag {
    pub from: Side,
    pub paths: Vec<PathBuf>,
}

#[derive(Clone, Copy)]
pub(super) struct FileAccess {
    pub edit: bool,
    pub send: bool,
    pub preview: bool,
}

pub(super) enum Action {
    Go(Navigation),
    Open(PathBuf, bool, bool),
    Inspect,
    Preview,
    DismissPreview,
    Reveal(PathBuf),
    Send,
    Rename,
    Remove,
    NewFolder,
    Finder,
}

impl App {
    pub(super) fn browser(&mut self, ui: &mut Ui, area: Rect) -> Option<(Side, Rect)> {
        let c = colors(ui);
        let footer_h = if self.job.is_some() { 56. } else { 34. };
        let toolbar = rect(area, 0., 0., area.width(), 46.);
        self.file_toolbar(ui, toolbar);
        rule(ui, toolbar, toolbar.height());
        let main = rect(area, 0., toolbar.height()+1., area.width(), area.height()-toolbar.height()-footer_h-1.);
        let midpoint = main.center().x.round();
        let left = Rect::from_min_max(main.min, pos2(midpoint-0.5, main.bottom()));
        let right = Rect::from_min_max(pos2(midpoint+0.5, main.top()), main.max);
        ui.painter().vline(midpoint, main.y_range(), Stroke::new(1., c.border));
        let inline_side = self.inline_side();
        let mut inline = None;
        let interactive = self.dialog.is_none() && !self.preview_expanded();
        let quick_drag = quick_drag_origin(ui, interactive);
        for (side, slot) in [(Side::Mac, left), (Side::Android, right)] {
            if interactive && ui.input(|i| i.pointer.any_pressed()
                && quick_drag.or(i.pointer.interact_pos()).is_some_and(|p| slot.contains(p))) {
                self.active = side;
            }
            let connected = self.disk().is_some();
            let title = match side {
                Side::Mac => msg::mac().to_string(),
                Side::Android => self.current().map_or_else(|| "Android".into(), |r| r.name(&self.prefs).to_owned()),
            };
            let mut body = column(ui, slot, ("pane", side));
            let heading = rect(slot, 0., 0., slot.width(), 45.);
            let active = self.active == side;
            let hidden = self.prefs.show_hidden;
            let mut action = self.pane_mut(side).header(&mut body, heading, &title, active, hidden);
            let rest = rect(slot, 0., 45., slot.width(), slot.height()-45.);
            if side == Side::Android && !connected {
                self.unavailable(&mut body, rest);
                continue;
            }
            let path_bar = rect(rest, 0., 0., slot.width(), 35.);
            if let Some(next) = self.pane_mut(side).path_bar(&mut body, path_bar) { action = Some(next); }
            let mut table = rect(rest, 0., 35., slot.width(), rest.height()-35.-28.);
            if inline_side == Some(side) {
                let preview = list::split_preview(&mut table, slot.height());
                inline = Some((side, preview));
            }
            let access = self.file_access(side);
            if let Some(next) = self.pane_mut(side).table(&mut body, table, access, quick_drag) { action = Some(next); }
            let foot = rect(slot, 0., slot.height()-28., slot.width(), 28.);
            if self.pane_mut(side).footer(&mut body, foot, hidden) {
                self.set_hidden(!hidden);
            }
            if let Some(action) = action {
                self.active = side;
                self.file_action(side, action);
            }
        }
        if interactive && self.dialog.is_none() && !self.preview_expanded() && self.screen == Screen::Files {
            self.drop_zone(ui, left, right);
            self.file_keys(ui.ctx());
        }
        self.status(ui, rect(area, 0., area.height()-footer_h, area.width(), footer_h));
        inline
    }

    fn file_access(&self, side: Side) -> FileAccess {
        let ready = self.job.is_none() && !self.quitting && self.pane(side).ready();
        FileAccess {
            edit: ready && self.writable(side),
            send: ready && self.disk().is_some() && self.writable(side.other()) && self.pane(side.other()).ready(),
            preview: ready,
        }
    }

    fn file_toolbar(&mut self, ui: &mut Ui, area: Rect) {
        let selected = self.pane(self.active).selected.len();
        let access = self.file_access(self.active);
        let mut device = line(ui, rect(area, 10., 0., 113., area.height()), "back to devices");
        device.spacing_mut().item_spacing.x = 1.;
        let back = icon_button(&mut device, "chevron.left", msg::devices(), true);
        if device.add(egui::Button::new(msg::devices()).frame(false)).clicked() || back.clicked() {
            self.show(Screen::Devices);
        }
        let tools = rect(area, area.width()-178., 0., 169., area.height());
        let mut edit = child(ui, tools, "file tools", Layout::right_to_left(Align::Center));
        if icon_button(&mut edit, "trash", msg::delete_hint(), access.edit && selected > 0).clicked() {
            self.ask_remove(self.active);
        }
        if icon_button(&mut edit, "pencil", msg::rename_hint(), access.edit && selected == 1).clicked() {
            self.ask_name(self.active, true);
        }
        if icon_button(&mut edit, "folder.badge.plus", msg::new_folder_hint(), access.edit).clicked() {
            self.ask_name(self.active, false);
        }
        let pane = self.pane(self.active);
        let can_preview = access.preview && pane.selected.iter().any(|&index| {
            let entry = &pane.entries[index];
            !entry.is_dir && !entry.is_link
        });
        if icon_button(&mut edit, "eye", msg::preview_hint(), can_preview).clicked() {
            self.preview_selection(self.active);
        }
        if icon_button(&mut edit, "clock.arrow.circlepath", msg::activity(), true).clicked() { self.show(Screen::Activity); }
        let mut actions = line(ui, rect(area, area.width()*0.5-168., 0., 336., area.height()), "transfer directions");
        for (side, symbol) in [(Side::Android, "arrow.left"), (Side::Mac, "arrow.right")] {
            let on = self.file_access(side).send && !self.pane(side).selected.is_empty();
            let label = RichText::new(side.send_label()).color(if on { WHITE } else { colors(ui).ink });
            let mut btn = if let Some(icon) = texture(ui.ctx(), symbol) {
                let icon = egui::Image::from_texture((icon.id(), vec2(15.,15.))).tint(if on { WHITE } else { colors(ui).ink });
                egui::Button::image_and_text(icon, label)
            } else { egui::Button::new(label) };
            if on { btn = btn.fill(ACCENT).stroke(Stroke::NONE); }
            let response = actions.add_enabled(on, btn.min_size(vec2(157.,28.)));
            if response.on_hover_text(msg::copy_to(self.pane(side.other()).path.display())).clicked() {
                self.file_action(side, Action::Send);
            }
        }
    }

    fn file_action(&mut self, side: Side, action: Action) {
        match action {
            Action::Go(nav) => self.navigate(side, nav),
            Action::Open(path, dir, preview) => self.open_entry(side, path, dir, preview),
            Action::Inspect => self.inspect_selection(side),
            Action::Preview => self.preview_selection(side),
            Action::DismissPreview => self.dismiss_preview(),
            Action::Reveal(path) => {
                if side == Side::Mac {
                    self.open(path, false, true);
                } else if let (Some(id), Ok(relative)) = (self.selected.clone(), path.strip_prefix(&self.android.root)) {
                    self.mount(&id, AfterMount::Reveal(relative.to_owned()));
                }
            }
            Action::Send => self.transfer(side, self.pane(side).selected_paths()),
            Action::NewFolder => self.ask_name(side, false),
            Action::Rename => self.ask_name(side, true),
            Action::Remove => self.ask_remove(side),
            Action::Finder => {
                if side == Side::Mac { self.open(self.mac.path.clone(), false, false); }
                else if let Some(id) = self.selected.clone() {
                    if let Ok(path) = self.android.path.strip_prefix(&self.android.root) {
                        self.mount(&id, AfterMount::Open(path.to_owned()));
                    }
                }
            }
        }
    }

    fn file_keys(&mut self, ctx: &Context) {
        let side = self.active;
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            self.pane_mut(side).request_search = true;
            ctx.request_repaint();
            return;
        }
        if ctx.egui_wants_keyboard_input() || !self.pane(side).ready() || egui::Popup::is_any_open(ctx) { return; }
        let previewing = self.preview.as_ref().is_some_and(|p| p.side == side);
        let pane = self.pane_mut(side);
        let mut action = None;
        ctx.input_mut(|input| {
            let command = Modifiers::COMMAND;
            let none = Modifiers::NONE;
            if input.consume_key(command, Key::A) {
                pane.selected.extend(pane.visible.iter().copied());
            } else if input.consume_key(command | Modifiers::SHIFT, Key::N) {
                action = Some(Action::NewFolder);
            } else if input.consume_key(command, Key::ArrowUp) {
                action = Some(Action::Go(Navigation::Up));
            } else if input.consume_key(command, Key::OpenBracket) {
                action = Some(Action::Go(Navigation::Back));
            } else if input.consume_key(command, Key::CloseBracket) {
                action = Some(Action::Go(Navigation::Forward));
            } else if input.consume_key(command, Key::Backspace) || input.consume_key(none, Key::Delete) {
                action = Some(Action::Remove);
            } else if input.consume_key(none, Key::Enter) {
                action = Some(Action::Rename);
            } else if input.consume_key(command, Key::ArrowDown) || input.consume_key(command, Key::O) {
                if let Some(e) = pane.selection().next() {
                    action = Some(Action::Open(pane.path.join(&e.name), e.is_dir, false));
                }
            } else if viewer::preview_key(input) {
                if pane.selection().any(|e| !e.is_dir && !e.is_link) {
                    action = Some(Action::Preview);
                } else if let Some(e) = pane.selection().next() {
                    action = Some(Action::Open(pane.path.join(&e.name), e.is_dir, true));
                }
            } else if input.key_pressed(Key::ArrowDown) || input.key_pressed(Key::ArrowUp) {
                let down = input.key_pressed(Key::ArrowDown);
                let key = if down { Key::ArrowDown } else { Key::ArrowUp };
                pane.move_selection(down, input.consume_key(Modifiers::SHIFT, key));
                action = Some(Action::Inspect);
            } else if input.consume_key(none, Key::Escape) {
                if previewing {
                    action = Some(Action::DismissPreview);
                } else {
                    pane.clear_selection();
                }
            }
        });
        if let Some(action) = action { self.file_action(side, action); }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Period)) {
            self.set_hidden(!self.prefs.show_hidden);
        }
    }

    fn drop_zone(&mut self, ui: &mut Ui, left: Rect, right: Rect) {
        if self.job.is_some() { return; }
        let ctx = ui.ctx();
        let drag = egui::DragAndDrop::payload::<Drag>(ctx);
        let external = ctx.input(|i| !i.raw.hovered_files.is_empty() || !i.raw.dropped_files.is_empty());
        if !external && drag.is_none() { return; }
        let from = drag.as_ref().map_or(Side::Mac, |d| d.from);
        let (target, label) = match from {
            Side::Mac => (right, msg::drop_android()),
            Side::Android => (left, msg::drop_mac()),
        };
        if self.disk().is_none() || !self.writable(from.other()) || !self.pane(from.other()).ready() { return; }
        let release = ctx.input(|i| primary_button(i, false).map(|(pos, _)| pos));
        let pointer = release.or_else(|| ctx.input(|i| i.pointer.interact_pos()));
        let over = external || pointer.is_some_and(|p| target.contains(p));
        if over {
            let shade = Color32::from_rgba_unmultiplied(0, 116, 239, 29);
            box_fill(ui.painter(), target.shrink(3.), 8, shade, ACCENT);
            let chip = Rect::from_center_size(target.center(), vec2(210.,34.));
            ui.painter().rect_filled(chip, 8, ACCENT);
            text(ui, chip, Align2::CENTER_CENTER, label, bold(13.), WHITE);
        }
        if external {
            let files: Vec<_> = ctx.input(|i| i.raw.dropped_files.iter().map(|file| file.path().to_path_buf()).collect());
            if !files.is_empty() { self.transfer(Side::Mac, files); }
        } else if release.is_some() && over {
            if let Some(payload) = egui::DragAndDrop::take_payload::<Drag>(ctx) {
                self.transfer(payload.from, payload.paths.clone());
            }
        }
    }

    pub(super) fn status(&mut self, ui: &mut Ui, area: Rect) {
        let c = colors(ui);
        rule(ui, area, 0.);
        let body = area.shrink2(vec2(15.,3.));
        if let Some(job) = &self.job {
            let mut tools = child(ui, body, "job cancellation", Layout::right_to_left(Align::Center));
            if let Some(cancel) = &job.cancel {
                if button(&mut tools, msg::cancel(), !cancel.is_cancelled()).clicked() { cancel.cancel(); }
            }
            let width = area.width()-114.;
            if let Some(progress) = &job.progress {
                if job.cancel.as_ref().is_some_and(|c| c.is_cancelled()) {
                    label(ui, body, msg::cancelling(), c.ink);
                } else if progress.count == 0 {
                    label(ui, body, msg::calculating(), c.ink);
                } else {
                    let frac = if progress.total > 0 { progress.bytes as f32 / progress.total as f32 }
                        else { progress.index as f32 / progress.count as f32 };
                    let speed = (progress.bytes as f64 / job.started.elapsed().as_secs_f64().max(0.1)) as u64;
                    let status = format!("{}  ·  {}/{}  ·  {}", (job.label)(), progress.index, progress.count, progress.file);
                    label(ui, rect(body, 0., 2., width-300., 23.), &status, c.ink);
                    let info = format!("{} / {}  ·  {}/s  ·  {:.0}%", fs::size_text(progress.bytes), fs::size_text(progress.total),
                        fs::size_text(speed), frac*100.);
                    text(ui, rect(body, width-298., 2., 298., 23.), Align2::RIGHT_CENTER, &info, FontId::proportional(12.), c.muted);
                    let track = rect(body, 0., 31., width, 6.);
                    ui.painter().rect_filled(track, 3, c.border);
                    ui.painter().rect_filled(rect(track, 0., 0., width*frac.clamp(0.,1.), 6.), 3, ACCENT);
                }
            } else { label(ui, body, (job.label)(), c.ink); }
        } else if let Some(note) = self.notes.front() {
            let msg = format!("{}    {}", note.time, note.message);
            small(ui, body, &msg, if note.error { c.red } else { c.muted });
            ui.interact(body, ui.scope_id().with("status"), Sense::hover()).on_hover_text(&note.message);
        }
    }

    fn unavailable(&mut self, ui: &mut Ui, slot: Rect) {
        let c = colors(ui);
        ui.painter().rect_filled(slot, 0, c.field);
        let mut body = column(ui, slot.shrink(18.), "offline");
        body.add_space((slot.height()/2.-98.).max(10.));
        body.vertical_centered(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(60.), Sense::hover());
            icon(ui, "drive", r.center(), 60., WHITE);
            let status = self.current().map_or(msg::no_android(), |r| r.state_label());
            ui.label(strong(status));
            ui.label(RichText::new(msg::connect_prompt()).color(c.muted));
            if button(ui, msg::view_devices(), true).clicked() { self.show(Screen::Devices); }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event as InputEvent, PointerButton, RawInput};

    fn pointer(pos: Pos2, pressed: bool) -> InputEvent {
        InputEvent::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
    }

    #[tokio::test]
    async fn file_browser_switches_between_inline_expanded_and_multi_selection() {
        let ctx = Context::default();
        setup(&ctx, Appearance::Light);
        ctx.options_mut(|o| o.input_options.max_double_click_delay = 0.);
        let mut app = App::with_preferences(ctx.clone(), Preferences::default());
        app.screen = Screen::Files;
        let entries = ["a.txt", "b.txt"].map(|name| Entry {
            name: name.into(), is_dir: false, size: 1, modified: 0, is_link: false,
        });
        app.mac.finish(0, Ok(entries.into()), false);
        let frame = eframe::Frame::_new_kittest();
        let draw = |app: &mut App, events| {
            let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(746., 504.)));
            let input = RawInput { screen_rect, events, ..Default::default() };
            ctx.run_ui(input, |ui| app.render(ui, &frame)).drop_without_applying_deltas();
        };
        let key = |app: &mut App, key, modifiers| {
            let input = |pressed| InputEvent::Key { key, modifiers, pressed, physical_key: None, repeat: false };
            draw(app, vec![input(true), input(false)]);
            draw(app, vec![]);
        };
        let first = pos2(100., 203.);
        draw(&mut app, vec![]);
        draw(&mut app, vec![pointer(first, true), pointer(first, false)]);
        draw(&mut app, vec![]);
        assert_eq!(app.inline_side(), Some(Side::Mac));
        assert_eq!(app.mac.single_file().unwrap().name, "a.txt");
        key(&mut app, Key::Space, Modifiers::NONE);
        assert!(app.preview_expanded());
        key(&mut app, Key::ArrowRight, Modifiers::NONE);
        key(&mut app, Key::Escape, Modifiers::NONE);
        assert_eq!(app.inline_side(), Some(Side::Mac));
        assert_eq!(app.mac.single_file().unwrap().name, "b.txt");
        key(&mut app, Key::ArrowUp, Modifiers::SHIFT);
        assert!(app.preview.is_none());
        assert_eq!(app.mac.selected.len(), 2);
        key(&mut app, Key::Space, Modifiers::NONE);
        assert!(app.preview_expanded());
        key(&mut app, Key::Space, Modifiers::NONE);
        assert!(app.preview.is_none());
        assert_eq!(app.mac.selected.len(), 2);
    }

    #[test]
    fn preview_keeps_the_selected_row_reachable_for_fast_and_normal_drags() {
        let ctx = Context::default();
        setup(&ctx, Appearance::Light);
        let mut pane = Pane::new(Side::Mac, "/".into(), "/sample".into());
        let entries = (0..22).map(|i| Entry {
            name: format!("{i:02}.txt"), is_dir: false, size: 1, modified: 0, is_link: false,
        }).collect();
        pane.finish(0, Ok(entries), false);
        let access = FileAccess { edit: true, send: true, preview: true };
        let mut table = Rect::from_min_size(Pos2::ZERO, vec2(550., 464.));
        let draw = |pane: &mut Pane, area: Rect, events: Vec<InputEvent>| {
            let mut action = None;
            let mut payload = None;
            let input = RawInput { events, ..Default::default() };
            ctx.run_ui(input, |ui| {
                let origin = quick_drag_origin(ui, true);
                action = pane.table(ui, area, access, origin);
                payload = egui::DragAndDrop::payload::<Drag>(&ctx);
            }).drop_without_applying_deltas();
            (action, payload)
        };
        draw(&mut pane, table, vec![]);
        let near_bottom = pos2(100., 417.);
        let click = || vec![pointer(near_bottom, true), pointer(near_bottom, false)];
        let expected = [PathBuf::from("/sample/14.txt")];
        let (action, payload) = draw(&mut pane, table, click());
        assert!(matches!(action, Some(Action::Inspect)) && payload.is_none());
        assert_eq!(pane.selected_paths(), expected);
        let (double, _) = draw(&mut pane, table, click());
        assert!(matches!(double, Some(Action::Open(path, false, false)) if path == expected[0]));

        list::split_preview(&mut table, 572.);
        pane.reveal_selection();
        draw(&mut pane, table, vec![]);
        draw(&mut pane, table, vec![]);
        let source = pos2(100., table.bottom() - 13.);
        let target = pos2(700., 90.);
        let press = pointer(source, true);
        let motion = InputEvent::PointerMoved(target);
        let release = pointer(target, false);
        let (_, fast) = draw(&mut pane, table, vec![press.clone(), motion.clone(), release.clone()]);
        assert_eq!(fast.unwrap().paths, expected);
        draw(&mut pane, table, vec![press]);
        draw(&mut pane, table, vec![motion]);
        let (_, normal) = draw(&mut pane, table, vec![release]);
        assert_eq!(normal.unwrap().paths, expected);

        let toggle = |pressed| InputEvent::PointerButton {
            pos: pos2(100., 40.), button: PointerButton::Primary, pressed, modifiers: Modifiers::COMMAND,
        };
        draw(&mut pane, table, vec![toggle(true), toggle(false)]);
        assert_eq!(pane.selected.len(), 2);
        draw(&mut pane, table, vec![pointer(source, true)]);
        let (_, grouped) = draw(&mut pane, table, vec![InputEvent::PointerMoved(target), pointer(target, false)]);
        assert_eq!(grouped.unwrap().paths, [PathBuf::from("/sample/09.txt"), expected[0].clone()]);

        draw(&mut pane, table, vec![pointer(source, true)]);
        draw(&mut pane, table, vec![InputEvent::Key {
            key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE,
        }]);
        let (_, cancelled) = draw(&mut pane, table, vec![InputEvent::PointerMoved(target), pointer(target, false)]);
        assert!(cancelled.is_none());
    }
}
