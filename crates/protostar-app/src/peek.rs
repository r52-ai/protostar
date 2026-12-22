// SPDX-License-Identifier: MIT OR Apache-2.0
//! A, B and Result (ui-design.md, Viewer; ADR 0066): a node that puts two
//! images together has them beside its result in the viewer's bar, to look
//! at one and then another. It is only a look: what is in the viewer's
//! slots stays, so nothing is edited and there is nothing to undo.

use protostar_graph::{Comp, Id, Registry};

use crate::images::{connected, input_label};

/// The part that is the node's own result.
pub const RESULT: &str = "";

/// One of the images to look at.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// The input's id, or [`RESULT`].
    pub id: String,
    /// `A`, or `Result`.
    pub label: String,
    /// What it is for, as `Foreground`.
    pub role: String,
    /// The node it comes from, past any Dots, with its output; `None` when
    /// nothing is connected.
    pub from: Option<(Id, String)>,
    pub name: String,
    /// The image layer the node uses of it.
    pub layer: String,
}

/// The images of a node whose manifest says what its inputs are for, A
/// first, and then its result. Empty for any other node.
#[must_use]
pub fn parts(comp: &Comp, registry: &Registry, id: Id) -> Vec<Part> {
    let Some(n) = comp.node(id) else { return Vec::new() };
    if n.ty.is("protostar.hue-correct") {
        let layer = n
            .params
            .get("layer")
            .and_then(|p| p.at(0.))
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_else(|| "rgba".into());
        let Some(src) = connected(comp, id, "in") else {
            return Vec::new();
        };
        return vec![
            Part {
                id: "in".into(),
                label: "Source".into(),
                role: "Before HueCorrect".into(),
                from: Some(src.port),
                name: src.name,
                layer: layer.clone(),
            },
            Part {
                id: RESULT.into(),
                label: "Result".into(),
                role: "After HueCorrect".into(),
                from: Some((id, "out".into())),
                name: n.name.clone(),
                layer,
            },
        ];
    }
    if n.ty.is("protostar.keyer") {
        let mut parts = Vec::new();
        for (input, label) in [("in", "Source"), ("clean_plate", "Clean")] {
            if let Some(src) = connected(comp, id, input) {
                parts.push(Part {
                    id: input.into(),
                    label: label.into(),
                    role: label.into(),
                    from: Some(src.port),
                    name: src.name,
                    layer: "rgba".into(),
                });
            }
        }
        for (part, port, label) in [("matte", "matte", "Matte"), ("white", "out", "White"), (RESULT, "out", "Result")] {
            parts.push(Part {
                id: part.into(),
                label: label.into(),
                role: match part {
                    "white" => "Inspect edges over white",
                    RESULT => "Inspect the keyed result over black",
                    _ => "Inspect coverage",
                }
                .into(),
                from: Some((id, port.into())),
                name: n.name.clone(),
                layer: "rgba".into(),
            });
        }
        return parts;
    }
    let Some(m) = registry.get(&n.ty).filter(|m| !m.roles.is_empty()) else { return Vec::new() };
    let layer = |of: &dyn Fn(&protostar_graph::manifest::LayerNames) -> bool| {
        let (param, spec) = m.params.iter().find(|(_, p)| p.layers.as_ref().is_some_and(of))?;
        let now = n.params.get(param).and_then(|v| v.at(0.0)).unwrap_or_else(|| spec.default.clone());
        now.as_str().map(str::to_owned)
    };
    let or = |l: Option<String>| l.unwrap_or_else(|| "rgba".into());
    let mut out: Vec<Part> = m
        .roles
        .iter()
        .map(|(input, role)| {
            let from = connected(comp, id, input);
            Part {
                id: input.clone(),
                label: input_label(input),
                role: role.clone(),
                name: from.as_ref().map(|s| s.name.clone()).unwrap_or_default(),
                from: from.map(|s| s.port),
                layer: or(layer(&|l| !l.new && l.inputs.first() == Some(input))),
            }
        })
        .collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out.push(Part {
        id: RESULT.into(),
        label: "Result".into(),
        role: "The two put together".into(),
        from: m.outputs.first().map(|(port, _)| (id, port.clone())),
        name: n.name.clone(),
        layer: or(layer(&|l| l.new)),
    });
    out
}

/// A look at one of a node's images.
#[derive(Clone, Debug)]
pub struct Peek {
    pub node: Id,
    /// The [`Part`]'s id.
    pub part: String,
    /// What the viewer had when it began: another slot, or another node in
    /// it, ends the look.
    pub slot: (u8, Option<Id>),
    /// The part's layer, as last shown.
    pub layer: String,
    /// The layer the viewer goes back to.
    pub back: String,
}

impl Peek {
    /// The part it looks at, while there is one.
    #[must_use]
    pub fn on(&self, comp: &Comp, registry: &Registry) -> Option<Part> {
        parts(comp, registry, self.node).into_iter().find(|p| p.id == self.part && p.from.is_some())
    }
}
