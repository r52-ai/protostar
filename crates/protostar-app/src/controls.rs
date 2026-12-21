// SPDX-License-Identifier: MIT OR Apache-2.0
//! The parts every parameter row is made of (parameter-controls.md): how a
//! row's width is shared out, the recessed face of a field, the rail with
//! its marker, and the list to pick from. Properties, the colour wheels and
//! the comp's settings draw with these, so a number looks and acts the same
//! wherever it is.

use egui::text::LayoutJob;
use egui::{
    Align2, Color32, CornerRadius, EventFilter, Key, Painter, Pos2, Rangef, Rect, Response, Sense, Stroke, StrokeKind,
    Ui, pos2, vec2,
};

use crate::theme::{self, token};

/// A row's height, and that of everything in it that is pressed.
pub const ROW: f32 = 26.0;
/// A field as it is painted, centred in the row.
pub const FACE: f32 = 20.0;
/// A number's width, whatever the panel's.
pub const NUMBER: f32 = 72.0;
/// The space before a label, for the dot of a changed value.
pub const RESET: f32 = 16.0;
/// A label, with the space after it.
pub const LABEL: f32 = 96.0;
/// The key diamond between its two arrows.
pub const KEYS: f32 = 48.0;
/// Either side of a rail.
pub const GAP: f32 = 10.0;
/// Between a vector's fields.
pub const BETWEEN: f32 = 4.0;
/// The widest a list to pick from is.
pub const SELECT: f32 = 220.0;
/// The narrowest room for controls that has a rail.
pub const RAIL_FROM: f32 = 180.0;
/// A field's corners.
pub const CORNER: u8 = 3;
/// Text inside a field, from its edge.
pub const PAD: f32 = 7.0;
const MARKER: egui::Vec2 = vec2(3.0, 12.0);

/// How a row `w` points wide is shared out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub label: f32,
    /// What is left for the controls.
    pub controls: f32,
    /// The controls go under the label and the keys.
    pub stacked: bool,
}

/// The rail goes first as a row narrows, then some of the label, and then
/// the controls move to a line of their own.
#[must_use]
pub fn shape(w: f32) -> Shape {
    let fixed = RESET + KEYS;
    if w < 196.0 {
        return Shape { label: (w - fixed).max(24.0), controls: (w - RESET).max(NUMBER), stacked: true };
    }
    let label = if w < 232.0 { (w - fixed - NUMBER).max(60.0) } else { LABEL };
    Shape { label, controls: w - fixed - label, stacked: false }
}

/// The rail's length beside a number with `controls` points for both.
#[must_use]
pub fn rail_width(controls: f32) -> Option<f32> {
    (controls >= RAIL_FROM).then_some(controls - NUMBER - 2.0 * GAP)
}

/// How many of `n` fields go side by side in `w` points, and how wide each
/// is: 72, unless not even two would fit.
#[must_use]
pub fn per_line(w: f32, n: usize) -> (usize, f32) {
    let fit = ((w + BETWEEN) / (NUMBER + BETWEEN)).floor().max(1.0) as usize;
    let per = match (fit.min(n), n) {
        // Two and two, not three and one.
        (3, 4) => 2,
        (per, _) => per,
    };
    (per, NUMBER.min(w))
}

/// What a field's edge says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Rest,
    Hover,
    Focus,
    Error,
}

/// The painted part of a field that has the whole row's height to press.
#[must_use]
pub fn face_of(cell: Rect) -> Rect {
    Rect::from_center_size(cell.center(), vec2(cell.width(), FACE.min(cell.height())))
}

/// A field's recessed background and its edge, inside `rect`.
pub fn face(p: &Painter, rect: Rect, edge: Edge) {
    let line = match edge {
        Edge::Rest => Stroke::NONE,
        Edge::Hover => Stroke::new(1.0, token::FIELD_HOVER),
        Edge::Focus => Stroke::new(1.0, token::ACCENT),
        Edge::Error => Stroke::new(1.0, token::ERROR),
    };
    p.rect(rect, CornerRadius::same(CORNER), token::FIELD, line, StrokeKind::Inside);
}

/// `text` on one line at most `width` wide, its end cut with an ellipsis.
pub fn elide(p: &Painter, text: &str, font: egui::FontId, ink: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    p.layout_job(job)
}

/// A small open chevron pointing down: there is a list behind this.
pub fn caret(p: &Painter, c: Pos2, ink: Color32) {
    let s = 3.5;
    p.line(vec![c + vec2(-s, -s * 0.5), c + vec2(0.0, s * 0.5), c + vec2(s, -s * 0.5)], Stroke::new(1.25, ink));
}

/// A list to pick from, `width` points wide, with a field's face. A click
/// in it closes it.
pub fn select<R>(
    ui: &mut Ui,
    id: impl egui::AsIdSalt,
    name: &str,
    now: impl Into<egui::RichText>,
    width: f32,
    list: impl FnOnce(&mut Ui) -> R,
) -> Response {
    select_until(ui, id, name, now, width, egui::PopupCloseBehavior::CloseOnClick, list)
}

/// The same, for a list with fields of its own: `close` says what closes it.
pub fn select_until<R>(
    ui: &mut Ui,
    id: impl egui::AsIdSalt,
    name: &str,
    now: impl Into<egui::RichText>,
    width: f32,
    close: egui::PopupCloseBehavior,
    list: impl FnOnce(&mut Ui) -> R,
) -> Response {
    let (cell, _) = ui.allocate_exact_size(vec2(width, ROW), Sense::hover());
    let at = face_of(cell);
    let mut ui = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("select", name))
            .max_rect(at)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let style = ui.style().clone();
    let s = ui.style_mut();
    s.spacing.interact_size.y = FACE;
    s.spacing.button_padding = vec2(PAD, 0.0);
    s.spacing.icon_width = 12.0;
    let w = &mut s.visuals.widgets;
    for (v, line) in [
        (&mut w.inactive, Stroke::NONE),
        (&mut w.hovered, Stroke::new(1.0, token::FIELD_HOVER)),
        (&mut w.active, Stroke::new(1.0, token::ACCENT)),
        (&mut w.open, Stroke::new(1.0, token::ACCENT)),
    ] {
        (v.weak_bg_fill, v.bg_fill, v.bg_stroke) = (token::FIELD, token::FIELD, line);
        v.corner_radius = CornerRadius::same(CORNER);
    }
    let r = egui::ComboBox::from_id_salt(id)
        .width(width)
        .truncate()
        .height(420.0)
        .close_behavior(close)
        .selected_text(now.into())
        .icon(|ui, rect, v, _| caret(ui.painter(), rect.center(), v.fg_stroke.color.gamma_multiply(0.8)))
        .show_ui(&mut ui, |ui| {
            ui.set_style(style);
            list(ui)
        })
        .response;
    if r.has_focus() {
        ui.painter().rect_stroke(at, f32::from(CORNER), Stroke::new(1.0, token::ACCENT), StrokeKind::Inside);
    }
    r.accessible_name(name)
}

/// A few choices side by side, one of them on. Gives the one pressed. Each
/// is its name and what it does.
pub fn segmented(ui: &mut Ui, of: &[(&str, &str)], on: usize, enabled: bool) -> Option<usize> {
    let names: Vec<_> = of.iter().map(|(name, _)| (*name, *name, enabled)).collect();
    segments(ui, &names, Some(on), |i, r| r.on_hover_text(of[i].1))
}

/// [`segmented`], each with what it reads, what it is called and whether it
/// can be pressed, and what `about` shows over it. Any may be on, or none.
pub fn segments(
    ui: &mut Ui,
    of: &[(&str, &str, bool)],
    on: Option<usize>,
    about: impl Fn(usize, Response) -> Response,
) -> Option<usize> {
    const PADS: f32 = 10.0;
    let font = |i| if Some(i) == on { theme::bold(12.0) } else { egui::FontId::proportional(12.0) };
    let wide = |i: usize| {
        let g = ui.painter().layout_no_wrap(of[i].0.to_owned(), theme::bold(12.0), token::TEXT);
        g.size().x + 2.0 * PADS
    };
    let widths: Vec<f32> = (0..of.len()).map(wide).collect();
    let (rect, _) = ui.allocate_exact_size(vec2(widths.iter().sum::<f32>() + 4.0, ROW), Sense::hover());
    ui.painter().rect_filled(rect, f32::from(CORNER), token::FIELD);
    let mut x = rect.min.x + 2.0;
    let mut pick = None;
    for (i, &(text, name, enabled)) in of.iter().enumerate() {
        let at = Rect::from_min_size(pos2(x, rect.min.y + 2.0), vec2(widths[i], ROW - 4.0));
        x += widths[i];
        let sense = if enabled { Sense::click() } else { Sense::hover() };
        let r = ui.interact(at, ui.scope_id().with(("segment", name)), sense);
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, Some(i) == on, name));
        let p = ui.painter();
        if Some(i) == on {
            p.rect_filled(at, f32::from(CORNER), if enabled { token::PICKED } else { token::SURFACE_2 });
        }
        if r.has_focus() {
            p.rect_stroke(at, f32::from(CORNER), Stroke::new(1.0, token::ACCENT), StrokeKind::Inside);
        }
        let ink = match (enabled, Some(i) == on || r.hovered()) {
            (false, _) => token::FIELD_HOVER,
            (true, true) => token::TEXT,
            (true, false) => token::MUTED,
        };
        p.text(at.center(), Align2::CENTER_CENTER, text, font(i), ink);
        if about(i, r).clicked() && enabled && Some(i) != on {
            pick = Some(i);
        }
    }
    pick
}

/// A line of a list to pick from: its name, and a few words about it at
/// the right, or from `column` on.
pub fn choice(ui: &mut Ui, on: bool, name: &str, about: &str, column: Option<f32>, ink: Color32) -> Response {
    let (cell, r) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
    let p = ui.painter();
    if on || r.hovered() || r.has_focus() {
        p.rect_filled(cell, f32::from(CORNER), if on { token::PICKED } else { token::SURFACE_2 });
    }
    let (y, from, end) = (cell.center().y, cell.min.x + 6.0, cell.max.x - 6.0);
    let until = match column {
        Some(x) => {
            label_at(p, pos2(from + x, y), Align2::LEFT_CENTER, about, 12.0, token::MUTED, end - from - x);
            from + x
        }
        None => p.text(pos2(end, y), Align2::RIGHT_CENTER, about, egui::FontId::monospace(11.0), token::MUTED).min.x,
    };
    label_at(p, pos2(from, y), Align2::LEFT_CENTER, name, 12.5, ink, until - from - 8.0);
    r
}

/// Where `v` is on a rail from `a` to `b`, 0 to 1, or past an end.
#[must_use]
pub fn along(v: f64, [a, b]: [f64; 2]) -> f64 {
    if b > a { (v - a) / (b - a) } else { 0.0 }
}

/// The part of a rail that is filled: from the low end, or from zero for a
/// range with zero inside it.
#[must_use]
pub fn filled(v: f64, range: [f64; 2]) -> [f64; 2] {
    let at = along(v, range).clamp(0.0, 1.0);
    let from = if range[0] < 0.0 && range[1] > 0.0 { along(0.0, range) } else { 0.0 };
    [from.min(at), from.max(at)]
}

/// Shared keyboard and accessibility input for a parameter rail or a frame ruler.
pub(crate) fn rail_adjust(
    ui: &Ui,
    r: &Response,
    name: &str,
    value: f64,
    range: [f64; 2],
    whole: bool,
    live: bool,
) -> Option<f64> {
    let [a, b] = range;
    r.widget_info(|| egui::WidgetInfo::slider(live, value, name));
    ui.ctx().accesskit_node_builder(r.id, |n| {
        use egui::accesskit::Action;
        n.set_min_numeric_value(a);
        n.set_max_numeric_value(b);
        if live {
            n.add_action(Action::SetValue);
            n.add_action(Action::Increment);
            n.add_action(Action::Decrement);
        }
    });
    let mut out = None;
    if live {
        let mut steps = ui.input(|i| {
            use egui::accesskit::Action;
            i.num_accesskit_action_requests(r.id, Action::Increment) as f64
                - i.num_accesskit_action_requests(r.id, Action::Decrement) as f64
        });
        let mut slow = 1.0;
        if r.has_focus() {
            // The arrows are the rail's, not the way to the next field.
            let arrows = EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
            ui.memory_mut(|m| m.set_focus_lock_filter(r.id, arrows));
            ui.input(|i| {
                let n = |k: Key| i.num_presses(k) as f64;
                steps += n(Key::ArrowRight) + n(Key::ArrowUp) - n(Key::ArrowLeft) - n(Key::ArrowDown);
                slow = if i.modifiers.shift { 0.1 } else { 1.0 };
            });
        }
        if steps != 0.0 {
            let step = if whole { 1.0 } else { (b - a) / 100.0 * slow };
            // A value past the end comes back a step at a time.
            let free = [a.min(value), b.max(value)];
            out = Some((value + steps * step).clamp(free[0], free[1]));
        }
        let asked = ui.input(|i| {
            use egui::accesskit::{Action, ActionData};
            let sets = i.accesskit_action_requests(r.id, Action::SetValue);
            sets.filter_map(|q| if let Some(ActionData::NumericValue(v)) = q.data { Some(v) } else { None }).last()
        });
        out = asked.or(out);
    }
    out
}

/// A thin rail with a mark at the value: a press or a drag anywhere on it
/// sets the value there, and the arrow keys step it. Gives the new value,
/// not rounded.
pub fn rail(
    ui: &mut Ui,
    name: &str,
    value: f64,
    range: [f64; 2],
    width: f32,
    whole: bool,
    live: bool,
) -> (Option<f64>, Response) {
    let sense = if live { Sense::click_and_drag() } else { Sense::hover() };
    let (cell, r) = ui.allocate_exact_size(vec2(width, ROW), sense);
    let mut out = rail_adjust(ui, &r, name, value, range, whole, live);
    if live
        && out.is_none()
        && r.is_pointer_button_down_on()
        && let Some(p) = r.interact_pointer_pos()
    {
        let [a, b] = range;
        let t = f64::from(((p.x - cell.min.x) / cell.width()).clamp(0.0, 1.0));
        out = Some(if t >= 1.0 { b } else { a + t * (b - a) });
    }

    if ui.is_rect_visible(cell) {
        let p = ui.painter();
        let y = cell.center().y;
        let hot = live && (r.hovered() || r.is_pointer_button_down_on() || r.has_focus());
        let bar = |x: Rangef, ink: Color32| {
            p.rect_filled(Rect::from_x_y_ranges(x, Rangef::new(y - 1.0, y + 1.0)), 0.0, ink);
        };
        let x = |t: f64| cell.min.x + t as f32 * cell.width();
        let shown = out.unwrap_or(value);
        let [from, to] = filled(shown, range);
        let (fill, mark) = match (live, hot) {
            (false, _) => (token::RAIL, token::RAIL_FILL),
            (true, true) => (token::ACCENT, token::ACCENT),
            (true, false) => (token::RAIL_FILL, token::RAIL_MARK),
        };
        bar(cell.x_range(), token::RAIL);
        bar(Rangef::new(x(from), x(to)), fill);
        let t = along(shown, range);
        if (-1e-9..=1.0 + 1e-9).contains(&t) {
            let c = pos2(x(t.clamp(0.0, 1.0)), y);
            p.rect_filled(Rect::from_center_size(c, MARKER), 0.0, mark);
        } else {
            // Past the end: an arrow that way in place of the mark.
            let (end, dir) = if t < 0.0 { (cell.min.x, -1.0) } else { (cell.max.x, 1.0) };
            let tip = pos2(end + dir * 3.0, y);
            let wing = |s: f32| tip + vec2(-dir * 4.5, s * 4.5);
            p.line(vec![wing(-1.0), tip, wing(1.0)], Stroke::new(2.0, mark));
        }
        if r.has_focus() {
            let round = Rect::from_center_size(cell.center(), vec2(cell.width() + 8.0, 18.0));
            p.rect_stroke(round, f32::from(CORNER), Stroke::new(1.0, token::ACCENT), StrokeKind::Inside);
        }
    }
    let r = if live { r.on_hover_cursor(egui::CursorIcon::PointingHand) } else { r };
    (out, r)
}

/// A group's heading that opens and closes it, with what is in it said at
/// the right while it is closed. `told` is in amber when `marked`.
pub fn fold(ui: &mut Ui, name: &str, open: &mut bool, told: &str, marked: bool) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    r.widget_info(|| {
        let mut info = egui::WidgetInfo::selected(egui::Role::Button, true, *open, name);
        info.current_text_value = Some(told.to_owned());
        info
    });
    if r.clicked() {
        *open = !*open;
    }
    let ink = if r.hovered() || r.has_focus() { token::TEXT } else { token::MUTED };
    let p = ui.painter();
    crate::icons::chevron(p, pos2(rect.min.x + RESET * 0.5, rect.center().y), 3.5, *open, ink);
    let title = elide(p, name, theme::bold(12.0), ink, rect.width() - RESET);
    let end = rect.min.x + RESET + title.size().x;
    p.galley(pos2(rect.min.x + RESET, rect.center().y - title.size().y / 2.0), title, ink);
    if !*open && !told.is_empty() {
        let ink = if marked { token::ACCENT } else { token::MUTED };
        let g = elide(p, told, egui::FontId::proportional(12.0), ink, rect.max.x - end - 16.0);
        p.galley(pos2(rect.max.x - g.size().x - 4.0, rect.center().y - g.size().y / 2.0), g, ink);
    }
    r
}

/// Words on the panel's ground, cut to fit.
pub fn label_at(p: &Painter, at: Pos2, anchor: Align2, text: &str, size: f32, ink: Color32, width: f32) -> Rect {
    let g = elide(p, text, egui::FontId::proportional(size), ink, width);
    let rect = anchor.anchor_size(at, g.size());
    p.galley(rect.min, g, ink);
    rect
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_gives_up_its_rail_then_its_label_then_its_line() {
        for (panel, rail) in [(536.0, Some(284.0)), (360.0, Some(108.0)), (260.0, None)] {
            let s = shape(panel);
            assert_eq!((s.label, s.stacked, rail_width(s.controls)), (96.0, false, rail), "{panel}");
        }
        assert_eq!((rail_width(179.0), rail_width(180.0)), (None, Some(88.0)));
        let s = shape(210.0);
        assert_eq!((s.label, s.controls, s.stacked), (74.0, 72.0, false));
        let s = shape(180.0);
        assert!(s.stacked && s.controls >= NUMBER);
    }

    #[test]
    fn fields_wrap_rather_than_shrink() {
        assert_eq!(per_line(376.0, 4), (4, 72.0));
        assert_eq!(per_line(240.0, 4), (2, 72.0));
        assert_eq!(per_line(240.0, 3), (3, 72.0));
        assert_eq!(per_line(148.0, 2), (2, 72.0));
        assert_eq!(per_line(100.0, 2), (1, 72.0));
    }

    #[test]
    fn a_range_over_zero_fills_from_zero() {
        assert_eq!(filled(5.0, [0.0, 10.0]), [0.0, 0.5]);
        assert_eq!(filled(-5.0, [-10.0, 10.0]), [0.25, 0.5]);
        assert_eq!(filled(5.0, [-10.0, 10.0]), [0.5, 0.75]);
        assert_eq!(filled(250.0, [0.0, 200.0]), [0.0, 1.0]);
        assert!(along(250.0, [0.0, 200.0]) > 1.0 && along(-1.0, [0.0, 200.0]) < 0.0);
    }
}
