// SPDX-License-Identifier: MIT OR Apache-2.0
//! The browser and the inspector's tabs (ui-design.md, Browser and
//! Inspector): each reads the app and hands back what to do.

use egui::{RichText, Ui};
use protostar_commands::LogEntry;
use serde_json::{Value as Json, json};

use crate::app::{App, sender_name};
use crate::ask::Ask;
use crate::footage;
use crate::graph::RecipeDrag;
use crate::keys::Action;
use crate::props::PropScene;
use crate::spaces::Names;
use crate::teach;
use crate::theme::{self, token};

/// The height from which Properties has room for a change to try.
const TEACHES: f32 = 620.0;
/// How tall the pane is when the small curve has room under the settings.
const ANIMATES: f32 = 400.0;

/// How long ago, in words.
fn ago(then: u64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    match now.saturating_sub(then) {
        0..60 => "just now".into(),
        s @ 60..3600 => format!("{} min ago", s / 60),
        s @ 3600..86400 => format!("{} h ago", s / 3600),
        s => format!("{} days ago", s / 86400),
    }
}

impl App {
    /// The recipes: each a card to click, or drag into the graph.
    pub(crate) fn recipes(&mut self, ui: &mut Ui, asks: &mut Vec<Ask>) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for r in self.session().recipes().usable() {
                let card = egui::Frame::new().fill(token::SURFACE_2).corner_radius(theme::RADIUS).inner_margin(8).show(
                    ui,
                    |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(&r.label).family(theme::semibold()));
                        ui.label(&r.summary);
                        if let Some(h) = &r.hint {
                            ui.label(RichText::new(h).small().color(token::MUTED));
                        }
                    },
                );
                // The whole card, over its labels: a click opens the
                // form, a drag carries the recipe into the graph.
                let id = ui.scope_id().with(("recipe", &r.id));
                let resp = ui
                    .interact(card.response.rect, id, egui::Sense::click_and_drag())
                    .on_hover_text("Click to use it, or drag it into the graph")
                    .accessible_name(format!("Use {}", r.label));
                resp.dnd_set_drag_payload(RecipeDrag(r.id.clone()));
                if resp.clicked() {
                    asks.push(Ask::Recipe { id: r.id.clone(), pos: None });
                }
            }
        });
    }

    /// Selection changes Properties without rerouting the Viewer. A direct Read
    /// can therefore look frozen while editing its downstream TimeOffset.
    fn offset_viewer(&mut self, ui: &mut Ui, id: protostar_graph::Id, asks: &mut Vec<Ask>) {
        let comp = self.session.comp();
        if !comp
            .node(id)
            .is_some_and(|n| n.ty.is("protostar.time-offset") && n.inputs.get("in").is_some_and(Option::is_some))
            || comp.viewer.wipe.on
            || self.viewer.peek.is_some()
            || self.session.previewed().is_some()
        {
            return;
        }
        let displayed = comp.viewer.slots.get(&self.viewer.shown.to_string());
        let message = if let Some(&seen) = displayed {
            let Some(g) = comp.level_of(id).and_then(|l| comp.graph_at(l).ok()) else { return };
            if seen == id || !g.nodes.contains_key(&seen) || g.upstream(seen).contains(&id) {
                return;
            }
            format!("Viewer shows {} without this offset.", comp.label(seen))
        } else {
            "This Viewer slot is empty.".to_owned()
        };
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(token::WARN, message);
            // Prefer a tab that already shows this result. Keep comparisons intact.
            let existing = comp.viewer.slots.iter().find(|(_, n)| **n == id).and_then(|(s, _)| s.parse::<u8>().ok());
            let tip = format!("Show {} in Viewer {}", comp.label(id), existing.unwrap_or(self.viewer.shown));
            if ui.small_button("View output").on_hover_text(tip).clicked() {
                if let Some(slot) = existing {
                    self.viewer.shown = slot;
                } else {
                    asks.push(Ask::View(id));
                }
            }
        });
    }

    /// The leading selected node's parameters, or the comp's settings.
    pub(crate) fn properties(&mut self, ui: &mut Ui, asks: &mut Vec<Ask>) {
        self.proposed(ui, asks);
        let probe = self.probed_colour();
        self.refresh_footage();
        match self.inspected() {
            Some(id) => {
                self.offset_viewer(ui, id, asks);
                let target = self.active();
                let scene = PropScene {
                    grain: Some(&self.viewer.grain),
                    comp: self.session.comp(),
                    registry: &self.registry,
                    recipes: self.session.recipes(),
                    frame: self.frame,
                    screen: self.screen.as_ref().map(|(_, s)| s),
                    probe,
                    footage: self.footage.as_ref().and_then(|(_, f)| f.as_ref()),
                    names: Names::of(&self.viewer, self.session.comp(), &self.found),
                    renders: Some((&self.renders, self.range())),
                    images: Some(&self.images),
                    target: target.as_ref(),
                    roto: Some(crate::props::RotoNow {
                        tool: &self.viewer.roto,
                        seen: self.session.comp().viewer.slots.get(&self.viewer.shown.to_string()).copied(),
                    }),
                };
                // What a setting does, open in a pane tall enough for it.
                let free = self.session.changesets().next().is_none();
                let room = ui.available_height();
                let told = self.props.explained.unwrap_or(room > TEACHES);
                if free && (room > ANIMATES || told) {
                    let quick = scene.comp.node(id).and_then(|n| self.registry.get(&n.ty)).map(|m| m.quick.as_slice());
                    let rows = crate::props::rows(&scene, id);
                    let touched = self.fields.focused.as_ref();
                    if let Some(t) = teach::suggest(scene.comp, &rows, quick.unwrap_or_default(), touched, self.frame) {
                        let frame = egui::Frame::new().inner_margin(egui::Margin { top: 8, ..Default::default() });
                        egui::Panel::bottom("teach me").resizable(false).frame(frame).show(ui, |ui| {
                            let open = teach::explain(ui, &t, told, asks);
                            if open != told {
                                self.props.explained = Some(open);
                            }
                        });
                    }
                }
                if ui.available_height() > ANIMATES
                    && let Some((node, param)) = self.animated(id)
                {
                    let all = crate::curves::curves(scene.comp, &[node]);
                    let of: Vec<_> = all.into_iter().filter(|c| c.param == param).collect();
                    if let Some(v) = scene.comp.node(node).and_then(|n| n.params.get(&param))
                        && !of.is_empty()
                    {
                        let frame =
                            egui::Frame::new().inner_margin(egui::Margin { top: 8, bottom: 2, ..Default::default() });
                        let n = v.keys().len();
                        let about =
                            format!("{} · {n} key{}", crate::props::humanize(&param), if n == 1 { "" } else { "s" });
                        egui::Panel::bottom("animation").resizable(false).frame(frame).show(ui, |ui| {
                            let mut open = !self.props.no_curve;
                            crate::controls::fold(ui, "Animation", &mut open, &about, false);
                            self.props.no_curve = !open;
                            if !open {
                                return;
                            }
                            let size = egui::vec2(ui.available_width(), 72.0);
                            let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                            let f = scene.comp.settings.frames;
                            asks.extend(crate::curves::small(ui, rect, &of, [f.first, f.last], self.frame));
                        });
                    }
                }
                self.props.ui(ui, &scene, id, &mut self.fields, asks);
                self.fields.bring = None;
            }
            None => {
                let s = self.session.comp().settings.clone();
                let colour = self.viewer.colour(&s.colour.config).ok();
                footage::settings(ui, &s, colour.as_ref(), &mut self.fields, asks);
            }
        }
    }

    /// The undo log, newest first, what was undone above it. A click shows
    /// an entry's changes.
    pub(crate) fn history(&mut self, ui: &mut Ui, asks: &mut Vec<Ask>) {
        let (log, redo) = self.session.log();
        ui.horizontal(|ui| {
            if ui.add_enabled(!log.is_empty(), egui::Button::new("Undo")).clicked() {
                asks.push(Ask::Act(Action::Undo));
            }
            if ui.add_enabled(!redo.is_empty(), egui::Button::new("Redo")).clicked() {
                asks.push(Ask::Act(Action::Redo));
            }
        });
        let mut open = self.history_open.clone();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if log.is_empty() && redo.is_empty() {
                ui.label(RichText::new("Nothing done yet.").color(token::MUTED));
            }
            // The redo stack's last is the next to redo, so it sits lowest.
            let undone = redo.iter().enumerate().map(|(i, e)| (e, true, redo.len() - i));
            let done = log.iter().enumerate().rev().map(|(i, e)| (e, false, log.len() - i));
            for (e, undone, steps) in undone.chain(done) {
                let is_open = open.as_ref() == Some(&e.undo);
                let colour = if undone { token::MUTED } else { token::TEXT };
                let r = ui
                    .horizontal(|ui| {
                        let r = ui.selectable_label(is_open, RichText::new(&e.label).color(colour));
                        ui.label(RichText::new(sender_name(&e.sender)).small().color(token::MUTED));
                        if let Some(t) = e.time {
                            ui.label(RichText::new(ago(t)).small().color(token::MUTED));
                        }
                        if undone {
                            ui.label(RichText::new("undone").small().color(token::MUTED));
                        }
                        r
                    })
                    .inner;
                if r.clicked() {
                    open = if is_open { None } else { Some(e.undo.clone()) };
                }
                if is_open {
                    entry(ui, e, undone, steps, asks);
                }
            }
        });
        self.history_open = open;
    }
}

/// An entry's changes, and the way back to it.
fn entry(ui: &mut Ui, e: &LogEntry, undone: bool, steps: usize, asks: &mut Vec<Ask>) {
    egui::Frame::new().fill(token::SURFACE_2).corner_radius(theme::RADIUS).inner_margin(6).show(ui, |ui| {
        ui.set_width(ui.available_width());
        const MOST: usize = 12;
        let ops = serde_json::to_value(&e.diff).unwrap_or(Json::Null);
        let ops = ops.as_array().cloned().unwrap_or_default();
        for op in ops.iter().take(MOST) {
            let path = op["path"].as_str().unwrap_or_default().trim_start_matches("/graph/nodes/").to_owned();
            let mut value = op.get("value").map(Json::to_string).unwrap_or_default();
            if value.chars().count() > 60 {
                value = value.chars().take(60).chain(['…']).collect();
            }
            let text = format!("{} {path} {value}", op["op"].as_str().unwrap_or_default());
            ui.label(RichText::new(text).font(theme::mono()).color(token::MUTED));
        }
        if ops.len() > MOST {
            ui.label(RichText::new(format!("and {} more", ops.len() - MOST)).color(token::MUTED));
        }
        let (text, cmd) = if undone { ("Redo to here", "redo") } else { ("Undo to here", "undo") };
        if ui.button(text).clicked() {
            asks.extend((0..steps).map(|_| Ask::send(json!({"cmd": cmd}))));
        }
    });
}
