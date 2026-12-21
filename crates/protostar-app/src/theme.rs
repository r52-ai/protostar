// SPDX-License-Identifier: MIT OR Apache-2.0
//! The look (ui-design.md, Look): the colour tokens, the bundled fonts,
//! and egui's style made from them. Version 1 is dark only; every colour is
//! a token, so a light theme is a token set.

use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle, Visuals};

/// The colour tokens.
pub mod token {
    use egui::Color32;

    // The greys have no tint: colour is judged against them.
    /// Behind the graph, and the viewer's surround.
    pub const BG: Color32 = Color32::from_rgb(0x16, 0x16, 0x17);
    /// The window between the panes.
    pub const WINDOW: Color32 = Color32::from_rgb(0x1C, 0x1C, 0x1E);
    /// Panes and cards.
    pub const SURFACE_1: Color32 = Color32::from_rgb(0x29, 0x29, 0x2C);
    /// Buttons, and what the pointer is over.
    pub const SURFACE_2: Color32 = Color32::from_rgb(0x36, 0x36, 0x3A);
    /// What is on: a toggle, a picked row.
    pub const PICKED: Color32 = Color32::from_rgb(0x4C, 0x4C, 0x52);
    /// Fields to type in.
    pub const FIELD: Color32 = Color32::from_rgb(0x1E, 0x1E, 0x20);
    /// The edge of a field the pointer is over.
    pub const FIELD_HOVER: Color32 = Color32::from_rgb(0x74, 0x74, 0x78);
    /// A slider's rail, the part up to its value, and the mark there.
    pub const RAIL: Color32 = Color32::from_rgb(0x55, 0x55, 0x5B);
    pub const RAIL_FILL: Color32 = Color32::from_rgb(0x92, 0x92, 0x98);
    pub const RAIL_MARK: Color32 = Color32::from_rgb(0xE6, 0xE5, 0xE3);
    /// The outline of a key diamond with no keys.
    pub const UNKEYED: Color32 = Color32::from_rgb(0x93, 0x93, 0x98);
    /// Borders and rules.
    pub const LINE: Color32 = Color32::from_rgb(0x40, 0x40, 0x45);
    pub const TEXT: Color32 = Color32::from_rgb(0xF1, 0xF0, 0xEE);
    /// Labels, secondary text.
    pub const MUTED: Color32 = Color32::from_rgb(0xA8, 0xA7, 0xA4);
    /// Only the selection, what is viewed, the playhead, keys and the one
    /// main action.
    pub const ACCENT: Color32 = Color32::from_rgb(0xFF, 0xB4, 0x54);
    /// Text and marks on the accent.
    pub const ACCENT_INK: Color32 = Color32::from_rgb(0x2A, 0x1A, 0x02);
    /// An agent's staged changes, the assistant.
    pub const STAGED: Color32 = Color32::from_rgb(0x6F, 0xD3, 0xE6);
    /// Passing checks.
    pub const OK: Color32 = Color32::from_rgb(0x7F, 0xCF, 0x8E);
    /// Failing warnings.
    pub const WARN: Color32 = Color32::from_rgb(0xF2, 0xC1, 0x4E);
    /// Failing errors, refused commands.
    pub const ERROR: Color32 = Color32::from_rgb(0xF2, 0x6D, 0x6D);
}

/// The interface's text size, in points.
pub const UI_SIZE: f32 = 13.0;
/// Values, ids and expressions.
pub const MONO_SIZE: f32 = 12.0;
/// Corners.
pub const RADIUS: u8 = 4;

/// The family for semibold text: headings, the header's path.
pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

/// Inter SemiBold at `size`.
pub fn bold(size: f32) -> FontId {
    FontId::new(size, semibold())
}

/// The interface's plain text.
pub fn body() -> FontId {
    FontId::proportional(UI_SIZE)
}

/// Text in JetBrains Mono at the value size.
pub fn mono() -> FontId {
    FontId::new(MONO_SIZE, FontFamily::Monospace)
}

/// The bundled fonts: Inter for the interface, JetBrains Mono for values,
/// each falling back to egui's own for glyphs they lack (the key shapes,
/// emoji).
fn fonts() -> FontDefinitions {
    let mut f = FontDefinitions::default();
    let add = |f: &mut FontDefinitions, name: &str, bytes: &'static [u8]| {
        f.font_data.insert(name.to_owned(), FontData::from_static(bytes).into());
    };
    add(&mut f, "Inter", include_bytes!("../assets/fonts/Inter-Regular.ttf"));
    add(&mut f, "Inter-SemiBold", include_bytes!("../assets/fonts/Inter-SemiBold.ttf"));
    add(&mut f, "JetBrainsMono", include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"));
    let fallback_p = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let fallback_m = f.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
    let with = |first: &str, rest: &[String]| std::iter::once(first.to_owned()).chain(rest.iter().cloned()).collect();
    f.families.insert(FontFamily::Proportional, with("Inter", &fallback_p));
    f.families.insert(FontFamily::Monospace, with("JetBrainsMono", &fallback_m));
    f.families.insert(semibold(), with("Inter-SemiBold", &fallback_p));
    f
}

/// Puts the fonts and the style on `ctx`.
pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.set_visuals_of(egui::Theme::Dark, visuals());
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Small, FontId::proportional(11.0)),
            (TextStyle::Body, FontId::proportional(UI_SIZE)),
            (TextStyle::Button, FontId::proportional(UI_SIZE)),
            (TextStyle::Heading, FontId::new(15.0, semibold())),
            (TextStyle::Monospace, mono()),
        ]
        .into();
        // A 4 px grid.
        s.spacing.item_spacing = egui::vec2(8.0, 4.0);
        s.spacing.button_padding = egui::vec2(8.0, 4.0);
        s.spacing.interact_size.y = 24.0;
        s.spacing.window_margin = egui::Margin::same(12);
        s.spacing.menu_margin = egui::Margin::same(6);
        s.spacing.slider_rail_height = 2.0;
    });
}

fn visuals() -> Visuals {
    use token::*;
    let mut v = Visuals::dark();
    let r = CornerRadius::same(RADIUS);
    v.override_text_color = Some(TEXT);
    v.panel_fill = SURFACE_1;
    v.window_fill = SURFACE_1;
    v.window_stroke = Stroke::new(1.0, LINE);
    v.window_corner_radius = CornerRadius::same(8);
    v.menu_corner_radius = CornerRadius::same(6);
    v.extreme_bg_color = FIELD;
    v.faint_bg_color = SURFACE_2;
    v.hyperlink_color = TEXT;
    v.warn_fg_color = WARN;
    v.error_fg_color = ERROR;
    v.selection.bg_fill = PICKED;
    v.selection.stroke = Stroke::new(1.0, TEXT);
    v.slider_trailing_fill = true;
    // Shapes are told by their fill; only a field being edited is outlined.
    for (w, fill, line) in [
        (&mut v.widgets.noninteractive, SURFACE_1, Stroke::new(1.0, LINE)),
        (&mut v.widgets.inactive, SURFACE_2, Stroke::NONE),
        (&mut v.widgets.hovered, Color32::from_rgb(0x42, 0x42, 0x47), Stroke::NONE),
        (&mut v.widgets.active, PICKED, Stroke::NONE),
        (&mut v.widgets.open, SURFACE_2, Stroke::NONE),
    ] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = line;
        w.corner_radius = r;
        w.fg_stroke = Stroke::new(1.0, TEXT);
        w.expansion = 0.0;
    }
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    v
}

/// A colour token as display values 0 to 1, for the viewer's surround.
#[must_use]
pub fn display_rgb(c: Color32) -> [f32; 3] {
    [f32::from(c.r()) / 255.0, f32::from(c.g()) / 255.0, f32::from(c.b()) / 255.0]
}

/// The one main action of a card or a window.
pub fn main_button(text: &str) -> egui::Button<'static> {
    let text = egui::RichText::new(text.to_owned()).family(semibold()).color(token::ACCENT_INK);
    egui::Button::new(text).fill(token::ACCENT)
}

/// A label in a column `width` wide, at its left.
pub fn label_cell(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>, width: f32) -> egui::Response {
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    let cell = ui.allocate_ui_with_layout(egui::vec2(width, 24.0), layout, |ui| {
        ui.set_min_width(width);
        ui.label(text)
    });
    cell.inner
}
