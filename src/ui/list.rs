use super::*;
use super::browser::{primary_button, Action, Drag, FileAccess};
use crate::{pane::Column, preview::Kind};
use egui::{DragAndDrop, Vec2};

const HEIGHT: f32 = 27.;
const HEADER: f32 = 26.;

// Split on a row boundary. At minimum window height keep four files reachable.
pub(super) fn split_preview(table: &mut Rect, pane_height: f32) -> Rect {
    let rows = ((table.height() - HEADER - pane_height * 0.49) / HEIGHT).round().max(4.);
    let split = (table.top() + HEADER + rows * HEIGHT).min(table.bottom());
    let preview = Rect::from_min_max(pos2(table.left(), split), table.max);
    table.max.y = split;
    preview
}

fn symbol(entry: &Entry, fallback: Color32) -> (&'static str, Color32) {
    if entry.is_dir { return ("mac-folder", WHITE); }
    if entry.is_link { return ("link", fallback); }
    let ext = Path::new(&entry.name).extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
    match ext.as_str() {
        "zip" | "rar" | "tar" | "gz" | "7z" | "xz" | "bz2" => ("doc.zipper", Color32::from_rgb(210, 151, 42)),
        "xls" | "xlsx" | "csv" | "numbers" => ("tablecells.fill", Color32::from_rgb(45, 160, 83)),
        "apk" | "aab" => ("shippingbox.fill", Color32::from_rgb(62, 167, 61)),
        "rs" | "html" | "py" | "js" | "java" | "sh" | "xml" | "swift" | "ts" | "json" => ("chevron.left.forwardslash.chevron.right", fallback),
        "dmg" | "iso" => ("externaldrive", fallback),
        _ => match Kind::from_extension(&ext) {
            Kind::Image => ("photo.fill", Color32::from_rgb(42, 163, 117)),
            Kind::Video => ("film.fill", Color32::from_rgb(152, 104, 202)),
            Kind::Audio => ("music.note", Color32::from_rgb(237, 81, 117)),
            Kind::Pdf => ("doc.richtext.fill", Color32::from_rgb(220, 66, 64)),
            Kind::Document => ("doc.text.fill", Color32::from_rgb(36, 128, 213)),
            Kind::Text | Kind::Unknown => ("doc.text", fallback),
        }
    }
}

fn cells(row: Rect) -> [Rect; 3] {
    let date_width = if row.width() >= 475. { 123. } else { 85. };
    let size_width = if row.width() >= 410. { 87. } else { 74. };
    let name_width = row.width() - date_width - size_width - 12.;
    [
        rect(row, 9., 0., name_width-14., row.height()),
        rect(row, name_width, 0., size_width-7., row.height()),
        rect(row, name_width+size_width, 0., date_width-1., row.height()),
    ]
}

impl Pane {
    pub(super) fn header(&mut self, ui: &mut Ui, area: Rect, title: &str, active: bool, hidden: bool) -> Option<Action> {
        let c = colors(ui);
        let mac = self.side == Side::Mac;
        let center = pos2(area.left()+24., area.center().y);
        if mac { icon(ui, "laptopcomputer", center, 24., c.ink); }
        else { icon(ui, "drive", center, 29., WHITE); }
        let search_width = (area.width()*0.36).clamp(128., 225.);
        let slot = rect(area, 45., 0., area.width()-search_width-96., area.height());
        text(ui, slot, Align2::LEFT_CENTER, title, bold(14.), c.ink);
        ui.interact(slot, ui.scope_id().with("device title"), Sense::hover()).on_hover_text(title);
        let mut controls = line(ui, rect(area, area.width()-search_width-44., 0., search_width+34., area.height()), "search");
        let find = rect(area,area.width()-search_width-44., 9., search_width, 27.);
        box_fill(ui.painter(), find, 7, c.field, c.rule);
        icon(ui, "magnifyingglass", pos2(find.left()+14., find.center().y), 14., c.muted);
        let mut search = line(ui, rect(find, 24., 0., find.width()-47., find.height()), "search text");
        let response = search.add(egui::TextEdit::singleline(&mut self.query)
            .frame(egui::Frame::NONE).hint_text(msg::search()).desired_width(search.available_width()));
        if self.request_search {
            self.request_search = false;
            response.request_focus();
        }
        let mut changed = response.changed();
        if response.has_focus() {
            ui.painter().rect_stroke(find, 7, Stroke::new(1.5, c.link), egui::StrokeKind::Outside);
        }
        if !self.query.is_empty() {
            let clear = Rect::from_center_size(pos2(find.right()-13., find.center().y), Vec2::splat(20.));
            icon(ui, "xmark.circle.fill", clear.center(), 14., c.muted);
            if ui.interact(clear, ui.scope_id().with("clear"), Sense::click()).on_hover_text(msg::clear_search()).clicked()
                || response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.query.clear();
                changed = true;
            }
        }
        if changed {
            self.filter(hidden);
        }
        controls.add_space(search_width+6.);
        let refresh = icon_button(&mut controls, "arrow.clockwise", msg::refresh_folder(), !self.loading && !self.path.as_os_str().is_empty());
        ui.painter().hline(area.x_range(), area.bottom(), Stroke::new(if active {1.5} else {1.}, if active {c.link} else {c.rule}));
        refresh.clicked().then_some(Action::Go(Navigation::Reload))
    }

    pub(super) fn path_bar(&self, ui: &mut Ui, area: Rect) -> Option<Action> {
        let mut action = None;
        let mut buttons = line(ui, area.shrink2(vec2(5., 0.)), "navigation");
        buttons.spacing_mut().item_spacing.x = 2.;
        for (symbol, desc, enabled, nav) in [
            ("chevron.left", msg::back(), !self.back.is_empty(), Navigation::Back),
            ("chevron.right", msg::forward(), !self.forward.is_empty(), Navigation::Forward),
            ("arrow.up", msg::up(), self.path != self.root, Navigation::Up),
        ] {
            if icon_button(&mut buttons, symbol, desc, enabled).clicked() { action = Some(Action::Go(nav)); }
        }
        let path = self.path.to_string_lossy();
        let title = if self.path == self.root {
            if self.side == Side::Mac { "Macintosh HD" } else { msg::storage() }
        } else {
            self.path.file_name().and_then(|s| s.to_str()).unwrap_or(&path)
        };
        let mut dest = line(ui, rect(area, 91., 0., area.width()-135., area.height()), "location");
        let mut choice = None;
        let parents = self.path.ancestors().take_while(|p| p.starts_with(&self.root));
        egui::ComboBox::from_id_salt("locations").width(dest.available_width()).height((ui.ctx().content_rect().height()-190.).min(465.)).selected_text(title)
            .show_ui(&mut dest, |ui| {
                ui.set_max_width(420.);
                for (label, path, icon) in self.quick_links() {
                    if menu_item(ui, icon, label, true) { choice = Some(path); }
                }
                ui.separator();
                for path in parents {
                    if menu_item(ui, "folder", &path.to_string_lossy(), path != self.path) { choice = Some(path.into()); }
                }
                ui.separator();
                if menu_item(ui, "doc.on.doc", msg::copy_path(), true) { ui.ctx().copy_text(path.to_string()); }
            }).response.on_hover_text(&*path);
        if let Some(path) = choice { action = Some(Action::Go(Navigation::Open(path))); }
        let mut finder = line(ui, rect(area, area.width()-34., 0., 27., area.height()), "finder");
        if icon_button(&mut finder, "folder", msg::folder_in_finder(), self.ready()).clicked() {
            action = Some(Action::Finder);
        }
        rule(ui, area, area.height());
        action
    }

    pub(super) fn table(&mut self, ui: &mut Ui, area: Rect, access: FileAccess, quick_drag: Option<egui::Pos2>) -> Option<Action> {
        let c = colors(ui);
        let header = rect(area, 0., 0., area.width(), HEADER);
        let head_cells = cells(header);
        for (i, (field, name)) in [(Column::Name, msg::name()), (Column::Size, msg::size()), (Column::Date, msg::modified())].into_iter().enumerate() {
            let slot = head_cells[i];
            let response = ui.interact(slot, ui.scope_id().with(("sort", i)), Sense::click());
            if response.clicked() { self.sort(field); }
            if response.hovered() { ui.painter().rect_filled(slot.shrink(1.), 4, c.hover); }
            if i > 0 { ui.painter().vline(slot.left()-3., slot.shrink(5.).y_range(), Stroke::new(1., c.border)); }
            let selected = self.column == field;
            let align = if i == 1 { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
            let text_rect = rect(slot, 4., 0., slot.width() - if selected { 20. } else { 8. }, slot.height());
            text(ui, text_rect, align, name, bold(11.5), if selected { c.ink } else { c.muted });
            if selected {
                icon(ui, if self.descending { "chevron.down" } else { "chevron.up" },
                    pos2(slot.right()-8., slot.center().y), 10., c.muted);
            }
        }
        let content = rect(area, 0., header.height(), area.width(), area.height()-header.height());
        ui.painter().rect_filled(content, 0, c.field);
        rule(ui, header, header.height());
        let mut body = column(ui, content, "files");
        body.spacing_mut().item_spacing.y = 0.;
        if self.error.is_some() || self.visible.is_empty() {
            return self.empty(&mut body, content, access.edit);
        }
        let mut action = None;
        let scroll = ScrollArea::vertical().id_salt("file-list").auto_shrink([false,false]).animated(false);
        let output = scroll.show_rows(&mut body, HEIGHT, self.visible.len(), |ui, rows| {
            // Apply the reveal against this frame's viewport, after the preview resized the list.
            if let Some(row) = self.scroll_to.take() {
                let offset = (row as f32 - rows.start as f32) * HEIGHT;
                let target = rect(ui.max_rect(), 0., offset, ui.available_width(), HEIGHT);
                ui.scroll_to_rect(target, None);
            }
            let quick_drag = quick_drag.filter(|p| access.send && p.x < content.right() - ui.spacing().scroll.bar_width);
            for row in rows {
                if let Some(next) = self.row(ui, row, access, quick_drag) { action = Some(next); }
            }
        });
        if output.content_size.y < content.height() {
            let rest = rect(content, 0., output.content_size.y, content.width(), content.height()-output.content_size.y);
            let empty = ui.interact(rest, ui.scope_id().with("empty-list"), Sense::click());
            if empty.clicked() { self.clear_selection(); }
            empty.context_menu(|ui| {
                if menu_item(ui, "folder.badge.plus", msg::new_folder(), access.edit) { action = Some(Action::NewFolder); }
                if menu_item(ui, "arrow.clockwise", msg::refresh(), true) { action = Some(Action::Go(Navigation::Reload)); }
            });
        }
        action
    }

    fn row(&mut self, ui: &mut Ui, row: usize, access: FileAccess, quick_drag: Option<egui::Pos2>) -> Option<Action> {
        let index = self.visible[row];
        let (slot, response) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::click_and_drag());
        let c = colors(ui);
        let mut action = None;
        let dragging = response.drag_started_by(egui::PointerButton::Primary)
            || quick_drag.is_some_and(|p| response.interact_rect.contains(p) && p.y < slot.bottom());
        if response.clicked() {
            // A modifier may already have been released by the end of the frame.
            let modifiers = ui.input(|i| primary_button(i, false).map_or(i.modifiers, |(_, keys)| keys));
            self.select(index, modifiers.command, modifiers.shift);
            if access.preview {
                action = Some(Action::Inspect);
            }
        } else if (response.secondary_clicked() || dragging) && !self.selected.contains(&index) {
            self.select(index, false, false);
        }
        if dragging && access.send {
            DragAndDrop::set_payload(ui.ctx(), Drag { from: self.side, paths: self.selected_paths() });
        }
        let selected = self.selected.contains(&index);
        let fill = if selected { ACCENT } else if row % 2 == 1 { c.alternate } else { c.field };
        ui.painter().rect_filled(slot.shrink2(vec2(4., 0.)), 4, fill);
        if response.hovered() && !selected { ui.painter().rect_filled(slot.shrink2(vec2(4., 0.)), 4, c.hover); }
        let entry = &self.entries[index];
        let [name, size, date] = cells(slot);
        let (symbol, tint) = symbol(entry, c.muted);
        let secondary = if selected { WHITE } else { c.muted };
        let foreground = if selected { WHITE } else { c.ink };
        icon(ui, symbol, pos2(name.left()+11., name.center().y), if entry.is_dir { 21. } else { 16. },
            if selected { WHITE } else { tint });
        label(ui, rect(name, 28., 0., name.width()-28., HEIGHT), &entry.name, foreground);
        text(ui, size.shrink2(vec2(4.,0.)), Align2::RIGHT_CENTER, &entry.size_text(), FontId::proportional(11.5), secondary);
        let modified = entry.date();
        let display = if date.width() < 100. { modified.split(' ').next().unwrap_or("—") } else { &modified };
        small(ui, date.shrink2(vec2(4.,0.)), display, secondary);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ListBoxOption, true, &entry.name));
        if response.double_clicked() && self.ready() {
            action = Some(Action::Open(self.path.join(&entry.name), entry.is_dir, false));
        }
        response.context_menu(|ui| {
            let path = self.path.join(&entry.name);
            let single = self.selected.len() == 1;
            if menu_item(ui, "arrow.up.forward.app", msg::open(), single) { action = Some(Action::Open(path.clone(), entry.is_dir, false)); }
            if !entry.is_dir && !entry.is_link && menu_item(ui, "eye", msg::preview(), access.preview) {
                action = Some(Action::Preview);
            }
            if !entry.is_dir && menu_item(ui, "rectangle.on.rectangle", msg::quick_look(), single) {
                action = Some(Action::Open(path.clone(), false, true));
            }
            if menu_item(ui, "magnifyingglass", msg::finder(), single) {
                action = Some(Action::Reveal(path.clone()));
            }
            if menu_item(ui, "doc.on.doc", msg::copy_path(), single) { ui.ctx().copy_text(path.display().to_string()); }
            ui.separator();
            let direction = if self.side == Side::Mac { "arrow.right" } else { "arrow.left" };
            if menu_item(ui, direction, self.side.send_label(), access.send) { action = Some(Action::Send); }
            if menu_item(ui, "folder.badge.plus", msg::new_folder(), access.edit) { action = Some(Action::NewFolder); }
            if menu_item(ui, "pencil", msg::rename_menu(), access.edit && single) { action = Some(Action::Rename); }
            ui.separator();
            let title = if self.side == Side::Mac { msg::trash_menu() } else { msg::delete_menu() };
            if menu_item(ui, "trash", title, access.edit) { action = Some(Action::Remove); }
        });
        if !response.dragged() {
            response.on_hover_text(format!("{}\n{}  ·  {}", entry.name, entry.size_text(), modified));
        }
        action
    }

    fn empty(&self, ui: &mut Ui, slot: Rect, enabled: bool) -> Option<Action> {
        let c = colors(ui);
        let mut action = None;
        ui.add_space((slot.height()*0.5-62.).max(8.));
        ui.spacing_mut().item_spacing.y = 6.;
        ui.vertical_centered(|ui| {
            if self.loading {
                ui.spinner();
                ui.label(RichText::new(msg::reading()).color(c.muted));
            } else if let Some(error) = &self.error {
                ui.set_max_width((slot.width()-36.).max(1.));
                ui.label(RichText::new(msg::cannot_open_folder()).font(bold(13.)).color(c.red));
                ui.add(egui::Label::new(RichText::new(error).color(c.muted)).truncate()).on_hover_text(error);
                if button(ui, msg::retry(), true).clicked() { action = Some(Action::Go(Navigation::Reload)); }
                if self.path != self.root && link(ui, msg::go_to_root()).clicked() {
                    action = Some(Action::Go(Navigation::Open(self.root.clone())));
                }
            } else {
                let search = !self.query.is_empty();
                let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(43.), Sense::hover());
                icon(ui, if search { "magnifyingglass" } else { "folder" }, icon_rect.center(), 36., c.muted);
                ui.label(strong(if search { msg::no_results() } else { msg::empty_folder() }));
                if !search && button(ui, msg::new_folder(), enabled).clicked() { action = Some(Action::NewFolder); }
            }
        });
        action
    }

    pub(super) fn footer(&self, ui: &mut Ui, area: Rect, hidden: bool) -> bool {
        let c = colors(ui);
        rule(ui, area, 0.);
        let content = area.shrink2(vec2(10.,0.));
        let mut row = child(ui, content, "list footer", Layout::right_to_left(Align::Center));
        let tooltip = if hidden { msg::hide_hidden() } else { msg::show_hidden() };
        let toggle = icon_button(&mut row, if hidden { "eye" } else { "eye.slash" }, tooltip, true);
        let count = self.selection_label();
        small(ui, rect(content, 0., 0., content.width()-34., content.height()), &count, c.muted);
        toggle.clicked()
    }
}
