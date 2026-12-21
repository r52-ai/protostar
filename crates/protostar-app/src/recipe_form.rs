// SPDX-License-Identifier: MIT OR Apache-2.0
//! A recipe's slot form (ui-design.md, Command bar): what feeds each slot,
//! with a suggestion from the selection, a menu of its looks and the
//! first-pass box, on by default. Apply sends `recipe.apply`.

use egui::RichText;
use protostar_commands::recipes::Library;
use protostar_graph::recipe::Recipe;
use protostar_graph::{Comp, Id, PortType, Registry, Source};
use serde_json::{Map, Value as Json, json};

use crate::theme::{self, token};

#[derive(Clone, Debug, PartialEq)]
pub struct RecipeForm {
    pub recipe: String,
    /// Each slot and what feeds it, in the recipe's order.
    pub slots: Vec<(String, Option<Source>)>,
    pub look: Option<String>,
    pub first_pass: bool,
    /// Where the group goes; beside its sources if not given.
    pub pos: Option<[f64; 2]>,
    /// Why the last Apply was refused.
    pub error: Option<String>,
}

/// What the form did this frame.
#[derive(Clone, Debug, PartialEq)]
pub enum FormOut {
    Open,
    Cancel,
    Apply(Json),
}

/// The outputs at the top of the comp that a slot of type `ty` takes, left
/// to right.
fn sources(comp: &Comp, registry: &Registry, ty: PortType) -> Vec<Source> {
    let mut nodes: Vec<(&Id, &protostar_graph::Node)> = comp.graph.nodes.iter().collect();
    nodes.sort_by(|a, b| a.1.pos[0].total_cmp(&b.1.pos[0]).then(a.1.pos[1].total_cmp(&b.1.pos[1])));
    let mut out = Vec::new();
    for (id, _) in nodes {
        let Ok(ports) = comp.ports(registry, *id) else { continue };
        for (port, t) in ports.outputs {
            if ty.accepts(t) {
                out.push(Source { node: *id, port });
            }
        }
    }
    out
}

fn name(comp: &Comp, s: &Source) -> String {
    let n = comp.node(s.node).map_or_else(|| s.node.to_string(), |n| n.name.clone());
    if s.port == "out" { n } else { format!("{n}.{}", s.port) }
}

impl RecipeForm {
    /// The form for `recipe`, its slots suggested: a node named like the
    /// slot first, then the selection in order.
    #[must_use]
    pub fn new(recipe: &Recipe, comp: &Comp, registry: &Registry, selection: &[Id], pos: Option<[f64; 2]>) -> Self {
        let mut slots: Vec<(String, Option<Source>)> = Vec::new();
        for (slot, spec) in &recipe.slots {
            let free: Vec<Source> = sources(comp, registry, spec.ty)
                .into_iter()
                .filter(|s| !slots.iter().any(|(_, t)| t.as_ref() == Some(s)))
                .collect();
            let named = |s: &&Source| name(comp, s).to_lowercase().contains(&slot.to_lowercase());
            // A selected node named for another slot is left for that one.
            let others = |s: &&Source| {
                let n = name(comp, s).to_lowercase();
                recipe.slots.iter().any(|(o, _)| o != slot && n.contains(&o.to_lowercase()))
            };
            let pick = free
                .iter()
                .find(|s| named(s) && selection.contains(&s.node))
                .or_else(|| free.iter().find(named))
                .or_else(|| {
                    selection.iter().find_map(|id| free.iter().find(|s| s.node == *id && !spec.optional && !others(s)))
                })
                .cloned();
            slots.push((slot.clone(), pick));
        }
        Self { recipe: recipe.id.clone(), slots, look: None, first_pass: true, pos, error: None }
    }

    /// The `recipe.apply` the form would send.
    #[must_use]
    pub fn request(&self) -> Json {
        let slots: Map<String, Json> = self
            .slots
            .iter()
            .filter_map(|(n, s)| s.as_ref().map(|s| (n.clone(), json!({"node": s.node, "port": s.port}))))
            .collect();
        let mut r =
            json!({"cmd": "recipe.apply", "recipe": self.recipe, "slots": slots, "first_pass": self.first_pass});
        if let Some(l) = &self.look {
            r["look"] = json!(l);
        }
        if let Some(p) = self.pos {
            r["pos"] = json!(p);
        }
        r
    }

    pub fn ui(&mut self, ctx: &egui::Context, comp: &Comp, registry: &Registry, recipes: &Library) -> FormOut {
        let Ok((recipe, _)) = recipes.get(&self.recipe) else { return FormOut::Cancel };
        let mut out = FormOut::Open;
        let modal = egui::Modal::new(egui::Id::unique("recipe form")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.heading(&recipe.label);
            ui.label(RichText::new(&recipe.summary).color(token::MUTED));
            ui.add_space(8.0);
            let mut missing = false;
            for (slot, source) in &mut self.slots {
                let Some(spec) = recipe.slot(slot) else { continue };
                ui.horizontal(|ui| {
                    ui.allocate_ui(egui::vec2(130.0, 24.0), |ui| {
                        ui.set_width(130.0);
                        ui.label(&spec.label).on_hover_text(spec.tip.as_deref().unwrap_or_default());
                    });
                    let none = if spec.optional { "Nothing" } else { "Choose…" };
                    let now = source.as_ref().map_or_else(|| none.to_owned(), |s| name(comp, s));
                    egui::ComboBox::from_id_salt(("slot", &*slot))
                        .width(220.0)
                        .selected_text(now)
                        .show_ui(ui, |ui| {
                            if spec.optional {
                                ui.selectable_value(source, None, "Nothing");
                            }
                            for s in sources(comp, registry, spec.ty) {
                                let n = name(comp, &s);
                                ui.selectable_value(source, Some(s), n);
                            }
                        })
                        .response
                        .accessible_name(&spec.label);
                });
                missing |= source.is_none() && !spec.optional;
            }
            if !recipe.looks.is_empty() {
                ui.horizontal(|ui| {
                    ui.allocate_ui(egui::vec2(130.0, 24.0), |ui| {
                        ui.set_width(130.0);
                        ui.label("Look");
                    });
                    let label = |l: &Option<String>| {
                        l.as_ref()
                            .and_then(|l| recipe.looks.iter().find(|(n, _)| n == l))
                            .map_or("As the recipe comes", |(_, l)| l.label.as_str())
                    };
                    egui::ComboBox::from_id_salt("look")
                        .width(220.0)
                        .selected_text(label(&self.look))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.look, None, "As the recipe comes");
                            for (n, l) in &recipe.looks {
                                ui.selectable_value(&mut self.look, Some(n.clone()), &l.label);
                            }
                        })
                        .response
                        .accessible_name("Look");
                });
            }
            ui.checkbox(&mut self.first_pass, "Set it up from the footage")
                .on_hover_text("Measures the footage and sets the recipe's knobs: the first pass");
            if let Some(e) = &self.error {
                ui.colored_label(token::ERROR, e);
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let apply = egui::Button::new(RichText::new("Apply").family(theme::semibold()));
                if ui.add_enabled(!missing, apply).clicked() {
                    out = FormOut::Apply(self.request());
                }
                if ui.button("Cancel").clicked() {
                    out = FormOut::Cancel;
                }
            });
        });
        if out == FormOut::Open && modal.should_close() {
            out = FormOut::Cancel;
        }
        out
    }
}
