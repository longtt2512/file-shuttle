use super::*;
use crate::preview::{Content, Kind, NativeView, TextSample, TEXT_LIMIT};
use egui::{Key, Modifiers};
use std::sync::atomic::Ordering;

enum ViewerAction {
    Expand,
    Close,
    Step(usize),
    Open,
    QuickLook,
    Retry,
}

// A held Space key must not repeatedly close and reopen the same preview.
pub(super) fn preview_key(input: &mut egui::InputState) -> bool {
    let pressed = input.events.iter().any(|event| {
        matches!(event,
            egui::Event::Key { key: Key::Space, pressed: true, repeat: false, modifiers, .. }
                if modifiers.is_none()
        )
    });
    input.consume_key(Modifiers::NONE, Key::Space) && pressed
}

impl App {
    pub(super) fn viewer(
        &mut self,
        ui: &mut Ui,
        inline: Option<(Side, Rect)>,
        frame: &eframe::Frame,
    ) {
        let Some(mut session) = self.preview.take() else {
            return;
        };
        let side = session.side;
        let pane = self.pane(side);
        // Search, deselection and secondary clicks can all change a selection
        // without requesting a new preview.
        if !matches!(session.mode, PreviewMode::Expanded)
            && !pane
                .single_file()
                .is_some_and(|file| file.name == session.entry.name)
        {
            ui.ctx().request_repaint();
            return;
        }
        let action = match session.mode {
            PreviewMode::Expanded => {
                let source = match side {
                    Side::Mac => msg::mac(),
                    Side::Android => self
                        .current()
                        .map_or("Android", |row| row.name(&self.prefs)),
                };
                session.expanded_view(ui, frame, source)
            }
            PreviewMode::Inline => {
                let obscured = self.dialog.is_some()
                    || egui::Popup::is_any_open(ui.ctx())
                    || egui::DragAndDrop::payload::<browser::Drag>(ui.ctx())
                        .is_some_and(|drag| drag.from != side)
                    || (side == Side::Android
                        && ui.input(|input| !input.raw.hovered_files.is_empty()));
                if let Some((_, area)) = inline.filter(|(s, _)| *s == side) {
                    session.inline_view(ui, area, frame, obscured)
                } else {
                    session.hide_native();
                    ui.ctx().request_repaint();
                    None
                }
            }
            PreviewMode::Pending(_) => None,
        };
        self.preview = Some(session);
        let Some(action) = action else { return };
        ui.ctx().request_repaint();
        match action {
            ViewerAction::Expand => self.preview_selection(side),
            ViewerAction::Close => self.dismiss_preview(),
            ViewerAction::Step(row) => self.step_preview(row),
            ViewerAction::Retry => self.reload_preview(),
            ViewerAction::Open | ViewerAction::QuickLook => {
                let quick = matches!(action, ViewerAction::QuickLook);
                if let Some(current) = self.preview.take() {
                    self.open_entry(side, current.path.clone(), false, quick);
                }
            }
        }
    }
}

impl Preview {
    fn hide_native(&self) {
        if let Some(native) = &self.native {
            native.hide();
        }
    }

    fn inline_view(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        frame: &eframe::Frame,
        obscured: bool,
    ) -> Option<ViewerAction> {
        let c = colors(ui);
        let header = rect(area, 0., 0., area.width(), 38.);
        let body = rect(area, 0., 39., area.width(), area.height() - 39.);
        rule(ui, header, 0.);
        rule(ui, header, header.height());
        let mut controls = child(
            ui,
            header.shrink2(vec2(9., 0.)),
            "inline controls",
            Layout::right_to_left(Align::Center),
        );
        if icon_button(&mut controls, "xmark", msg::close_preview(), true).clicked() {
            return Some(ViewerAction::Close);
        }
        let title = RichText::new(msg::expand_preview())
            .color(c.link)
            .font(bold(12.));
        let expand = if let Some(symbol) = texture(ui.ctx(), "arrow.up.left.and.arrow.down.right") {
            let image = egui::Image::from_texture((symbol.id(), vec2(14., 14.))).tint(c.link);
            egui::Button::image_and_text(image, title)
        } else {
            egui::Button::new(title)
        };
        let expand = controls
            .add(expand.frame(false))
            .on_hover_text(msg::preview_hint());
        if expand.clicked() {
            return Some(ViewerAction::Expand);
        }
        let size = self.entry.size_text();
        let width = expand.rect.left() - header.left() - 24.;
        let info = rect(header, 13., 0., width, header.height());
        let size_width = ui
            .painter()
            .layout_no_wrap(size.clone(), FontId::proportional(11.5), c.muted)
            .size()
            .x;
        let title_width = ui
            .painter()
            .layout_no_wrap(self.entry.name.clone(), bold(13.), c.ink)
            .size()
            .x;
        let name = rect(
            info,
            0.,
            0.,
            title_width.min(width - size_width - 10.),
            info.height(),
        );
        text(
            ui,
            name,
            Align2::LEFT_CENTER,
            &self.entry.name,
            bold(13.),
            c.ink,
        );
        small(
            ui,
            rect(info, name.width() + 9., 0., size_width + 1., info.height()),
            &size,
            c.muted,
        );
        ui.interact(info, ui.scope_id().with("inline filename"), Sense::hover())
            .on_hover_text(self.path.display().to_string());
        if body.height() < 1. || (obscured && matches!(self.content, Some(Ok(Content::Native(_)))))
        {
            self.hide_native();
            return None;
        }
        self.contents(ui, body, frame)
    }

    fn expanded_view(
        &mut self,
        ui: &Ui,
        frame: &eframe::Frame,
        source: &str,
    ) -> Option<ViewerAction> {
        let bounds = ui.ctx().content_rect();
        let size = vec2(
            (bounds.width() * 0.8).min(1120.),
            (bounds.height() * 0.83).min(880.),
        );
        let id = egui::Id::unique("expanded preview");
        let surface = egui::Frame::window(ui.style())
            .fill(colors(ui).canvas)
            .corner_radius(12)
            .inner_margin(0)
            .stroke(Stroke::NONE);
        let modal = egui::Modal::new(id)
            .area(egui::Modal::default_area(id).default_size(size))
            .backdrop_color(Color32::from_black_alpha(72))
            .frame(surface)
            .show(ui.ctx(), |ui| {
                let (area, _) = ui.allocate_exact_size(size, Sense::hover());
                if !ui.is_visible() {
                    self.hide_native();
                    return None;
                }
                let header = rect(area, 0., 0., area.width(), 45.);
                let center = rect(area, 0., 46., area.width(), area.height() - 84.);
                let footer = rect(area, 0., area.height() - 38., area.width(), 38.);
                let action = self
                    .toolbar(ui, header)
                    .or_else(|| self.contents(ui, center, frame));
                self.footer(ui, footer, source);
                action
            });
        if modal.should_close() {
            Some(ViewerAction::Close)
        } else {
            modal.inner
        }
    }

    fn toolbar(&self, ui: &mut Ui, area: Rect) -> Option<ViewerAction> {
        let (prev, next) = self.neighbors;
        let c = colors(ui);
        let mut action = ui.input_mut(|input| {
            if input.consume_key(Modifiers::NONE, Key::Escape) || preview_key(input) {
                Some(ViewerAction::Close)
            } else if input.consume_key(Modifiers::NONE, Key::ArrowLeft) {
                prev.map(ViewerAction::Step)
            } else if input.consume_key(Modifiers::NONE, Key::ArrowRight) {
                next.map(ViewerAction::Step)
            } else if input.consume_key(Modifiers::COMMAND, Key::O) {
                Some(ViewerAction::Open)
            } else {
                None
            }
        });
        let mut nav = line(
            ui,
            rect(area, 12., 0., 132., area.height()),
            "preview navigation",
        );
        if icon_button(
            &mut nav,
            "chevron.left",
            msg::previous_file(),
            prev.is_some(),
        )
        .clicked()
        {
            action = prev.map(ViewerAction::Step);
        }
        if icon_button(&mut nav, "chevron.right", msg::next_file(), next.is_some()).clicked() {
            action = next.map(ViewerAction::Step);
        }
        let title = area.shrink2(vec2(165., 0.));
        text(
            ui,
            title,
            Align2::CENTER_CENTER,
            &self.entry.name,
            bold(14.),
            c.ink,
        );
        ui.interact(
            title,
            ui.scope_id().with("preview filename"),
            Sense::hover(),
        )
        .on_hover_text(self.path.display().to_string());
        let mut controls = child(
            ui,
            rect(area, area.width() - 162., 0., 148., area.height()),
            "open file",
            Layout::right_to_left(Align::Center),
        );
        if icon_button(&mut controls, "xmark", msg::back_to_list(), true).clicked() {
            action = Some(ViewerAction::Close);
        }
        if button(&mut controls, msg::open(), true).clicked() {
            action = Some(ViewerAction::Open);
        }
        if icon_button(
            &mut controls,
            "rectangle.on.rectangle",
            msg::quick_look(),
            true,
        )
        .clicked()
        {
            action = Some(ViewerAction::QuickLook);
        }
        rule(ui, area, area.height());
        action
    }

    fn contents(&mut self, ui: &mut Ui, area: Rect, frame: &eframe::Frame) -> Option<ViewerAction> {
        let c = colors(ui);
        ui.painter().rect_filled(area, 0, c.field);
        match &self.content {
            None => {
                let mut body = centered(ui, area, 70.);
                body.vertical_centered(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(msg::preparing()).color(c.muted));
                    let read = self.progress.load(Ordering::Relaxed);
                    if read > 0 && self.entry.size > 0 {
                        let fraction = read as f32 / self.entry.size as f32;
                        ui.add(
                            egui::ProgressBar::new(fraction)
                                .desired_width(210.)
                                .show_percentage(),
                        );
                    }
                });
                ui.ctx().request_repaint_after(Duration::from_millis(100));
            }
            Some(Ok(Content::Text(sample))) => self.show_text(ui, area, sample),
            Some(Ok(Content::Native(resource))) => {
                let mut view = area;
                if self.kind == Kind::Audio {
                    let center = area.center();
                    let icon_size = (area.height() - 80.).clamp(0., 72.);
                    if icon_size > 12. {
                        icon(ui, "music.note", center - vec2(0., 32.), icon_size, c.link);
                    }
                    view = Rect::from_center_size(
                        center + vec2(0., icon_size * 0.5),
                        vec2(
                            (area.width().min(580.) - 30.).max(1.),
                            area.height().min(52.),
                        ),
                    );
                }
                if let Err(error) =
                    NativeView::show(&mut self.native, frame, ui.ctx(), view, resource, self.kind)
                {
                    self.fail(message(error));
                    ui.ctx().request_repaint();
                }
            }
            Some(result) => {
                let (title, detail) = match result {
                    Err(error) => (msg::preview_failed(), error.as_str()),
                    Ok(Content::Empty) => (msg::preview_empty(), ""),
                    Ok(Content::TooLarge) => (msg::preview_failed(), msg::preview_large()),
                    _ => (msg::preview_failed(), msg::preview_unsupported()),
                };
                let compact = area.height() < 166.;
                let height: f32 = if compact { 100. } else { 160. };
                let mut body = centered(ui, area, height.min(area.height()));
                if compact {
                    body.spacing_mut().item_spacing.y = 3.;
                }
                let mut action = None;
                body.vertical_centered(|ui| {
                    if !compact {
                        let (slot, _) = ui.allocate_exact_size(vec2(50., 50.), Sense::hover());
                        icon(ui, "doc", slot.center(), 44., c.muted);
                    }
                    ui.label(strong(title));
                    if !detail.is_empty() {
                        let max_height = (area.height() - 64.).clamp(18., 54.);
                        ScrollArea::vertical()
                            .min_scrolled_height(0.)
                            .max_height(max_height)
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(RichText::new(detail).color(c.muted))
                                        .wrap()
                                        .selectable(true),
                                );
                            });
                        ui.add_space(4.);
                        if result.is_err() {
                            if button(ui, msg::retry(), true).clicked() {
                                action = Some(ViewerAction::Retry);
                            }
                        } else if button(ui, msg::quick_look(), true).clicked() {
                            action = Some(ViewerAction::QuickLook);
                        }
                    }
                });
                return action;
            }
        }
        None
    }

    fn show_text(&self, ui: &mut Ui, area: Rect, sample: &TextSample) {
        let text_area = area.shrink2(vec2(16., 10.));
        let mut body = ui.new_child(
            egui::UiBuilder::new()
                .scope_id(egui::Id::unique(("text preview", self.id)))
                .max_rect(text_area)
                .layout(Layout::top_down(Align::Min)),
        );
        body.set_clip_rect(area.intersect(ui.clip_rect()));
        body.spacing_mut().item_spacing.y = 0.;
        const ROW_HEIGHT: f32 = 20.;
        let extension = self
            .path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let prose = matches!(
            extension.to_ascii_lowercase().as_str(),
            "" | "txt" | "text" | "md" | "markdown"
        );
        // Wrap notes to the pane width. Keep large inputs and structured files
        // virtualized so resizing the pane only lays out visible lines.
        if prose && sample.text.len() <= 64 * 1024 && sample.len() <= 4096 {
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(&mut body, |ui| {
                    let text = RichText::new(&sample.text)
                        .size(14.)
                        .line_height(Some(ROW_HEIGHT));
                    ui.add(egui::Label::new(text).wrap().selectable(true));
                });
            return;
        }
        ScrollArea::both()
            .id_salt(("text", self.id))
            .auto_shrink([false, false])
            .show_rows(&mut body, ROW_HEIGHT, sample.len(), |ui, rows| {
                for row in rows {
                    let line = RichText::new(sample.row(row))
                        .monospace()
                        .size(14.)
                        .line_height(Some(ROW_HEIGHT));
                    ui.add(
                        egui::Label::new(line)
                            .extend()
                            .selectable(true)
                            .halign(Align::Min),
                    );
                }
            });
    }

    fn footer(&mut self, ui: &mut Ui, area: Rect, source: &str) {
        let c = colors(ui);
        rule(ui, area, 0.);
        let body = area.shrink2(vec2(15., 0.));
        let mut detail = format!(
            "{}  ·  {}  ·  {}  ·  {}",
            source,
            self.kind.label(),
            self.entry.size_text(),
            self.entry.date()
        );
        let mut width = body.width();
        if let Some(Ok(Content::Text(sample))) = &self.content {
            if sample.truncated {
                detail.push_str("  ·  ");
                detail.push_str(&msg::text_limit(format_args!("{} KiB", TEXT_LIMIT / 1024)));
            }
            width -= 148.;
            let mut tools = child(ui, body, "text tools", Layout::right_to_left(Align::Center));
            let copied = self
                .copied
                .is_some_and(|t| t.elapsed() < Duration::from_secs(2));
            if button(
                &mut tools,
                if copied {
                    msg::copied()
                } else {
                    msg::copy_text()
                },
                true,
            )
            .clicked()
            {
                ui.ctx().copy_text(sample.text.clone());
                self.copied = Some(Instant::now());
                ui.ctx().request_repaint_after(Duration::from_secs(2));
            }
        }
        small(
            ui,
            rect(body, 0., 0., width, body.height()),
            &detail,
            c.muted,
        );
    }
}

fn centered(ui: &mut Ui, area: Rect, height: f32) -> Ui {
    let width = (area.width() - 50.).clamp(1., 520.);
    column(
        ui,
        Rect::from_center_size(area.center(), vec2(width, height)),
        "preview feedback",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn space_toggles_only_on_the_first_press() {
        let mut input = egui::InputState::default();
        for repeat in [false, true, true, false] {
            input.events.push(egui::Event::Key {
                key: Key::Space,
                physical_key: None,
                pressed: true,
                repeat,
                modifiers: Modifiers::NONE,
            });
            assert_eq!(preview_key(&mut input), !repeat);
            assert!(!preview_key(&mut input));
        }
    }
}
