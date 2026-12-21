// SPDX-License-Identifier: MIT OR Apache-2.0
//! Teaching in Properties (ui-design.md, Properties; ADR 0064): the
//! proposal that waits, with what each setting was and would be, and what a
//! setting does, with a change of it to try. Both are change sets: nothing
//! reaches the comp until Apply, and then as one undo step. A change to try
//! comes from the setting itself, so it needs no key and costs nothing.

use std::collections::BTreeSet;

use egui::{Rect, RichText, Sense, Ui, vec2};
use protostar_commands::ChangesetView;
use protostar_graph::manifest::{ParamSpec, ParamType};
use protostar_graph::{Comp, Id, Level, ParamValue, Plain, Registry};
use serde_json::{Value as Json, json};

use crate::app::{App, sender_name};
use crate::ask::Ask;
use crate::changes::Changes;
use crate::fields::show_number;
use crate::icons::Kind;
use crate::props::{Row, humanize};
use crate::theme::{self, token};

/// How many settings a proposal shows in full.
const MOST: usize = 4;

/// A value as the panel writes it: a colour whose red, green and blue agree
/// is one number, when that says the whole difference.
fn pair(before: Option<&Plain>, after: Option<&Plain>) -> (String, String) {
    let numbers = |v: Option<&Plain>| v.and_then(Plain::numbers);
    let grey = |n: &[f64]| n.len() == 4 && n[0] == n[1] && n[1] == n[2];
    let one = match (numbers(before), numbers(after)) {
        (Some(a), Some(b)) => grey(&a) && grey(&b) && a[3] == b[3],
        _ => false,
    };
    let show = |v: Option<&Plain>| match v {
        None => "not set".to_owned(),
        Some(Plain::Bool(b)) => if *b { "on" } else { "off" }.into(),
        Some(Plain::Str(s)) => s.clone(),
        Some(v) => match v.numbers() {
            Some(n) if one => show_number(n[0], 3),
            Some(n) => n.iter().map(|x| show_number(*x, 3)).collect::<Vec<_>>().join("  "),
            None => "changed".into(),
        },
    };
    (show(before), show(after))
}

/// What the proposal's panel reads.
#[derive(Debug)]
pub struct Scene<'a> {
    pub comp: &'a Comp,
    pub registry: &'a Registry,
    pub set: &'a ChangesetView<'a>,
    pub changes: &'a Changes,
    pub frame: f64,
    /// Which of how many wait.
    pub at: (usize, usize),
    /// The viewer compares it now.
    pub comparing: bool,
    /// The node in the viewer, when this doesn't change its picture.
    pub unseen: Option<&'a str>,
}

/// Whether the comp has, where this proposal changes it, something else
/// than when it was made.
fn overtaken(s: &Scene<'_>) -> bool {
    let param = |(id, name, was): &(Id, String, Option<ParamValue>)| {
        s.comp.node(*id).is_none_or(|n| n.params.get(name) != was.as_ref())
    };
    let input = |(id, name, was): &(Id, String, Option<protostar_graph::Source>)| {
        s.comp.node(*id).is_none_or(|n| n.inputs.get(name).and_then(Option::as_ref) != was.as_ref())
    };
    s.changes.params.iter().any(param) || s.changes.inputs.iter().any(input)
}

/// The proposal that waits: what it changes, and what to do with it.
pub fn proposal(ui: &mut Ui, s: &Scene<'_>, asks: &mut Vec<Ask>) -> Option<i64> {
    let mut turn = None;
    let frame = egui::Frame::new()
        .fill(token::SURFACE_1)
        .stroke(egui::Stroke::new(1.0, token::STAGED.gamma_multiply(0.6)))
        .corner_radius(theme::RADIUS)
        .inner_margin(10);
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new("Changes to review").family(theme::semibold()).color(token::STAGED));
            let by = if s.set.owner == "ui" { String::new() } else { format!("by {}", sender_name(s.set.owner)) };
            if !by.is_empty() {
                ui.label(RichText::new(by).color(token::MUTED));
            }
            let (i, n) = s.at;
            if n > 1 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("›").on_hover_text("The next proposal").clicked() {
                        turn = Some(1);
                    }
                    ui.label(RichText::new(format!("{} of {n}", i + 1)).color(token::MUTED));
                    if ui.small_button("‹").on_hover_text("The one before").clicked() {
                        turn = Some(-1);
                    }
                });
            }
        });
        ui.spacing_mut().item_spacing.y = 4.0;
        let label = egui::Label::new(RichText::new(s.set.label).color(token::MUTED)).truncate();
        ui.add(label).on_hover_text(s.set.label);
        values(ui, s);
        warnings(ui, s);
        ui.add_space(2.0);
        crate::changes::decide(ui, s.set.id, s.comparing, false, asks);
        // Why, for who wants it: what is to be decided comes first.
        let id = egui::Id::unique("what to look for");
        let mut open = ui.data(|d| d.get_temp(id)).unwrap_or(false);
        crate::controls::fold(ui, "What to look for", &mut open, "", false);
        ui.data_mut(|d| d.insert_temp(id, open));
        if open {
            look_for(ui, s);
        }
    });
    turn
}

/// Each setting it changes, on a line: what it is, and what it would be, at
/// the frame.
fn values(ui: &mut Ui, s: &Scene<'_>) {
    for (id, name, _) in s.changes.params.iter().take(MOST) {
        let Some(node) = s.set.staged.node(*id) else { continue };
        let m = s.registry.get(&node.ty);
        let spec = m.and_then(|m| m.param(name));
        let label = spec.and_then(|p| p.label.clone()).unwrap_or_else(|| humanize(name));
        let now = |c: &Comp| c.value_at(s.registry, *id, name, s.frame).ok();
        let (before, after) = (now(s.comp), now(s.set.staged));
        let (a, b) = pair(before.as_ref(), after.as_ref());
        let keyed = |c: &Comp| c.node(*id).and_then(|n| n.params.get(name)).is_some_and(|v| !v.keys().is_empty());
        let when = if keyed(s.comp) || keyed(s.set.staged) { format!(" at frame {}", s.frame) } else { String::new() };
        let line = ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let kind = Kind::of(&node.ty.id, m.map_or("", |m| m.category.as_str()));
            let (r, _) = ui.allocate_exact_size(vec2(16.0, 20.0), Sense::hover());
            kind.draw(ui.painter(), Rect::from_center_size(r.center(), vec2(14.0, 14.0)), kind.colour());
            ui.label(RichText::new(format!("{} · {label}", node.name)).family(theme::semibold()));
            let value = |ui: &mut Ui, v: &str, colour| {
                ui.label(RichText::new(v).font(egui::FontId::monospace(13.0)).color(colour));
            };
            value(ui, &a, token::TEXT);
            ui.label(RichText::new("→").color(token::MUTED));
            value(ui, &b, token::STAGED);
        });
        line.response.on_hover_text(format!("{a} now, {b} proposed{when}"));
        if a == b {
            ui.label(RichText::new("The same at this frame: it differs at others.").small().color(token::MUTED));
        }
    }
    let more = s.changes.params.len().saturating_sub(MOST) + s.changes.rest.len().saturating_sub(MOST);
    for l in s.changes.rest.iter().take(MOST) {
        ui.add(egui::Label::new(l).wrap());
    }
    if more > 0 {
        ui.label(RichText::new(format!("and {more} more, in the Assistant")).color(token::MUTED));
    }
}

/// What the artist should know before they decide.
fn warnings(ui: &mut Ui, s: &Scene<'_>) {
    if overtaken(s) {
        let text = "You have changed this since it was proposed. Discard it, or undo your change, before you apply it.";
        ui.add(egui::Label::new(RichText::new(text).color(token::WARN)).wrap());
    }
    if let (true, Some(name)) = (s.comparing, s.unseen) {
        let text = format!("The viewer shows {name}, which this doesn't change. View a node after it to see it.");
        ui.add(egui::Label::new(RichText::new(text).color(token::WARN)).wrap());
    }
}

/// What the settings it changes do, in their own words.
fn look_for(ui: &mut Ui, s: &Scene<'_>) {
    let mut said = BTreeSet::new();
    let mut tips = Vec::new();
    for (id, name, _) in &s.changes.params {
        let spec = s.set.staged.node(*id).and_then(|n| s.registry.get(&n.ty)).and_then(|m| m.param(name));
        if let Some(t) = spec.and_then(|p| p.tip.as_ref())
            && said.insert(t.clone())
            && tips.len() < 2
        {
            let label = spec.and_then(|p| p.label.clone()).unwrap_or_else(|| humanize(name));
            tips.push(format!("{label}: {}", lower(t)));
        }
    }
    if tips.is_empty() && !s.comparing {
        ui.label(RichText::new("Compare it with the comp to see what it does.").color(token::MUTED));
    }
    for t in tips {
        ui.add(egui::Label::new(t).wrap());
    }
    if s.comparing && s.unseen.is_none() {
        let text = "Drag the line across the picture to compare: the comp is left of it, the proposal right.";
        ui.add(egui::Label::new(RichText::new(text).color(token::MUTED)).wrap());
    }
}

/// `text` to go after a colon.
fn lower(text: &str) -> String {
    let mut c = text.chars();
    match (c.next(), c.next()) {
        // Not an initial, as in RGB.
        (Some(a), Some(b)) if b.is_lowercase() || b == ' ' => {
            a.to_lowercase().chain(std::iter::once(b)).chain(c).collect()
        }
        _ => text.to_owned(),
    }
}

/// A change to a setting that is worth a look.
#[derive(Clone, Debug)]
pub struct Trial {
    pub node: Id,
    pub param: String,
    /// The node's name.
    pub name: String,
    pub label: String,
    pub from: String,
    pub to: String,
    pub request: Json,
}

impl Trial {
    fn ask(&self) -> Ask {
        Ask::Stage {
            label: format!("Try {} of {} at {}", self.label, self.name, self.to),
            requests: vec![self.request.clone()],
        }
    }
}

/// A value to try in place of `n`: half, where the setting's own is not 0,
/// and a tenth of its range where it is.
fn tried(spec: &ParamSpec, n: &[f64]) -> Option<Vec<f64>> {
    let default = spec.default.numbers().unwrap_or_default();
    let span = spec.range.map_or(1.0, |[a, b]| b - a);
    let scales = default.iter().take(3).any(|d| *d != 0.0);
    let count = if spec.ty == ParamType::Colour { 3 } else { n.len() };
    let mut out = n.to_vec();
    for v in out.iter_mut().take(count) {
        let to = if scales && *v != 0.0 { *v * 0.5 } else { *v + span * 0.1 };
        let to = to.clamp(spec.min.unwrap_or(f64::MIN), spec.max.unwrap_or(f64::MAX));
        *v = if spec.ty == ParamType::Int { to.round() } else { (to * 1e3).round() / 1e3 };
    }
    (out != n).then_some(out)
}

/// What is said about a setting.
#[derive(Clone, Debug)]
pub struct Told {
    pub label: String,
    pub tip: String,
    /// The node's type, for its guide.
    pub ty: String,
    /// What to try, when it is a number.
    pub trial: Option<Trial>,
}

/// What there is to say about `row`.
#[must_use]
pub fn told(comp: &Comp, row: &Row, frame: f64) -> Option<Told> {
    Some(Told {
        label: row.label(),
        tip: row.spec.tip.clone()?,
        ty: comp.node(row.node)?.ty.id.clone(),
        trial: trial(comp, row, frame),
    })
}

/// A trial of `row`, when it is a number.
#[must_use]
pub fn trial(comp: &Comp, row: &Row, frame: f64) -> Option<Trial> {
    use ParamType::{Colour, Float, Int, Vec2, Vec3, Vec4};
    let plain = matches!(row.stored, ParamValue::Const(_) | ParamValue::Keys(_));
    if row.knob || !plain || !matches!(row.spec.ty, Float | Int | Vec2 | Vec3 | Vec4 | Colour) {
        return None;
    }
    let now = row.value.as_ref()?;
    let node = comp.node(row.node)?;
    let n = if node.ty.is("protostar.time-offset") && row.param == "frames" {
        // Compare adjacent frames instead of jumping a tenth of the slider range.
        vec![now.as_f64()? - 1.0]
    } else {
        tried(&row.spec, &now.numbers()?)?
    };
    let to = match row.spec.ty {
        Int => Plain::Int(n[0] as i64),
        Float => Plain::Float(n[0]),
        _ => Plain::floats(n),
    };
    let (from, shown) = pair(Some(now), Some(&to));
    Some(Trial {
        node: row.node,
        param: row.param.clone(),
        name: node.name.clone(),
        label: row.label(),
        from,
        to: shown,
        request: row.set(&to, frame),
    })
}

/// The setting to explain of a node: the one last touched, or one to try
/// that is changed, or the first such of those used most.
#[must_use]
pub fn suggest(
    comp: &Comp,
    rows: &[Row],
    quick: &[String],
    touched: Option<&(Id, String)>,
    frame: f64,
) -> Option<Told> {
    let any = |r: &Row| told(comp, r, frame);
    let of = |r: &Row| any(r).filter(|t| t.trial.is_some());
    let touched = rows.iter().find(|r| touched.is_some_and(|(id, p)| *id == r.node && *p == r.param));
    let common = || rows.iter().filter(|r| quick.contains(&r.param));
    touched.and_then(any).or_else(|| common().filter(|r| r.changed()).find_map(of)).or_else(|| common().find_map(of))
}

/// Explain this control, under the node's settings: what the setting does,
/// and a change to try. True when it is open.
pub fn explain(ui: &mut Ui, t: &Told, mut open: bool, asks: &mut Vec<Ask>) -> bool {
    crate::controls::fold(ui, EXPLAIN, &mut open, &t.label, false);
    if !open {
        return false;
    }
    let mut text =
        if t.ty == "protostar.time-offset" { t.tip.clone() } else { format!("{}: {}", t.label, lower(&t.tip)) };
    if let Some(change) = &t.trial
        && t.ty == "protostar.time-offset"
    {
        text += &format!(" Try {} to request one frame later in the input.", change.to);
    } else if let Some(t) = &t.trial {
        text += &format!(" It is {} now. Try {}: which part of the picture changes most?", t.from, t.to);
    }
    ui.add(egui::Label::new(text).wrap());
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        if let Some(t) = &t.trial {
            let tip = "Stages it and compares it with your comp. Nothing changes until you apply it.";
            if ui.button("Try a change").on_hover_text(tip).clicked() {
                asks.push(t.ask());
            }
        }
        if ui.button("About this node").on_hover_text("Its guide, in the Lessons column").clicked() {
            asks.push(Ask::Guide(t.ty.clone()));
        }
    });
    true
}

/// The name of what explains a setting.
const EXPLAIN: &str = "Explain this control";

/// The same, from a setting's own menu.
pub fn menu(ui: &mut Ui, comp: &Comp, row: &Row, frame: f64, asks: &mut Vec<Ask>) {
    if row.spec.tip.is_some() && ui.button(EXPLAIN).clicked() {
        asks.push(Ask::Explain { node: row.node, param: row.param.clone() });
    }
    if let Some(t) = trial(comp, row, frame)
        && ui
            .button(format!("Try it at {}", t.to))
            .on_hover_text("Compares it with the comp as it is. Nothing changes until you apply it.")
            .clicked()
    {
        asks.push(t.ask());
    }
}

/// A node after what `changes` touches whose picture shows it: the last one
/// down. At the top of the comp, so a change in a group shows on the group.
fn effect(comp: &Comp, staged: &Comp, changes: &Changes) -> Option<Id> {
    let after = reached(staged, changes);
    let g = staged.graph_at(Level::Root).ok()?;
    let feeds = |id: &Id| g.nodes.values().any(|n| n.inputs.values().flatten().any(|s| s.node == *id));
    let there = |id: &&Id| comp.node(**id).is_some();
    after.iter().filter(there).find(|id| !feeds(id)).or_else(|| after.iter().find(there)).copied()
}

/// What `changes` touches and everything it feeds, at the top of the comp.
fn reached(staged: &Comp, changes: &Changes) -> Vec<Id> {
    let Ok(g) = staged.graph_at(Level::Root) else { return Vec::new() };
    let top = |mut id: Id| {
        while let Some(Level::In(group)) = staged.level_of(id) {
            id = group;
        }
        id
    };
    let from: BTreeSet<Id> = changes.edited.iter().chain(&changes.added).map(|id| top(*id)).collect();
    let from: Vec<Id> = from.into_iter().filter(|id| g.nodes.contains_key(id)).collect();
    crate::graph::downstream(g, &from)
}

impl App {
    /// What the viewer compares when its slot is empty: the last node the
    /// previewed proposal changes the picture of. The comp's slots stay as
    /// they are.
    pub(crate) fn compare_on(&self) -> Option<Id> {
        let set = self.session().previewed()?;
        effect(self.session().comp(), set.staged, self.changes_of(set.id)?)
    }

    /// The viewer's node, when the proposal `id` doesn't change its picture.
    fn unseen(&self, id: &str) -> Option<String> {
        let comp = self.session().comp();
        let node = comp.viewer.slots.get(&self.viewer.shown.to_string())?;
        let set = self.session().changesets().find(|c| c.id == id)?;
        let changes = self.changes_of(id)?;
        let top = matches!(comp.level_of(*node), Some(Level::Root));
        (top && !reached(set.staged, changes).contains(node)).then(|| comp.label(*node))
    }

    /// The proposal that waits, over the node's settings.
    pub(crate) fn proposed(&mut self, ui: &mut Ui, asks: &mut Vec<Ask>) {
        let ids: Vec<String> = self
            .session()
            .changesets()
            .filter(|c| self.changes_of(c.id).is_some_and(|c| !c.lines.is_empty()))
            .map(|c| c.id.to_owned())
            .collect();
        let shown = self.shown_changeset();
        let Some(at) =
            ids.iter().position(|i| Some(i) == shown.as_ref()).or(if ids.is_empty() { None } else { Some(0) })
        else {
            return;
        };
        let id = &ids[at];
        let unseen = self.unseen(id);
        let turn = {
            let Some(set) = self.session().changesets().find(|c| c.id == id) else { return };
            let Some(changes) = self.changes_of(id) else { return };
            let scene = Scene {
                comp: self.session().comp(),
                registry: self.session().registry(),
                set: &set,
                changes,
                frame: self.frame,
                at: (at, ids.len()),
                comparing: self.session().previewed().is_some_and(|p| p.id == id),
                unseen: unseen.as_deref(),
            };
            proposal(ui, &scene, asks)
        };
        ui.add_space(4.0);
        if let Some(by) = turn {
            let n = ids.len() as i64;
            let next = &ids[(at as i64 + by).rem_euclid(n) as usize];
            asks.push(Ask::ShowChangeset(next.clone()));
            // The viewer goes with the panel: it compares the one shown.
            if self.session().previewed().is_some() {
                asks.push(Ask::send(json!({"cmd": "changeset.preview", "changeset": next, "on": true})));
            }
        }
    }

    /// Puts `requests` in a change set of the artist's own and compares it
    /// with the comp. If one is refused there is none.
    pub(crate) fn stage(&mut self, label: &str, requests: Vec<Json>) {
        let Some(begun) = self.send(json!({"cmd": "changeset.begin", "label": label})) else { return };
        let Some(id) = begun["changeset"].as_str().map(str::to_owned) else { return };
        for mut r in requests {
            r["changeset"] = json!(id);
            if self.send(r).is_none() {
                self.send(json!({"cmd": "changeset.reject", "changeset": id}));
                return;
            }
        }
        self.show_changeset(&id);
        self.send(json!({"cmd": "changeset.preview", "changeset": id, "on": true}));
        // Its setting, beside the question.
        self.fields.bring =
            self.changes_of(&id).and_then(|c| c.params.first()).map(|(node, param, _)| (*node, param.clone()));
        self.show_pane(crate::layout::Pane::Properties);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(node: &str, param: &str) -> ParamSpec {
        let (reg, _) = protostar_nodes::standard();
        reg.latest(node).unwrap().param(param).unwrap().clone()
    }

    #[test]
    fn a_trial_halves_what_scales_and_nudges_what_starts_at_0() {
        let gain = spec("protostar.grade", "gain");
        assert_eq!(tried(&gain, &[1.28, 1.28, 1.28, 1.0]), Some(vec![0.64, 0.64, 0.64, 1.0]), "alpha stays");
        let lift = spec("protostar.grade", "lift");
        assert_eq!(tried(&lift, &[0.0, 0.0, 0.0, 0.0]), Some(vec![0.2, 0.2, 0.2, 0.0]));
        let mix = spec("protostar.grade", "mix");
        assert_eq!(tried(&mix, &[1.0]), Some(vec![0.5]));
    }

    #[test]
    fn a_pair_reads_as_one_number_when_that_is_the_whole_difference() {
        let c = |v: f64, a: f64| Plain::floats(vec![v, v, v, a]);
        assert_eq!(pair(Some(&c(1.28, 1.0)), Some(&c(0.7, 1.0))), ("1.28".into(), "0.7".into()));
        let (a, b) = pair(Some(&c(1.0, 1.0)), Some(&c(1.0, 0.5)));
        assert_ne!(a, b, "the alpha differs");
        assert_eq!(lower("Where it ends up."), "where it ends up.");
        assert_eq!(lower("RGB only."), "RGB only.");
    }
}
