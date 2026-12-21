// SPDX-License-Identifier: MIT OR Apache-2.0
//! What a change set changes (ui-design.md, Assistant; command-api.md,
//! Change sets): the staged copy against the comp as it was when the set
//! began, for its card and for the graph's ghosts.

use std::collections::BTreeSet;

use egui::{RichText, Ui};
use protostar_commands::ChangesetView;
use protostar_graph::{Comp, Graph, Id, Level, Node, ParamValue, Plain, Registry, Source};
use serde_json::json;

use crate::app::sender_name;
use crate::ask::Ask;
use crate::fields::show_number;
use crate::theme::{self, token};

/// A change set's differences, by node, at every level.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Changes {
    pub added: BTreeSet<Id>,
    pub removed: BTreeSet<Id>,
    /// Nodes in both with something other than their position changed.
    pub edited: BTreeSet<Id>,
    /// The inputs connected differently: node, input, and the new source.
    pub wires: Vec<(Id, String, Option<Source>)>,
    /// The card's lines.
    pub lines: Vec<String>,
    /// The settings changed on nodes in both, and what each was.
    pub params: Vec<(Id, String, Option<ParamValue>)>,
    /// The inputs changed on nodes in both, and what each was.
    pub inputs: Vec<(Id, String, Option<Source>)>,
    /// The lines that aren't about `params`.
    pub rest: Vec<String>,
}

/// Every node of `g` and the groups in it.
fn nodes(g: &Graph) -> Vec<(Id, &Node)> {
    let mut out: Vec<(Id, &Node)> = g.nodes.iter().map(|(i, n)| (*i, n)).collect();
    for (_, inner) in g.groups() {
        out.extend(inner.nodes.iter().map(|(i, n)| (*i, n)));
    }
    out
}

fn show_plain(v: &Plain) -> String {
    match v {
        Plain::Bool(b) => if *b { "on" } else { "off" }.into(),
        Plain::Str(s) => format!("“{s}”"),
        Plain::List(items) if v.numbers().is_none() => format!("{} items", items.len()),
        Plain::Map(_) => "…".into(),
        _ => v.numbers().unwrap_or_default().iter().map(|x| show_number(*x, 4)).collect::<Vec<_>>().join(" "),
    }
}

fn show_value(v: Option<&ParamValue>) -> String {
    match v {
        None => "nothing".into(),
        Some(ParamValue::Const(p)) => show_plain(p),
        Some(ParamValue::Expr(e)) => format!("= {e}"),
        Some(v) => {
            let n = v.keys().len();
            format!("{n} key{}", if n == 1 { "" } else { "s" })
        }
    }
}

/// `after` against `before`.
#[must_use]
pub fn between(before: &Comp, after: &Comp, registry: &Registry) -> Changes {
    let mut c = Changes::default();
    // Which lines are about a setting.
    let mut settings = BTreeSet::new();
    let (old, new) = (nodes(&before.graph), nodes(&after.graph));
    let name = |comp: &Comp, id: Id| comp.node(id).map_or_else(|| id.to_string(), |n| n.name.clone());
    let source = |comp: &Comp, s: Option<&Source>| match s {
        None => "nothing".to_owned(),
        Some(s) if s.port == "out" => name(comp, s.node),
        Some(s) => format!("{}.{}", name(comp, s.node), s.port),
    };
    for (id, n) in &new {
        let label = registry.get(&n.ty).map_or_else(|| n.ty.id.clone(), |m| m.label.clone());
        let Some((_, was)) = old.iter().find(|(i, _)| i == id) else {
            c.added.insert(*id);
            // A new group's own nodes come with it.
            let inside = matches!(after.level_of(*id), Some(Level::In(g)) if !old.iter().any(|(i, _)| *i == g));
            if !inside {
                c.lines.push(format!("Add {} ({label})", n.name));
            }
            c.wires.extend(n.inputs.iter().filter(|(_, s)| s.is_some()).map(|(i, s)| (*id, i.clone(), s.clone())));
            continue;
        };
        let first = c.lines.len();
        if was.name != n.name {
            c.lines.push(format!("Rename {} to {}", was.name, n.name));
        }
        if was.disabled != n.disabled {
            c.lines.push(format!("Turn {} {}", n.name, if n.disabled { "off" } else { "on" }));
        }
        let inputs: BTreeSet<&String> = was.inputs.keys().chain(n.inputs.keys()).collect();
        for i in inputs {
            let (a, b) = (was.inputs.get(i).and_then(Option::as_ref), n.inputs.get(i).and_then(Option::as_ref));
            if a != b {
                c.lines.push(format!("{}.{i}: {} → {}", n.name, source(before, a), source(after, b)));
                c.wires.push((*id, i.clone(), b.cloned()));
                c.inputs.push((*id, i.clone(), a.cloned()));
            }
        }
        let params: BTreeSet<&String> = was.params.keys().chain(n.params.keys()).collect();
        for p in params {
            let (a, b) = (was.params.get(p), n.params.get(p));
            if a != b {
                c.params.push((*id, p.clone(), a.cloned()));
                settings.insert(c.lines.len());
                c.lines.push(format!("{}.{p}: {} → {}", n.name, show_value(a), show_value(b)));
            }
        }
        if was.time != n.time {
            c.lines.push(format!("Retime {}", n.name));
        }
        if was.knobs != n.knobs || was.looks != n.looks {
            c.lines.push(format!("Change {}'s knobs or looks", n.name));
        }
        if c.lines.len() > first {
            c.edited.insert(*id);
        } else if was.pos != n.pos {
            c.lines.push(format!("Move {}", n.name));
        }
    }
    for (id, n) in &old {
        if !new.iter().any(|(i, _)| i == id) {
            c.removed.insert(*id);
            c.lines.push(format!("Remove {}", n.name));
        }
    }
    if before.settings != after.settings {
        c.lines.push("Change the comp's settings".into());
    }
    if before.viewer != after.viewer {
        c.lines.push("Change the viewer's slots or wipe".into());
    }
    c.rest = c.lines.iter().enumerate().filter(|(i, _)| !settings.contains(i)).map(|(_, l)| l.clone()).collect();
    c
}

/// How a change set's card stands.
#[derive(Clone, Copy, Debug)]
pub struct CardLook {
    /// Its ghosts are in the graph.
    pub shown: bool,
    /// The viewer wipes the comp against it.
    pub preview: bool,
    /// A step of a guided exercise: skipped or done by hand, not discarded.
    pub step: bool,
}

/// How many lines a card has before the rest fold away.
const LINES: usize = 6;

/// Compare, Apply and Discard: what is done with a proposal, the same
/// wherever one shows. A step of a guided exercise is skipped, or done by
/// hand.
pub fn decide(ui: &mut Ui, id: &str, comparing: bool, step: bool, asks: &mut Vec<Ask>) {
    ui.horizontal_wrapped(|ui| {
        if ui.available_width() < 210.0 {
            // The three stay on a line.
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.spacing_mut().button_padding.x = 6.0;
        }
        let tip = "Show the comp and the proposal either side of a line in the viewer (Esc to stop)";
        let compare = egui::Button::selectable(comparing, "Compare").frame_when_inactive(true);
        if ui.add(compare).on_hover_text(tip).clicked() {
            asks.push(Ask::ShowChangeset(id.to_owned()));
            asks.push(Ask::send(json!({"cmd": "changeset.preview", "changeset": id, "on": !comparing})));
        }
        if ui.add(theme::main_button("Apply")).on_hover_text("Put it into the comp, as one undo step").clicked() {
            asks.push(Ask::send(json!({"cmd": "changeset.accept", "changeset": id})));
        }
        let (text, tip) =
            if step { ("Skip", "Leave this step out") } else { ("Discard", "Drop it: the comp stays as it is") };
        if ui.button(text).on_hover_text(tip).clicked() {
            asks.push(Ask::send(json!({"cmd": "changeset.reject", "changeset": id})));
        }
        if step && ui.button("I'll do it").on_hover_text("Do this step by hand instead").clicked() {
            asks.push(Ask::ByHand(id.to_owned()));
        }
    });
}

/// A change set's card: what it changes, and what to do with it.
pub fn card(ui: &mut Ui, set: &ChangesetView<'_>, changes: &Changes, look: CardLook, asks: &mut Vec<Ask>) {
    let CardLook { shown, preview, step } = look;
    let line = if shown { token::STAGED.gamma_multiply(0.6) } else { token::LINE };
    egui::Frame::new()
        .fill(token::SURFACE_1)
        .stroke(egui::Stroke::new(1.0, line))
        .corner_radius(theme::RADIUS)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(set.label).family(theme::semibold()).color(token::STAGED));
                ui.label(RichText::new(sender_name(set.owner)).color(token::MUTED));
            });
            if changes.lines.is_empty() {
                ui.label(RichText::new("Nothing changed yet.").color(token::MUTED));
            }
            let id = egui::Id::unique(("every line of", set.id));
            let mut all = ui.data(|d| d.get_temp(id)).unwrap_or(false);
            let folds = changes.lines.len() > LINES + 1;
            let few = if folds && !all { LINES } else { changes.lines.len() };
            for l in &changes.lines[..few] {
                ui.add(egui::Label::new(l).wrap());
            }
            if folds {
                let text = if all { "Show fewer".to_owned() } else { format!("Show all {}", changes.lines.len()) };
                if ui.link(text).clicked() {
                    all = !all;
                    ui.data_mut(|d| d.insert_temp(id, all));
                }
            }
            ui.add_space(2.0);
            decide(ui, set.id, preview, step, asks);
            if !shown && ui.link("Show in the graph").clicked() {
                asks.push(Ask::ShowChangeset(set.id.to_owned()));
            }
        });
}
