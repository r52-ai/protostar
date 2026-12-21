// SPDX-License-Identifier: MIT OR Apache-2.0
//! Graphs, nodes, groups and backdrops, as the comp file holds them (data
//! model, Graph; Groups and recipe instances).
//!
//! A graph keeps its nodes and its groups together in `nodes`, keyed by id:
//! a group is a node that holds a graph, and its `g_` id says which it is.
//! Connections are stored on the input side.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json};

use crate::id::Id;
use crate::manifest::ParamType;
use crate::registry::TypeRef;
use crate::value::ParamValue;

/// One level of nodes, groups and backdrops.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Graph {
    #[serde(default)]
    pub nodes: BTreeMap<Id, Node>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub backdrops: BTreeMap<Id, Backdrop>,
}

/// Where an input's connection comes from: a node's output port.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Source {
    pub node: Id,
    pub port: String,
}

impl Source {
    /// The `out` port of `node`.
    pub fn out(node: Id) -> Self {
        Self { node, port: "out".into() }
    }
}

/// A node's time range, the bar in the layer timeline. `in` and `out` are
/// comp frames, both inclusive; at comp frame `f` the node asks its inputs for
/// `f - offset`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TimeRange {
    #[serde(rename = "in")]
    pub first: i64,
    #[serde(rename = "out")]
    pub last: i64,
    #[serde(default)]
    pub offset: i64,
}

/// A node, or a group when `graph` is present.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: TypeRef,
    /// In graph units, in left-to-right layout (r52 ADR 0033).
    #[serde(default)]
    pub pos: [f64; 2],
    /// A disabled node passes its first input through.
    #[serde(default, skip_serializing_if = "is_false")]
    pub disabled: bool,
    /// No range: active over the whole comp.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<TimeRange>,
    /// Every input of the type, `null` when unconnected.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub inputs: BTreeMap<String, Option<Source>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, ParamValue>,
    /// The recipe key this node had, when a recipe laid it out (ADR 0012).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe_key: Option<String>,
    /// A group's graph.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graph: Option<Graph>,
    /// A group's knobs: no value of their own; each reads its first target
    /// and writes all of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub knobs: Vec<Knob>,
    /// A group's looks: named sets of parameter values.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub looks: Vec<Look>,
    /// The recipe that laid this group out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe: Option<RecipeRef>,
    /// Fields this build does not know, kept so a newer build's comp
    /// survives a save here.
    #[serde(flatten)]
    pub extra: Map<String, Json>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl Node {
    pub fn new(name: &str, ty: TypeRef) -> Self {
        Self {
            name: name.to_string(),
            ty,
            pos: [0.0, 0.0],
            disabled: false,
            time: None,
            inputs: BTreeMap::new(),
            params: BTreeMap::new(),
            recipe_key: None,
            graph: None,
            knobs: Vec::new(),
            looks: Vec::new(),
            recipe: None,
            extra: Map::new(),
        }
    }

    pub fn is_group(&self) -> bool {
        self.graph.is_some()
    }
}

/// A labelled area of the graph, for people only.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Backdrop {
    pub label: String,
    /// x, y, width and height, in graph units.
    pub rect: [f64; 4],
    /// `#rrggbb`.
    pub colour: String,
}

/// A group control that reads and writes parameters inside the group.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Knob {
    pub name: String,
    pub label: String,
    #[serde(rename = "type")]
    pub ty: ParamType,
    pub targets: Vec<Target>,
}

/// A parameter inside a group, by node id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Target {
    pub node: Id,
    pub param: String,
}

/// A named set of values for parameters inside a group.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub name: String,
    pub set: Vec<LookValue>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LookValue {
    pub node: Id,
    pub param: String,
    pub value: ParamValue,
}

/// Which recipe laid a group out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecipeRef {
    pub id: String,
    pub version: u32,
}

impl Graph {
    /// Every graph inside this one, depth first, with the id of the group
    /// that holds it.
    pub fn groups(&self) -> Vec<(Id, &Graph)> {
        let mut out = Vec::new();
        for (id, node) in &self.nodes {
            if let Some(g) = &node.graph {
                out.push((*id, g));
                out.extend(g.groups());
            }
        }
        out
    }

    /// The node `id` and the nodes upstream of it at this level.
    pub fn upstream(&self, id: Id) -> Vec<Id> {
        let mut seen = vec![id];
        let mut i = 0;
        while i < seen.len() {
            if let Some(node) = self.nodes.get(&seen[i]) {
                for src in node.inputs.values().flatten() {
                    if !seen.contains(&src.node) {
                        seen.push(src.node);
                    }
                }
            }
            i += 1;
        }
        seen
    }

    /// Whether every connection at this level runs forward: no node is
    /// upstream of itself. The first node found on a cycle, if not.
    pub fn find_cycle(&self) -> Option<Id> {
        // Kahn's algorithm: repeatedly remove nodes with no unremoved inputs.
        let mut pending: BTreeMap<Id, usize> = BTreeMap::new();
        for (id, node) in &self.nodes {
            let n = node.inputs.values().flatten().filter(|s| self.nodes.contains_key(&s.node)).count();
            pending.insert(*id, n);
        }
        let mut ready: Vec<Id> = pending.iter().filter(|(_, n)| **n == 0).map(|(id, _)| *id).collect();
        while let Some(done) = ready.pop() {
            pending.remove(&done);
            for (id, node) in &self.nodes {
                let uses = node.inputs.values().flatten().filter(|s| s.node == done).count();
                if uses > 0
                    && let Some(n) = pending.get_mut(id)
                {
                    *n -= uses;
                    if *n == 0 {
                        ready.push(*id);
                    }
                }
            }
        }
        pending.keys().next().copied()
    }
}
