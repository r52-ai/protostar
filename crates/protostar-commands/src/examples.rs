// SPDX-License-Identifier: MIT OR Apache-2.0
//! The example comps (ADR 0057): each teaches one idea, needs no footage,
//! and is written as the `graph.build` an agent would send.

use protostar_graph::{Backdrop, Comp, ErrorCode, Id, Level, ModelError, Registry, Result};
use serde::Deserialize;
use serde_json::{Value as Json, json};

use crate::apply::apply;
use crate::request::{CompSetSettings, Request};

/// An example, as it ships.
#[derive(Debug)]
pub struct Example {
    pub id: &'static str,
    text: &'static str,
    pub guide: &'static str,
}

macro_rules! examples {
    ($($id:literal),+ $(,)?) => {
        &[$(Example {
            id: $id,
            text: include_str!(concat!("../../../examples/", $id, "/example.json")),
            guide: include_str!(concat!("../../../examples/", $id, "/guide.md")),
        }),+]
    };
}

/// In the order to learn them.
pub const EXAMPLES: &[Example] = examples![
    "title-over-a-plate",
    "sitting-in-the-light",
    "screen-replacement",
    "track-a-sign",
    "track-a-screen",
    "clean-a-panel",
    "check-a-lens",
    "match-grain",
    "shape-bokeh"
];

/// What `example.json` holds.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Content {
    pub label: String,
    pub summary: String,
    pub settings: CompSetSettings,
    /// As graph.build takes them.
    pub nodes: Json,
    /// Fold construction detail into ordinary editable groups in a built-in example.
    #[serde(default)]
    pub groups: Vec<ExampleGroup>,
    /// Backdrops that say what each part does.
    pub notes: Vec<Note>,
    /// The nodes in the viewer's slots, from slot 1.
    pub view: Vec<String>,
    /// The frame to look at first.
    pub frame: i64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExampleGroup {
    pub name: String,
    pub nodes: Vec<String>,
    pub pos: [f64; 2],
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Note {
    pub label: String,
    pub nodes: Vec<String>,
    pub colour: String,
}

/// A card's width and height, and the room a backdrop leaves about it.
const CARD: [f64; 2] = [190.0, 122.0];
const ROOM: [f64; 4] = [20.0, 46.0, 20.0, 20.0];

impl Example {
    /// # Errors
    /// When the file doesn't read; a test opens every example.
    pub fn content(&self) -> Result<Content> {
        serde_json::from_str(self.text).map_err(|e| {
            ModelError::new(ErrorCode::InvalidValue, format!("The example {} doesn't read: {e}.", self.id))
        })
    }

    /// Builds it in `comp`, which is new.
    ///
    /// # Errors
    /// As `graph.build`.
    pub fn build(&self, reg: &Registry, comp: &mut Comp) -> Result<Content> {
        let c = self.content()?;
        build_content(self.id, &c, reg, comp)?;
        Ok(c)
    }
}

/// Builds the comp of example or lesson `what` in `comp`, which is new.
///
/// # Errors
/// As `graph.build`.
pub(crate) fn build_content(what: &str, c: &Content, reg: &Registry, comp: &mut Comp) -> Result<()> {
    apply(comp, reg, &Request::CompSetSettings(c.settings.clone()))?;
    let mut request = json!({ "cmd": "graph.build", "nodes": c.nodes });
    if let Some(o) = request.as_object_mut() {
        crate::friendly::normalise(o, "graph.build", comp, reg)?;
    }
    let request = serde_json::from_value(request)
        .map_err(|e| ModelError::new(ErrorCode::InvalidValue, format!("The comp of {} doesn't build: {e}.", what)))?;
    apply(comp, reg, &request)?;
    let id =
        |comp: &Comp, name: &str| -> Result<Id> {
            comp.graph.nodes.iter().find(|(_, n)| n.name == name).map(|(id, _)| *id).ok_or_else(|| {
                ModelError::new(ErrorCode::UnknownNode, format!("The comp of {} has no node {name}.", what))
            })
        };
    for group in &c.groups {
        let members = group.nodes.iter().map(|n| id(comp, n)).collect::<Result<Vec<_>>>()?;
        let group_id = comp.group_nodes(reg, &members, Some(&group.name))?;
        if let Some(n) = comp.node_mut(group_id) {
            n.pos = group.pos;
        }
    }
    for note in &c.notes {
        let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
        for name in &note.nodes {
            let pos = comp.graph.nodes[&id(comp, name)?].pos;
            for i in 0..2 {
                lo[i] = lo[i].min(pos[i]);
                hi[i] = hi[i].max(pos[i] + CARD[i]);
            }
        }
        let (x, y) = (lo[0] - ROOM[0], lo[1] - ROOM[1]);
        let rect = [x, y, hi[0] + ROOM[2] - x, hi[1] + ROOM[3] - y];
        comp.add_backdrop(Level::Root, Backdrop { label: note.label.clone(), rect, colour: note.colour.clone() })?;
    }
    for (slot, name) in (1..).zip(&c.view) {
        let id = id(comp, name)?;
        comp.viewer.slots.insert(slot.to_string(), id);
    }
    Ok(())
}

/// The example called `id`.
///
/// # Errors
/// When there is none.
pub fn find(id: &str) -> Result<&'static Example> {
    EXAMPLES.iter().find(|e| e.id == id).ok_or_else(|| {
        ModelError::new(ErrorCode::UnknownId, format!("There is no example called {id}."))
            .hint("example.list lists them.")
    })
}

/// `example.list`.
#[must_use]
pub fn list() -> Json {
    let row = |e: &Example| {
        let c = e.content().ok()?;
        Some(json!({ "id": e.id, "label": c.label, "summary": c.summary }))
    };
    json!(EXAMPLES.iter().filter_map(row).collect::<Vec<_>>())
}
