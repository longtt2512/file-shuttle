use crate::prefs::Appearance;
use egui::{
    pos2, vec2, Align, Align2, Button, Color32 as Color, Context, FontData, FontDefinitions, FontFamily, FontId,
    Id, Image, Layout, Painter, Pos2, Rect, Response, RichText, Stroke, StrokeKind, TextureHandle, Theme,
    ThemePreference, Ui, UiBuilder, Vec2,
};
use objc2_app_kit::{NSImage, NSImageSymbolConfiguration, NSWorkspace};
use objc2_foundation::NSString;
use std::sync::Arc;

pub(super) const ACCENT: Color = Color::from_rgb(0, 104, 225);
pub(super) const GREEN: Color = Color::from_rgb(41, 194, 76);
pub(super) const WHITE: Color = Color::WHITE;

#[derive(Clone, Copy)]
pub(super) struct Colors {
    pub canvas: Color,
    pub panel: Color,
    pub field: Color,
    pub button: Color,
    pub ink: Color,
    pub muted: Color,
    pub border: Color,
    pub rule: Color,
    pub alternate: Color,
    pub link: Color,
    pub red: Color,
    pub hover: Color,
}

fn palette(dark: bool) -> Colors {
    if dark {
        Colors {
            canvas: Color::from_rgb(39, 39, 41), panel: Color::from_rgb(48, 48, 50),
            field: Color::from_rgb(31, 31, 33), button: Color::from_rgb(87, 87, 91),
            ink: Color::from_rgb(241, 241, 245), muted: Color::from_rgb(180, 181, 187),
            border: Color::from_rgb(78, 78, 82), rule: Color::from_rgb(66, 66, 71),
            alternate: Color::from_rgb(39, 39, 42), link: Color::from_rgb(87, 164, 255),
            red: Color::from_rgb(255, 110, 104), hover: Color::from_white_alpha(24),
        }
    } else {
        Colors {
            canvas: Color::from_rgb(246, 246, 247), panel: Color::from_rgb(237, 237, 239),
            field: WHITE, button: WHITE,
            ink: Color::from_rgb(29, 29, 32), muted: Color::from_rgb(97, 97, 103),
            border: Color::from_rgb(198, 198, 202), rule: Color::from_rgb(218, 218, 222),
            alternate: Color::from_rgb(245, 245, 247), link: Color::from_rgb(0, 92, 201),
            red: Color::from_rgb(190, 43, 39), hover: Color::from_black_alpha(16),
        }
    }
}

pub(super) fn colors(ui: &Ui) -> Colors { palette(ui.visuals().dark_mode) }

pub(super) fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Semibold".into()))
}

pub(super) fn strong(s: impl Into<String>) -> RichText { RichText::new(s).font(bold(13.0)) }

pub(super) fn appearance(ctx: &Context, mode: Appearance) {
    ctx.set_theme(match mode {
        Appearance::Light => ThemePreference::Light,
        Appearance::Dark => ThemePreference::Dark,
        Appearance::System => ThemePreference::System,
    });
}

pub(crate) fn setup(ctx: &Context, mode: Appearance) {
    let mut fonts = FontDefinitions::default();
    let normal = FontData::from_static(include_bytes!("../../assets/Inter-Regular.ttf"));
    let semibold = FontData::from_static(include_bytes!("../../assets/Inter-Semibold.ttf"));
    fonts.font_data.insert("Inter".into(), Arc::new(normal));
    fonts.font_data.insert("Inter Semi".into(), Arc::new(semibold));
    if let Ok(bytes) = std::fs::read("/System/Library/Fonts/Supplemental/Arial Unicode.ttf") {
        fonts.font_data.insert("Unicode".into(), Arc::new(FontData::from_owned(bytes)));
        for family in fonts.families.values_mut() { family.push("Unicode".into()); }
    }
    fonts.families.entry(FontFamily::Monospace).or_default().push("Inter".into());
    let normal = fonts.families.entry(FontFamily::Proportional).or_default();
    normal.insert(0, "Inter".into());
    let mut heavy = normal.clone();
    heavy[0] = "Inter Semi".into();
    fonts.families.insert(FontFamily::Name("Semibold".into()), heavy);
    ctx.set_fonts(fonts);
    for theme in [Theme::Light, Theme::Dark] {
        let c = palette(theme == Theme::Dark);
        ctx.style_mut_of(theme, |style| {
            style.spacing.item_spacing = vec2(8., 6.);
            style.spacing.button_padding = vec2(10., 4.);
            style.spacing.interact_size = vec2(24., 24.);
            style.text_styles.insert(egui::TextStyle::Body, FontId::proportional(13.));
            style.text_styles.insert(egui::TextStyle::Button, FontId::proportional(13.));
            style.text_styles.insert(egui::TextStyle::Heading, bold(15.));
            let v = &mut style.visuals;
            v.panel_fill = c.canvas;
            v.window_fill = c.canvas;
            v.window_stroke = Stroke::new(1., c.border);
            v.window_corner_radius = 12.into();
            v.menu_corner_radius = 8.into();
            v.override_text_color = Some(c.ink);
            v.weak_text_color = Some(c.muted);
            v.hyperlink_color = c.link;
            v.error_fg_color = c.red;
            v.faint_bg_color = c.alternate;
            v.extreme_bg_color = c.field;
            v.text_edit_bg_color = Some(c.field);
            v.selection.bg_fill = ACCENT;
            v.selection.stroke = Stroke::new(1., WHITE);
            for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered,
                &mut v.widgets.active, &mut v.widgets.open] {
                w.bg_fill = c.button;
                w.weak_bg_fill = c.button;
                w.bg_stroke = Stroke::new(1., c.border);
                w.fg_stroke = Stroke::new(1.2, c.ink);
                w.corner_radius = 6.into();
                w.expansion = 0.;
            }
            v.widgets.noninteractive.bg_stroke.color = c.rule;
            v.widgets.hovered.weak_bg_fill = if v.dark_mode { Color::from_gray(105) } else { Color::from_gray(247) };
            v.widgets.hovered.bg_stroke.color = c.muted;
            v.widgets.active.weak_bg_fill = c.border;
            v.widgets.active.bg_stroke.color = c.link;
        });
    }
    appearance(ctx, mode);
}

pub(super) fn child(ui: &mut Ui, rect: Rect, id: impl std::hash::Hash + std::fmt::Debug, layout: Layout) -> Ui {
    let mut sub = ui.new_child(UiBuilder::new().id_salt(id).max_rect(rect).layout(layout));
    sub.set_clip_rect(ui.clip_rect().intersect(rect.expand(1.)));
    sub
}

pub(super) fn column(ui: &mut Ui, rect: Rect, id: impl std::hash::Hash + std::fmt::Debug) -> Ui {
    child(ui, rect, id, Layout::top_down(Align::Min))
}

pub(super) fn line(ui: &mut Ui, rect: Rect, id: impl std::hash::Hash + std::fmt::Debug) -> Ui {
    child(ui, rect, id, Layout::left_to_right(Align::Center))
}

pub(super) fn rect(parent: Rect, x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(parent.min + vec2(x, y), vec2(w.max(0.), h.max(0.)))
}

pub(super) fn rule(ui: &Ui, box_: Rect, y: f32) {
    ui.painter().hline(box_.x_range(), box_.top() + y, Stroke::new(1., colors(ui).rule));
}

pub(super) fn box_fill(painter: &Painter, area: Rect, radius: u8, fill: Color, border: Color) {
    painter.rect(area, radius, fill, Stroke::new(1., border), StrokeKind::Inside);
}

pub(super) fn text(ui: &Ui, slot: Rect, align: Align2, s: &str, font: FontId, color: Color) {
    let mut job = egui::text::LayoutJob::simple_singleline(s.replace(['\r','\n','\t'], " "), font, color);
    job.wrap.max_rows = 1;
    job.wrap.max_width = slot.width().max(1.);
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    let pos = align.align_size_within_rect(galley.size(), slot).min;
    ui.painter().with_clip_rect(slot.intersect(ui.clip_rect())).galley(pos, galley, color);
}

pub(super) fn label(ui: &Ui, slot: Rect, s: &str, color: Color) {
    text(ui, slot, Align2::LEFT_CENTER, s, FontId::proportional(13.), color);
}

pub(super) fn small(ui: &Ui, slot: Rect, s: &str, color: Color) {
    text(ui, slot, Align2::LEFT_CENTER, s, FontId::proportional(11.5), color);
}

pub(super) fn button(ui: &mut Ui, title: &str, enabled: bool) -> Response {
    ui.add_enabled(enabled, Button::new(title).min_size(vec2(0., 26.)).truncate())
}

pub(super) fn primary(ui: &mut Ui, title: &str, enabled: bool) -> Response {
    let color = if enabled { ACCENT } else { colors(ui).button };
    let ink = if enabled { WHITE } else { colors(ui).muted };
    let response = ui.add_enabled(enabled, Button::new(RichText::new(title).color(ink))
        .fill(color).stroke(Stroke::NONE).min_size(vec2(98., 26.)).truncate());
    if response.is_pointer_button_down_on() {
        ui.painter().rect_filled(response.rect, 6, Color::from_black_alpha(25));
    }
    response
}

pub(super) fn link(ui: &mut Ui, title: &str) -> Response {
    ui.add(egui::Link::new(RichText::new(title).color(colors(ui).link)))
}

fn sf_symbol(name: &str) -> Option<image::RgbaImage> {
    let symbol = NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(name), None)?;
    let config = NSImageSymbolConfiguration::configurationWithPointSize_weight(32., 0.);
    let image = symbol.imageWithSymbolConfiguration(&config).unwrap_or(symbol);
    let mut pixels = image::load_from_memory(&image.TIFFRepresentation()?.to_vec()).ok()?.to_rgba8();
    for pixel in pixels.pixels_mut() { pixel.0[..3].fill(255); }
    Some(pixels)
}

fn bitmap(name: &str) -> Option<image::RgbaImage> {
    match name {
        "drive" => image::load_from_memory(include_bytes!("../../assets/Drive.png")).ok().map(|i| i.to_rgba8()),
        "app" => image::load_from_memory(include_bytes!("../../assets/AppIcon.png")).ok().map(|i| i.thumbnail(192,192).to_rgba8()),
        "mac-folder" => {
            #[allow(deprecated)]
            let image = NSWorkspace::sharedWorkspace().iconForFileType(&NSString::from_str("public.folder"));
            image::load_from_memory(&image.TIFFRepresentation()?.to_vec()).ok().map(|i| i.thumbnail(64,64).to_rgba8())
        }
        _ => sf_symbol(name),
    }
}

pub(super) fn texture(ctx: &Context, name: &str) -> Option<TextureHandle> {
    let key = Id::unique(("symbol", name));
    if let Some(tex) = ctx.data(|data| data.get_temp::<Option<TextureHandle>>(key)) { return tex; }
    let texture = bitmap(name).map(|pixels| {
        let image = egui::ColorImage::from_rgba_unmultiplied([pixels.width() as usize, pixels.height() as usize], pixels.as_raw());
        ctx.load_texture(name, image, egui::TextureOptions::LINEAR)
    });
    if texture.is_none() { eprintln!("Không tải được biểu tượng {name}"); }
    ctx.data_mut(|data| data.insert_temp(key, texture.clone()));
    texture
}

pub(super) fn icon(ui: &Ui, name: &str, center: Pos2, size: f32, color: Color) {
    if let Some(texture) = texture(ui.ctx(), name) {
        let scale = size / texture.resolution_vec2().max_elem();
        let dest = Rect::from_center_size(center, texture.resolution_vec2() * scale);
        ui.painter().image(texture.id(), dest, Rect::from_min_max(Pos2::ZERO, pos2(1.,1.)), color);
    }
}

pub(super) fn icon_button(ui: &mut Ui, name: &str, desc: &str, enabled: bool) -> Response {
    let sense = if enabled { egui::Sense::click() } else { egui::Sense::hover() };
    let (slot, response) = ui.allocate_exact_size(Vec2::splat(25.), sense);
    let c = colors(ui);
    let color = if enabled { c.ink } else { c.muted.gamma_multiply(0.48) };
    if enabled && (response.hovered() || response.has_focus()) {
        ui.painter().rect_filled(slot, 5, c.hover);
    }
    icon(ui, name, slot.center(), 16., color);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, desc));
    response.on_hover_text(desc)
}

pub(super) fn menu_item(ui: &mut Ui, name: &str, title: &str, enabled: bool) -> bool {
    let button = if let Some(tex) = texture(ui.ctx(), name) {
        Button::image_and_text(Image::from_texture((tex.id(), vec2(15., 15.))).tint(colors(ui).ink), title)
    } else { Button::new(title) };
    if ui.add_enabled(enabled, button.frame(false)).clicked() {
        ui.close();
        true
    } else { false }
}
