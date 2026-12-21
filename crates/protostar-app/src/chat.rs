// SPDX-License-Identifier: MIT OR Apache-2.0
//! The Assistant tab (ui-design.md, Assistant): the chat, the proposals'
//! cards, the question before a paid call, and where the artist writes.
//! [`crate::assistant`] does the work.

use egui::text::LayoutJob;
use egui::{Color32, Key, KeyboardShortcut, Modifiers, RichText, TextFormat, Ui};
use serde_json::json;

use crate::app::App;
use crate::ask::Ask;
use crate::assistant::{Checks, NEXT, SENDER, Said, Went};
use crate::changes;
use crate::claude::{self, MODELS, Secret, dollars};
use crate::fields::show_number;
use crate::theme::{self, token};

/// How long a Just do it summary's list gets.
const LINES: usize = 12;

/// Text as the model writes it: `**bold**` and `` `code` `` shown as such.
fn prose(text: &str, colour: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    let body = egui::FontId::proportional(theme::UI_SIZE);
    let (bold, mono) = (egui::FontId::new(theme::UI_SIZE, theme::semibold()), theme::mono());
    let mut rest = text;
    let mut add = |s: &str, font: &egui::FontId| job.append(s, 0.0, TextFormat::simple(font.clone(), colour));
    while let Some(i) = rest.find(['*', '`']) {
        let mark = if rest[i..].starts_with("**") { "**" } else { &rest[i..=i] };
        let inside = &rest[i + mark.len()..];
        // A mark that doesn't close, or a lone star, is itself.
        let end = if mark == "*" { None } else { inside.find(mark).filter(|e| *e > 0) };
        let Some(end) = end else {
            add(&rest[..i + mark.len()], &body);
            rest = inside;
            continue;
        };
        add(&rest[..i], &body);
        add(&inside[..end], if mark == "**" { &bold } else { &mono });
        rest = &inside[end + mark.len()..];
    }
    add(rest, &body);
    job
}

fn card<R>(ui: &mut Ui, line: Color32, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(token::SURFACE_2)
        .stroke(egui::Stroke::new(1.0, line))
        .corner_radius(theme::RADIUS)
        .inner_margin(8)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text).color(token::MUTED)
}

/// A run of checks: a failure is a button that goes to it, and what passed
/// is listed for the group's latest run only.
fn checks(ui: &mut Ui, c: &Checks, latest: bool, asks: &mut Vec<Ask>) {
    let worst = c.badge().1;
    let line = [token::OK, token::WARN, token::ERROR][usize::from(worst.min(2))];
    card(ui, line, |ui| {
        let failing = c.checks.iter().filter(|c| c.measured && !c.pass && c.severity != "info").count();
        let unmeasured = c.unmeasured();
        let sum = match (failing, unmeasured) {
            (0, 0) => "all pass".to_owned(),
            (0, n) => format!("{n} of {} not measured", c.checks.len()),
            (n, 0) => format!("{n} of {} fail", c.checks.len()),
            (n, m) => format!("{n} of {} fail, {m} not measured", c.checks.len()),
        };
        ui.label(RichText::new(format!("Checks on {}: {sum}", c.name)).family(theme::semibold()));
        for k in &c.checks {
            let value = show_number(k.value, 4);
            if !k.measured {
                ui.label(muted(format!("? {} · not measured", k.label)));
                if let Some(h) = &k.hint {
                    ui.label(muted(h).small());
                }
                continue;
            }
            if k.pass {
                if latest {
                    ui.label(muted(format!("✓ {} · {value}", k.label)));
                }
                continue;
            }
            let colour = match k.severity.as_str() {
                "error" => token::ERROR,
                "warning" => token::WARN,
                _ => token::MUTED,
            };
            let at = k.frame.map(|f| format!(" · frame {f}")).unwrap_or_default();
            let text = RichText::new(format!("✗ {} · {value}{at}", k.label)).color(colour);
            let go = egui::Button::new(text).wrap();
            let r = ui.add_enabled(k.frame.is_some(), go).on_hover_text("Show it in the viewer");
            if r.clicked()
                && let Some(frame) = k.frame
            {
                asks.push(Ask::Look { group: c.group, frame, region: k.region, changeset: c.changeset.clone() });
            }
            if let Some(h) = &k.hint {
                ui.label(muted(h).small());
            }
        }
    });
}

impl App {
    /// The Assistant tab.
    pub(crate) fn assistant_tab(&mut self, ui: &mut Ui, asks: &mut Vec<Ask>) {
        let ctx = ui.ctx().clone();
        self.find_key(&ctx);
        egui::Panel::bottom("assistant input")
            .resizable(false)
            .frame(egui::Frame::new().inner_margin(egui::Margin { top: 6, ..Default::default() }))
            .show(ui, |ui| {
                if self.assistant.question().is_some() {
                    self.paid_call(ui);
                } else if self.assistant.key == Some(None) && !self.assistant.busy() {
                    self.key_form(ui);
                }
                self.writing(ui);
            });
        egui::ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
            self.said(ui, asks);
            self.proposals(ui, asks);
            if self.assistant.step_answered && !self.assistant.busy() && !self.session.just_do_it {
                if ui.button("Next step").on_hover_text("Ask the assistant to go on").clicked() {
                    self.tell_assistant(NEXT, &ctx);
                }
            } else if self.assistant.unanswered()
                && ui.button("Try again").on_hover_text("Send what wasn't answered").clicked()
            {
                self.try_again(&ctx);
            }
        });
    }

    fn said(&mut self, ui: &mut Ui, asks: &mut Vec<Ask>) {
        if self.assistant.said.is_empty() && self.session.changesets().next().is_none() {
            ui.label(muted(
                "Ask for a change, or ask how something works. What the assistant does waits here as a proposal \
                 until you accept it. An agent of your own can work on this comp too: point it at protostar mcp.",
            ));
        }
        let last = self.session.log().0.last().map(|e| e.undo.clone());
        let mut undo = false;
        for (i, s) in self.assistant.said.iter().enumerate() {
            match s {
                Said::Artist { text, context } => {
                    ui.add_space(6.0);
                    card(ui, token::LINE, |ui| {
                        ui.label(text);
                        if !context.is_empty() {
                            ui.label(muted(context.join(" · ")).small());
                        }
                    });
                }
                Said::Text(t) => {
                    ui.label(prose(t, token::TEXT));
                }
                Said::Note(t) => {
                    ui.label(prose(t, token::MUTED));
                }
                Said::Tool { name, went } => {
                    let words = name.replace('_', " ");
                    match went {
                        Went::Running => ui.label(muted(format!("… {words}")).small()),
                        Went::Well => ui.label(muted(format!("✓ {words}")).small()),
                        Went::Badly(why) => {
                            ui.label(RichText::new(format!("✗ {words}: {why}")).small().color(token::WARN))
                        }
                    };
                }
                Said::Checks(c) => {
                    let again = |s: &Said| matches!(s, Said::Checks(d) if d.group == c.group);
                    checks(ui, c, !self.assistant.said[i + 1..].iter().any(again), asks);
                }
                Said::Did { undo: id, lines } => card(ui, token::STAGED, |ui| {
                    ui.label(RichText::new("Done").family(theme::semibold()).color(token::STAGED));
                    for l in lines.iter().take(LINES) {
                        ui.label(l);
                    }
                    if lines.len() > LINES {
                        ui.label(muted(format!("and {} more", lines.len() - LINES)));
                    }
                    // Only the latest thing done can be undone by itself.
                    let can = id.is_some() && *id == last;
                    if ui.add_enabled(can, egui::Button::new("Undo")).clicked() {
                        undo = true;
                    }
                }),
                Said::Event(t) => {
                    ui.label(muted(t).italics());
                }
                Said::Trouble(f) => {
                    ui.label(RichText::new(&f.text).color(token::ERROR));
                    if let Some(h) = f.hint.as_ref().filter(|h| !h.is_empty()) {
                        ui.label(muted(h));
                    }
                }
            }
        }
        if undo {
            self.undo_did();
        }
    }

    /// The open change sets' cards: the assistant's, and any other agent's.
    fn proposals(&self, ui: &mut Ui, asks: &mut Vec<Ask>) {
        let shown = self.shown_changeset();
        let preview = self.session.previewed().map(|c| c.id.to_owned());
        for set in self.session.changesets() {
            let Some((_, c)) = self.changes.get(set.id) else { continue };
            let look = changes::CardLook {
                shown: shown.as_deref() == Some(set.id),
                preview: preview.as_deref() == Some(set.id),
                step: set.owner == SENDER && !self.session.just_do_it,
            };
            changes::card(ui, &set, c, look, asks);
        }
    }

    /// The question before a paid call.
    fn paid_call(&mut self, ui: &mut Ui) {
        let Some(q) = self.assistant.question() else { return };
        let ctx = ui.ctx().clone();
        let limit = self.layout.message_limit;
        card(ui, token::ACCENT, |ui| {
            let what = if q.call == 1 { "Send this to" } else { "Go on with" };
            ui.label(RichText::new(format!("{what} {}?", q.model.label)).family(theme::semibold()));
            ui.label(format!("About {}, at most {}.", dollars(q.cost.likely), dollars(q.cost.most)));
            let first = "Your message, the comp's graph and the frames the assistant looks at go to Anthropic.";
            let more = format!("Call {} of this message. This chat so far: {}.", q.call, dollars(self.assistant.spent));
            ui.label(muted(if q.call == 1 { first } else { &more }).small());
            ui.horizontal_wrapped(|ui| {
                if ui.button("Send").clicked() {
                    self.agree(None, &ctx);
                }
                // The limit always covers the call being asked about.
                let up_to = dollars(limit.max(q.cost.most));
                let text = format!("Allow up to {up_to}");
                let hint = format!("Send, and don't ask again for this message until it has cost {up_to}");
                if ui.button(text).on_hover_text(hint).clicked() {
                    self.agree(Some(limit), &ctx);
                }
                if ui.button("Cancel").clicked() {
                    self.stop_assistant();
                }
            });
        });
    }

    /// Shown when there is no key.
    pub(crate) fn key_form(&mut self, ui: &mut Ui) {
        let mut save = false;
        card(ui, token::LINE, |ui| {
            ui.label(RichText::new("The assistant runs on the Claude API").family(theme::semibold()));
            ui.label("Sign in with the command ant auth login, or paste an API key from the Claude Console.");
            let field = egui::TextEdit::singleline(&mut self.assistant.typed_key)
                .password(true)
                .hint_text("API key")
                .desired_width(f32::INFINITY);
            let r = ui.add(field);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::PasswordInput, true, "API key"));
            save = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            ui.horizontal(|ui| {
                save |= ui.button("Save the key").clicked();
                if ui.button("Look again").on_hover_text("After signing in").clicked() {
                    self.find_key_again();
                }
            });
            ui.label(muted("It is kept in this system's credential store, never in a comp.").small());
            if let Some(e) = &self.assistant.key_trouble {
                ui.label(RichText::new(e).color(token::ERROR));
            }
        });
        if save && !self.assistant.typed_key.trim().is_empty() {
            let key = Secret::new(&std::mem::take(&mut self.assistant.typed_key));
            self.assistant.key_trouble = claude::save_key(&key).err();
            self.find_key_again();
        }
    }

    /// The chips, the box to write in, and the row of settings under it.
    fn writing(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let chips = self.chips();
        if chips.iter().any(|c| !self.assistant.without.contains(&c.0)) {
            ui.horizontal_wrapped(|ui| {
                for (chip, text, _) in &chips {
                    if self.assistant.without.contains(chip) {
                        continue;
                    }
                    let b = egui::Button::new(RichText::new(format!("{text}  ×")).small().color(token::STAGED));
                    if ui.add(b).on_hover_text("The assistant is told this. Click to leave it out.").clicked() {
                        self.assistant.without.insert(*chip);
                    }
                }
            });
        }
        let busy = self.assistant.busy();
        let newline = KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter);
        let field = egui::TextEdit::multiline(&mut self.assistant.draft)
            .hint_text("Ask for a change, or how something works")
            .desired_rows(2)
            .desired_width(f32::INFINITY)
            .return_key(newline);
        let r = ui.add(field);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MultilineTextInput, true, "Message"));
        let mut send = r.has_focus() && ui.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.any());
        ui.horizontal_wrapped(|ui| {
            if busy {
                if ui.button("Stop").on_hover_text("What is staged stays staged").clicked() {
                    self.stop_assistant();
                }
            } else {
                let ready = !self.assistant.draft.trim().is_empty() && self.assistant.key != Some(None);
                send |= ui.add_enabled(ready, egui::Button::new("Ask")).clicked();
            }
            self.assistant_settings(ui);
            if self.assistant.spent > 0.0 {
                ui.label(muted(dollars(self.assistant.spent)).small()).on_hover_text("What this chat has cost");
            }
        });
        if send && !busy && self.assistant.key != Some(None) && !self.assistant.draft.trim().is_empty() {
            let text = std::mem::take(&mut self.assistant.draft);
            self.tell_assistant(&text, &ctx);
        }
    }

    fn assistant_settings(&mut self, ui: &mut Ui) {
        let now = claude::model(&self.layout.model);
        let mut saved = false;
        let mut new_chat = false;
        ui.menu_button(now.label, |ui| {
            for m in &MODELS {
                if ui.radio(m.id == now.id, m.label).on_hover_text(m.about).clicked() {
                    self.layout.model = m.id.to_owned();
                    saved = true;
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                let l = ui.label("Fix rounds");
                let d = egui::DragValue::new(&mut self.layout.fix_rounds).range(0..=10);
                let hint = "How often it may tune a recipe against its checks, for each message";
                saved |= ui.add(d).labelled_by(l.id).on_hover_text(hint).changed();
            });
            ui.horizontal(|ui| {
                let l = ui.label("Most for one message");
                let d = egui::DragValue::new(&mut self.layout.message_limit).range(0.05..=50.0).speed(0.05).prefix("$");
                let hint = "What Allow lets a message cost before it asks again";
                saved |= ui.add(d).labelled_by(l.id).on_hover_text(hint).changed();
            });
            ui.separator();
            if let Some(Some(from)) = self.assistant.key {
                ui.label(muted(format!("Paid with {from}")).small());
                if from == claude::SAVED && ui.button("Forget the saved key").clicked() {
                    self.assistant.key_trouble = claude::forget_key().err();
                    self.find_key_again();
                }
            }
        });
        if !self.assistant.said.is_empty() && ui.button("New chat").clicked() {
            new_chat = true;
        }
        if saved {
            self.save_layout();
        }
        if new_chat {
            self.new_chat();
        }
    }

    /// What becomes of an agent's edits, in the header: they wait to be
    /// reviewed, or are applied as they come. Only a choice in the menu
    /// changes it.
    pub(crate) fn edit_policy(&mut self, ui: &mut Ui) {
        let auto = self.session.just_do_it;
        let now = if auto { "Automatic" } else { "Review" };
        let ink = if auto { token::WARN } else { token::STAGED };
        let text = RichText::new(format!("AI edits · {now}     ")).color(ink);
        let r = ui.add(egui::Button::new(text).frame_when_inactive(false));
        r.widget_info(|| {
            let mut info = egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "AI edits");
            info.current_text_value = Some(if auto { APPLY } else { REVIEW }.to_owned());
            info
        });
        crate::controls::caret(ui.painter(), r.rect.right_center() - egui::vec2(12.0, 0.0), ink);
        egui::Popup::menu(&r).show(|ui| {
            ui.set_width(290.0);
            for (to, name, about) in [
                (false, REVIEW, "Approve each change before it is applied."),
                (true, APPLY, "New edits can change your comp immediately."),
            ] {
                let on = auto == to;
                let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 44.0), egui::Sense::click());
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, name));
                let p = ui.painter();
                if r.hovered() || r.has_focus() {
                    p.rect_filled(rect, theme::RADIUS, token::SURFACE_2);
                }
                let left = rect.min + egui::vec2(28.0, 5.0);
                if on {
                    let c = rect.min + egui::vec2(14.0, 13.0);
                    let tick = vec![c + egui::vec2(-4.0, 0.0), c + egui::vec2(-1.0, 3.5), c + egui::vec2(5.0, -4.0)];
                    p.add(egui::Shape::line(tick, egui::Stroke::new(1.5, token::ACCENT)));
                }
                p.text(left, egui::Align2::LEFT_TOP, name, theme::bold(theme::UI_SIZE), token::TEXT);
                let about_at = left + egui::vec2(0.0, 18.0);
                let g = crate::controls::elide(p, about, egui::FontId::proportional(11.0), token::MUTED, 255.0);
                p.galley(about_at, g, token::MUTED);
                if r.on_hover_text(about).clicked() {
                    self.session.just_do_it = to;
                    ui.close();
                }
            }
        });
        r.on_hover_text(if auto {
            "Agents' edits change your comp as they are made, each turn one undo step"
        } else {
            "Agents' edits wait for you to apply them"
        });
    }

    /// The artist will do a proposal's work by hand.
    pub(crate) fn by_hand(&mut self, id: &str) {
        let label = self.session.changesets().find(|c| c.id == id).map(|c| c.label.to_owned()).unwrap_or_default();
        if self.receive(json!({"cmd": "changeset.reject", "changeset": id}), "ui")["ok"] == json!(true) {
            self.answered(id, &label, "will do this by hand instead:");
        }
    }
}

/// The two ways an agent's edits are taken.
pub(crate) const REVIEW: &str = "Review changes";
pub(crate) const APPLY: &str = "Apply automatically";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_become_fonts_and_stray_ones_stay() {
        let text = |s: &str| prose(s, token::TEXT).text;
        assert_eq!(text("Raise **Clip black** to `0.1`."), "Raise Clip black to 0.1.");
        assert_eq!(text("2 * 3 and `open"), "2 * 3 and `open");
        assert_eq!(text("****"), "****");
        assert_eq!(prose("a **b** c", token::TEXT).sections.len(), 3);
    }
}
