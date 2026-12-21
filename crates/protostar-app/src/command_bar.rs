// SPDX-License-Identifier: MIT OR Apache-2.0
//! The command bar (ui-design.md, Command bar): Tab opens it at the
//! pointer; typing searches the app's actions, the node types (by label,
//! `aka` and id), the recipes and the comp's nodes by name; Enter runs the
//! first result.
//! A node type adds after the selection. Every result with a key shows it.

use egui::{Key, Pos2};
use protostar_commands::recipes::Library;
use protostar_graph::{Comp, Id, Registry, TypeRef, registry};

use crate::keys::{Action, Keys};

/// What a result does when it runs.
#[derive(Clone, Debug, PartialEq)]
pub enum Run {
    Action(Action),
    /// Add a node of this type after the selection.
    AddNode(TypeRef),
    /// Select a node of the comp.
    Select(Id),
    /// Open a recipe's slot form.
    Recipe(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub label: String,
    /// What kind of thing, or the node type's category.
    pub detail: String,
    pub key: Option<String>,
    pub run: Run,
}

#[derive(Debug, Default)]
pub struct CommandBar {
    pub open: bool,
    pub text: String,
    at: Pos2,
    focus: bool,
}

/// The actions the bar lists.
const ACTIONS: [Action; 43] = [
    Action::Workspace("Flow"),
    Action::Workspace("Focus"),
    Action::Workspace("Motion"),
    Action::New,
    Action::Open,
    Action::Save,
    Action::SaveVersion,
    Action::Undo,
    Action::Redo,
    Action::Wipe,
    Action::FocusViewer,
    Action::FocusWorkArea,
    Action::UpdateViewer,
    Action::CycleUpdate,
    Action::ViewGraph,
    Action::ViewLayers,
    Action::ViewSplit,
    Action::Disable,
    Action::Delete,
    Action::Duplicate,
    Action::SwapInputs,
    Action::Group,
    Action::AddBackdrop,
    Action::FrameSelected,
    Action::FrameAll,
    Action::ShowProperties,
    Action::SetKey,
    Action::PrevFrame,
    Action::NextFrame,
    Action::PrevKey,
    Action::NextKey,
    Action::Play,
    Action::PlayBack,
    Action::PlayWhenReady,
    Action::CacheRange,
    Action::ClearCache,
    Action::RangeIn,
    Action::RangeOut,
    Action::Curves,
    Action::Ease,
    Action::EaseIn,
    Action::EaseOut,
    Action::ChannelAlpha,
];

/// How well `text` matches `query`: lower is better, `None` is no match.
fn score(query: &str, text: &str) -> Option<usize> {
    let (q, t) = (query.to_lowercase(), text.to_lowercase());
    if t == q {
        Some(0)
    } else if t.starts_with(&q) {
        Some(1)
    } else if t.split([' ', '.', '-', '_']).any(|w| w.starts_with(&q)) {
        Some(2)
    } else if t.contains(&q) {
        Some(3)
    } else {
        None
    }
}

/// The results for `query`, best first. A group's Input and Output nodes
/// are offered only when one is open, `in_group`.
#[must_use]
pub fn search(
    query: &str,
    keys: &Keys,
    registry: &Registry,
    recipes: &Library,
    comp: &Comp,
    in_group: bool,
) -> Vec<Hit> {
    let query = query.trim();
    let mut hits: Vec<(usize, usize, Hit)> = Vec::new();
    let mut push = |s: Option<usize>, kind: usize, hit: Hit| {
        if let Some(s) = s {
            hits.push((s, kind, hit));
        }
    };
    for m in registry.latest_all() {
        let port = m.id == registry::INPUT || m.id == registry::OUTPUT;
        if m.category == "internal" || (port && !in_group) {
            continue;
        }
        let s = std::iter::once(m.label.as_str())
            .chain(m.aka.iter().map(String::as_str))
            .chain(std::iter::once(m.id.as_str()))
            .filter_map(|t| score(query, t))
            .min();
        push(
            s,
            0,
            Hit {
                label: crate::props::type_name(m).to_owned(),
                detail: format!("Add · {}", m.category),
                key: None,
                run: Run::AddNode(TypeRef::new(&m.id, m.version)),
            },
        );
    }
    for r in recipes.usable() {
        // A tag ranks below a name that matches as well: "key" is the Keyer.
        let tags = r.tags.iter().filter_map(|t| score(query, t)).map(|s| s + 2);
        let s = [&r.label, &r.id].into_iter().filter_map(|t| score(query, t)).chain(tags).min();
        let run = Run::Recipe(r.id.clone());
        push(s, 0, Hit { label: r.label.clone(), detail: "Recipe".into(), key: None, run });
    }
    let mut stack = vec![&comp.graph];
    while let Some(g) = stack.pop() {
        for (id, n) in &g.nodes {
            push(
                score(query, &n.name),
                1,
                Hit { label: n.name.clone(), detail: "Node in the comp".into(), key: None, run: Run::Select(*id) },
            );
            if let Some(inner) = &n.graph {
                stack.push(inner);
            }
        }
    }
    for a in ACTIONS {
        let key = keys.shortcut(a).map(crate::keys::Shortcut::text);
        push(score(query, &a.label()), 2, Hit { label: a.label(), detail: "Command".into(), key, run: Run::Action(a) });
    }
    if query.is_empty() {
        hits.retain(|(_, kind, _)| *kind == 2);
    }
    hits.sort_by(|a, b| (a.0, a.1, &a.2.label).cmp(&(b.0, b.1, &b.2.label)));
    hits.into_iter().map(|(_, _, h)| h).take(12).collect()
}

impl CommandBar {
    /// Opens the bar at `at`, empty.
    pub fn open_at(&mut self, at: Pos2) {
        self.open = true;
        self.text.clear();
        self.at = at;
        self.focus = true;
    }

    /// Where it opened, so a node added from it goes there.
    #[must_use]
    pub fn at(&self) -> Pos2 {
        self.at
    }

    /// Draws the bar; returns the result run, if one was.
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        keys: &Keys,
        registry: &Registry,
        recipes: &Library,
        comp: &Comp,
        in_group: bool,
    ) -> Option<Run> {
        if !self.open {
            return None;
        }
        let mut run = None;
        let mut close = false;
        egui::Area::new(egui::Id::unique("command bar")).fixed_pos(self.at).order(egui::Order::Foreground).show(
            ctx,
            |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(360.0);
                    let edit = ui
                        .add(
                            egui::TextEdit::singleline(&mut self.text)
                                .hint_text("Search nodes, recipes, commands, the comp")
                                .desired_width(f32::INFINITY),
                        )
                        .accessible_name("Search");
                    if self.focus {
                        edit.request_focus();
                        self.focus = false;
                    }
                    // After the field, so the results follow what was just typed.
                    let hits = search(&self.text, keys, registry, recipes, comp, in_group);
                    if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        run = hits.first().map(|h| h.run.clone());
                        close = true;
                    } else if ui.input(|i| i.key_pressed(Key::Escape)) {
                        close = true;
                    }
                    ui.separator();
                    for h in &hits {
                        let r = ui.horizontal(|ui| {
                            let r = ui.selectable_label(false, &h.label);
                            ui.label(egui::RichText::new(&h.detail).color(crate::theme::token::MUTED).small());
                            if let Some(k) = &h.key {
                                ui.label(
                                    egui::RichText::new(k)
                                        .font(crate::theme::mono())
                                        .color(crate::theme::token::ACCENT),
                                );
                            }
                            r
                        });
                        if r.inner.clicked() {
                            run = Some(h.run.clone());
                            close = true;
                        }
                    }
                    if hits.is_empty() {
                        ui.label(egui::RichText::new("Nothing matches.").color(crate::theme::token::MUTED));
                    }
                });
            },
        );
        if close {
            self.open = false;
        }
        run
    }
}
