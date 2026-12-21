// SPDX-License-Identifier: MIT OR Apache-2.0
//! The value field every number and text uses, on a card and in Properties
//! (ui-design.md, Properties): typing changes only the field's text, and
//! one command is sent when the value is finished, by Enter, Tab or a click
//! away. Esc puts the old value back. A refused value stays in the field
//! with the error under it. A number also drags, and steps with the arrow
//! keys and the wheel while its field has focus.

use std::collections::BTreeMap;

use egui::text::{CCursor, CCursorRange};
use egui::{Align2, FontId, Key, Modifiers, RichText, TextEdit, Ui, vec2};
use protostar_graph::{Id, Named};

use crate::controls::{self, Edge, ROW};
use crate::theme::{self, token};

/// Which field: the node's id, its parameter and the component.
pub type FieldKey = String;

#[derive(Clone, Debug, PartialEq)]
struct Edit {
    text: String,
    /// The text the edit began with: unchanged, nothing is sent.
    from: String,
    error: Option<String>,
    /// Take the focus on the next frame.
    focus: bool,
}

/// Every field being typed in, or holding a refused value.
#[derive(Debug, Default)]
pub struct Fields {
    edits: BTreeMap<FieldKey, Edit>,
    /// The exact value of the number being dragged, which is shown rounded.
    exact: Option<(FieldKey, f64)>,
    /// The parameter under the pointer: the help line's.
    pub hovered: Option<(Id, String)>,
    /// The parameter whose field last had focus: what the help is about.
    pub focused: Option<(Id, String)>,
    /// The last of them that can change over time: what K keys, and the
    /// timeline shows as animated ([`crate::animate`]).
    pub target: Option<(Id, String)>,
    /// The parameter to scroll to when Properties next draws.
    pub bring: Option<(Id, String)>,
    /// The parameter last copied as a link.
    pub link: Option<Named>,
}

/// How a field is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// On a card in the graph: a button that follows the graph's zoom.
    Card,
    /// In a panel: a number, its digits at the right. The letter says which
    /// of a vector's it is.
    Number(Option<&'static str>),
    /// In a panel: words, a path or an expression.
    Text,
    /// A panel's title, plain until the pointer is over it.
    Title,
}

/// A field's width and its look.
#[derive(Clone, Copy, Debug)]
pub struct Face {
    pub width: f32,
    pub look: Look,
}

impl Face {
    #[must_use]
    pub fn number(width: f32) -> Self {
        Self { width, look: Look::Number(None) }
    }

    #[must_use]
    pub fn text(width: f32) -> Self {
        Self { width, look: Look::Text }
    }
}

/// What a field did this frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    Quiet,
    /// The typed text, finished.
    Typed(String),
    Dragged(f64),
    Stepped(f64),
}

/// A number field's value and how fast it drags, per point.
#[derive(Clone, Copy, Debug)]
pub struct Number {
    pub value: f64,
    pub speed: f64,
    pub whole: bool,
}

/// A number as fields show it: up to `places` decimals, no trailing zeros.
#[must_use]
pub fn show_number(v: f64, places: usize) -> String {
    // A small value keeps its leading digits rather than reading as 0.
    let places = if v != 0.0 && v.abs() < 0.1_f64.powi(places as i32) { places + 4 } else { places };
    let s = format!("{v:.places$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
    if s == "-0" || s.is_empty() { "0".into() } else { s.into() }
}

/// From this width a vector's field has its letter in it.
const LETTERED: f32 = 60.0;

/// The space at either side of the text in a field this wide.
fn pad(width: f32) -> f32 {
    if width < LETTERED { 3.0 } else { controls::PAD }
}

/// How many digits a number's field this wide holds, beside its letter when
/// it is one of `many`.
#[must_use]
pub fn letters(width: f32, many: bool) -> usize {
    let letter = if many && width >= LETTERED { 8.0 } else { 0.0 };
    ((width - 2.0 * pad(width) - letter) / 7.25).floor().max(2.0) as usize
}

/// `shown`, or in powers of ten when a field `letters` long can't hold it: a
/// number's sign and size are never cut off.
#[must_use]
pub fn fit_number(v: f64, shown: String, letters: usize) -> String {
    if shown.chars().count() <= letters {
        return shown;
    }
    // Fewer decimals first, while the whole part fits.
    let whole = format!("{v:.0}").chars().count();
    if v.abs() >= 1.0 && whole <= letters {
        return show_number(v, letters.saturating_sub(whole + 1));
    }
    (0..=3).rev().map(|p| format!("{v:.p$e}")).find(|s| s.chars().count() <= letters).unwrap_or(format!("{v:.0e}"))
}

impl Fields {
    /// The command for `key` was taken: the field shows the comp's value.
    pub fn taken(&mut self, key: &str) {
        self.edits.remove(key);
    }

    /// The value in `key` was refused, or doesn't read: it stays, with
    /// `why` under it.
    pub fn refused(&mut self, key: &str, why: String) {
        if let Some(e) = self.edits.get_mut(key) {
            e.from.clone_from(&e.text);
            e.error = Some(why);
        }
    }

    /// The error under `key`, if its last value was refused.
    #[must_use]
    pub fn error(&self, key: &str) -> Option<&str> {
        self.edits.get(key)?.error.as_deref()
    }

    /// Opens `key` for typing, with `text` in it.
    pub fn begin(&mut self, key: &str, text: String) {
        self.edits.insert(key.to_owned(), Edit { from: text.clone(), text, error: None, focus: true });
    }

    /// Whether `key` is being typed in, or holds a refused value.
    #[must_use]
    pub fn is_open(&self, key: &str) -> bool {
        self.edits.contains_key(key)
    }

    /// Forget everything: another comp opened.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// A compact title preview. Edit the full message, preserving line breaks
    /// and spaces. Paths, labels and numbers keep their single-line editor.
    pub fn message(&mut self, ui: &mut Ui, key: &str, name: &str, shown: &str, face: Face) -> (Out, egui::Response) {
        let Some(edit) = self.edits.get_mut(key) else {
            let preview = shown.replace("\r\n", "\n").replace(['\r', '\n'], " ↵ ");
            let r = self.at_rest(ui, key, name, &preview, face).on_hover_text("Edit title text. Enter adds a line.");
            if r.clicked() || r.gained_focus() {
                self.begin(key, shown.to_owned());
                ui.ctx().request_repaint();
            }
            return (Out::Quiet, r);
        };
        let id = ui.scope_id().with(("title message", key));
        let focused = ui.memory(|m| m.has_focus(id));
        let apply = focused
            && ui.input_mut(|i| {
                i.consume_key(Modifiers::COMMAND, Key::Enter) || i.consume_key(Modifiers::CTRL, Key::Enter)
            });
        let escape = ui.input(|i| i.key_pressed(Key::Escape));
        let r = ui
            .add(
                TextEdit::multiline(&mut edit.text)
                    .id(id)
                    .desired_width((face.width - 8.0).max(20.0))
                    .desired_rows(3)
                    .font(theme::mono()),
            )
            .accessible_name(name);
        if edit.focus {
            edit.focus = false;
            r.request_focus();
            let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            state
                .cursor
                .set_char_range(Some(CCursorRange::two(CCursor::default(), CCursor::new(edit.text.chars().count()))));
            state.store(ui.ctx(), id);
        }
        let clicked = ui
            .horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let apply = ui.small_button("Apply").clicked();
                ui.label(RichText::new("Ctrl+Enter applies · Esc cancels").small().color(token::MUTED));
                apply
            })
            .inner;
        if escape || clicked || apply || r.lost_focus() {
            r.surrender_focus();
            if !escape && edit.text != edit.from {
                let text = edit.text.replace("\r\n", "\n").replace('\r', "\n");
                return (Out::Typed(text), r);
            }
            if escape || edit.error.is_none() {
                self.edits.remove(key);
            }
        }
        (Out::Quiet, r)
    }

    /// Draws the field `key` showing `shown`, named `name` for assistive
    /// tools.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        key: &str,
        name: &str,
        shown: &str,
        face: Face,
        number: Option<Number>,
    ) -> (Out, egui::Response) {
        if self.edits.contains_key(key) {
            self.editing(ui, key, name, face, number)
        } else {
            self.resting(ui, key, name, shown, face, number)
        }
    }

    /// The field drawn at rest in its look.
    fn at_rest(&self, ui: &mut Ui, key: &str, name: &str, shown: &str, face: Face) -> egui::Response {
        let sense = egui::Sense::click_and_drag();
        if face.look == Look::Card {
            let text = RichText::new(if shown.is_empty() { " " } else { shown }).text_style(egui::TextStyle::Monospace);
            let button = egui::Button::new(text).sense(sense).truncate();
            let size = vec2(face.width, ui.spacing().interact_size.y);
            let r = ui.push_id(("field", key), |ui| {
                // Three numbers side by side need the room.
                ui.spacing_mut().button_padding.x *= 0.25;
                ui.add_sized(size, button)
            });
            return r.inner.accessible_name(name);
        }
        let size = vec2(face.width, ROW);
        let (cell, r) = ui.push_id(("field", key), |ui| ui.allocate_exact_size(size, sense)).inner;
        r.widget_info(|| {
            let mut info = egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), name);
            info.current_text_value = Some(shown.to_owned());
            info
        });
        if !ui.is_rect_visible(cell) {
            return r;
        }
        let at = controls::face_of(cell);
        let scrub = self.exact.as_ref().is_some_and(|(k, _)| k == key);
        let edge = match (scrub || r.has_focus(), r.hovered()) {
            (true, _) => Edge::Focus,
            (false, true) => Edge::Hover,
            (false, false) => Edge::Rest,
        };
        let p = ui.painter();
        if face.look != Look::Title || edge != Edge::Rest {
            controls::face(p, at, edge);
        }
        let (font, pad) = match face.look {
            Look::Title => (theme::bold(14.0), 4.0),
            _ => (theme::mono(), pad(face.width)),
        };
        let ink = if ui.is_enabled() { token::TEXT } else { token::MUTED };
        let mut room = at.width() - 2.0 * pad;
        let mut from = at.min.x + pad;
        if let Look::Number(Some(letter)) = face.look
            && face.width >= LETTERED
        {
            p.text(
                at.left_center() + vec2(5.0, 0.0),
                Align2::LEFT_CENTER,
                letter,
                FontId::proportional(10.0),
                token::MUTED,
            );
            room -= 8.0;
            from += 8.0;
        }
        let g = controls::elide(p, shown, font, ink, room);
        let x = if matches!(face.look, Look::Number(_)) { from + room - g.size().x } else { from };
        p.galley(egui::pos2(x, at.center().y - g.size().y / 2.0), g, ink);
        r
    }

    /// Not being typed in: a button with the value, which a click or Tab
    /// opens for typing and a drag changes.
    fn resting(
        &mut self,
        ui: &mut Ui,
        key: &str,
        name: &str,
        shown: &str,
        face: Face,
        number: Option<Number>,
    ) -> (Out, egui::Response) {
        let r = self.at_rest(ui, key, name, shown, face);
        if r.clicked() || r.gained_focus() {
            // Shown rounded, typed over whole.
            let text = number.map_or_else(|| shown.to_owned(), |n| show_number(n.value, 6));
            self.begin(key, text);
            ui.ctx().request_repaint();
            return (Out::Quiet, r);
        }
        let Some(n) = number else { return (Out::Quiet, r) };
        let r = r.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        let mut out = Out::Quiet;
        if r.dragged() {
            let slow = if ui.input(|i| i.modifiers.shift) { 0.1 } else { 1.0 };
            let at = match &self.exact {
                Some((k, v)) if k == key => *v,
                _ => n.value,
            };
            let d = r.drag_delta();
            let at = at + f64::from(d.x - d.y) * n.speed * slow;
            self.exact = Some((key.to_owned(), at));
            let v = if n.whole { at.round() } else { round_to(at, n.speed * 0.1) };
            if d != egui::Vec2::ZERO && v != n.value {
                out = Out::Dragged(v);
            }
        } else if r.drag_stopped() {
            self.exact = None;
        }
        (out, r)
    }

    fn editing(
        &mut self,
        ui: &mut Ui,
        key: &str,
        name: &str,
        face: Face,
        number: Option<Number>,
    ) -> (Out, egui::Response) {
        let id = ui.scope_id().with(("typing", key));
        let Some(edit) = self.edits.get_mut(key) else { unreachable!("only called for a field being typed in") };
        let focused = ui.memory(|m| m.has_focus(id));
        // Up, Down and the wheel step a number, before the text sees them.
        let mut steps = 0.0;
        if focused && number.is_some() {
            ui.input_mut(|i| {
                steps += i.count_and_consume_key(Modifiers::NONE, Key::ArrowUp) as f64;
                steps -= i.count_and_consume_key(Modifiers::NONE, Key::ArrowDown) as f64;
            });
        }
        let wrong = edit.error.is_some();
        let field = TextEdit::singleline(&mut edit.text).id(id);
        let r = if face.look == Look::Card {
            let size = vec2(face.width, ui.spacing().interact_size.y);
            ui.add_sized(size, field.font(egui::TextStyle::Monospace))
        } else {
            // The same place and size as at rest: nothing moves to be typed in.
            let (cell, _) = ui.allocate_exact_size(vec2(face.width, ROW), egui::Sense::hover());
            let at = controls::face_of(cell);
            controls::face(ui.painter(), at, if wrong { Edge::Error } else { Edge::Focus });
            let digits = matches!(face.look, Look::Number(_));
            let (font, pad) =
                if face.look == Look::Title { (theme::bold(14.0), 4.0) } else { (theme::mono(), pad(face.width)) };
            let ui = &mut ui.new_child(egui::UiBuilder::new().id_salt(("typing face", key)).max_rect(cell));
            ui.spacing_mut().interact_size.y = 0.0;
            let field = field
                .font(font)
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .clip_text(true)
                .align(if digits { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER });
            ui.put(at.shrink2(vec2(pad, 1.0)), field)
        };
        let r = r.accessible_name(name);
        if focused && number.is_some() && r.hovered() {
            ui.input_mut(|i| {
                for e in &i.events {
                    if let egui::Event::MouseWheel { delta, .. } = e
                        && delta.y != 0.0
                    {
                        steps += f64::from(delta.y.signum());
                    }
                }
                // The wheel is the field's, not the panel's scroll.
                i.smooth_scroll_delta = egui::Vec2::ZERO;
            });
        }
        if edit.focus {
            edit.focus = false;
            r.request_focus();
            let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            let all = CCursorRange::two(CCursor::default(), CCursor::new(edit.text.chars().count()));
            state.cursor.set_char_range(Some(all));
            state.store(ui.ctx(), id);
        }
        if let Some(n) = number.filter(|_| steps != 0.0) {
            let step = if n.whole { n.speed.max(1.0).round() } else { n.speed * 10.0 };
            let from = edit.text.trim().parse::<f64>().unwrap_or(n.value);
            let v = round_to(from + steps * step, n.speed * 0.1);
            edit.text = show_number(v, 6);
            edit.from.clone_from(&edit.text);
            edit.error = None;
            return (Out::Stepped(v), r);
        }
        if r.lost_focus() {
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                self.edits.remove(key);
            } else if edit.text != edit.from {
                return (Out::Typed(edit.text.clone()), r);
            } else if edit.error.is_none() {
                self.edits.remove(key);
            }
        }
        (Out::Quiet, r)
    }

    /// The error under `key`, drawn, if its last value was refused.
    pub fn show_error(&self, ui: &mut Ui, key: &str) {
        if let Some(e) = self.error(key) {
            ui.label(RichText::new(e).color(token::ERROR).small());
        }
    }
}

/// `v` to the nearest decimal place at or below `step`.
fn round_to(v: f64, step: f64) -> f64 {
    let places = (-step.abs().max(1e-9).log10()).ceil().clamp(0.0, 9.0) as i32;
    let k = 10f64.powi(places);
    (v * k).round() / k
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_show_without_trailing_zeros() {
        for (v, want) in [(1.0, "1"), (0.5, "0.5"), (0.18, "0.18"), (1.2346, "1.235"), (-0.0, "0"), (500.0, "500")] {
            assert_eq!(show_number(v, 3), want);
        }
        assert_eq!(show_number(0.0001, 3), "0.0001", "a small value doesn't read as 0");
    }

    #[test]
    fn a_long_number_keeps_its_sign_and_size() {
        let fit = |v: f64, n| fit_number(v, show_number(v, 4), n);
        assert_eq!(fit(0.25, 8), "0.25");
        assert_eq!(fit(1234.5678, 8), "1234.568");
        assert_eq!(fit(-123_456_789.0, 8), "-1.235e8");
        assert_eq!(fit(-0.000_012_345, 8), "-1.23e-5");
    }

    #[test]
    fn a_dragged_value_rounds_to_its_speed() {
        assert_eq!(round_to(0.123_456, 0.001), 0.123);
        assert_eq!(round_to(12.6, 1.0), 13.0);
    }
}
