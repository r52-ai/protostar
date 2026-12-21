// SPDX-License-Identifier: MIT OR Apache-2.0
//! Edits that change the graph's structure: removing with bridging,
//! duplicating, grouping and ungrouping, and applying a group's look. Each
//! succeeds whole or leaves the comp as it was.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::comp::{Comp, Level, missing, name_taken, no_group};
use crate::error::{ErrorCode, Result, err};
use crate::graph::{Graph, Node, Source};
use crate::id::{Id, IdKind};
use crate::name;
use crate::port::PortType;
use crate::registry::{GROUP, INPUT, OUTPUT, Registry, TypeRef};
use crate::value::ParamValue;

impl Comp {
    /// The node and parameter that hold key `id`.
    pub fn find_key(&self, id: Id) -> Option<(Id, String)> {
        fn search(graph: &Graph, id: Id) -> Option<(Id, String)> {
            for (nid, node) in &graph.nodes {
                for (param, value) in &node.params {
                    if value.keys().iter().any(|k| k.id == id) {
                        return Some((*nid, param.clone()));
                    }
                }
                if let Some(found) = node.graph.as_ref().and_then(|g| search(g, id)) {
                    return Some(found);
                }
            }
            None
        }
        search(&self.graph, id)
    }

    /// Removes `ids`. With `bridge`, each removed node's consumers are
    /// connected to what its first input was connected to, where the types
    /// allow; where they don't, the consumer is left unconnected and a
    /// warning says so.
    pub fn remove_nodes(&mut self, reg: &Registry, ids: &[Id], bridge: bool) -> Result<Vec<String>> {
        self.guarded(reg, |comp| {
            let mut warnings = Vec::new();
            let links = comp.links();
            for id in ids {
                comp.node_or_err(*id)?;
            }
            for id in ids {
                let level = comp.level_of(*id).ok_or_else(|| missing(*id))?;
                let first = if bridge { comp.first_source(reg, *id) } else { None };
                let consumers: Vec<(Id, String)> = comp
                    .graph_at(level)?
                    .nodes
                    .iter()
                    .flat_map(|(cid, c)| {
                        c.inputs
                            .iter()
                            .filter(|(_, s)| s.as_ref().is_some_and(|s| s.node == *id))
                            .map(move |(input, _)| (*cid, input.clone()))
                    })
                    .collect();
                comp.remove_node(*id)?;
                let Some(src) = first else { continue };
                for (consumer, input) in consumers {
                    if comp.node(consumer).is_none() {
                        continue;
                    }
                    if let Err(e) = comp.connect(reg, consumer, &input, src.clone()) {
                        warnings.push(format!("{}.{input} was left unconnected: {}", comp.label(consumer), e.message));
                    }
                }
            }
            warnings.extend(comp.relink(&links));
            Ok(warnings)
        })
    }

    /// What node `id`'s first input, in port order, is connected to.
    fn first_source(&self, reg: &Registry, id: Id) -> Option<Source> {
        let node = self.node(id)?;
        let ports = self.ports(reg, id).ok()?;
        let (first, _) = ports.inputs.first()?;
        node.inputs.get(first).cloned().flatten()
    }

    /// Copies `ids`, which must be at one level, with new ids for them and
    /// everything inside them. Connections among the copies follow the
    /// originals; connections from outside the set are kept; and so with
    /// what expressions read. Returns each original's copy.
    pub fn duplicate(&mut self, reg: &Registry, ids: &[Id], delta: [f64; 2]) -> Result<BTreeMap<Id, Id>> {
        self.guarded(reg, |comp| {
            let level = comp.one_level(ids)?;
            let mut map = HashMap::new();
            let links = comp.links();
            let originals: Vec<Node> = ids.iter().map(|id| comp.node_or_err(*id).cloned()).collect::<Result<_>>()?;
            for (id, node) in ids.iter().zip(&originals) {
                map.insert(*id, comp.new_id(id.kind()));
                comp.plan_ids(node, &mut map);
            }
            let mut copies = BTreeMap::new();
            for (id, node) in ids.iter().zip(originals) {
                let mut copy = node;
                remap(&mut copy, &map);
                copy.pos = [copy.pos[0] + delta[0], copy.pos[1] + delta[1]];
                let graph = comp.graph_at(level)?;
                copy.name = name::first_free(&base_name(&copy.name), |n| graph.nodes.values().any(|o| o.name == n));
                if copy.ty.is(INPUT) && copy.name == "mask" {
                    copy.name = name::first_free("mask_", |n| graph.nodes.values().any(|o| o.name == n));
                }
                let new = map[id];
                comp.graph_at_mut(level)?.nodes.insert(new, copy);
                copies.insert(*id, new);
            }
            // The copies' expressions read the copies, as their wires do.
            let copied = links.into_iter().filter_map(|mut l| {
                l.holder = *map.get(&l.holder)?;
                for n in [&mut l.named, &mut l.behind] {
                    n.node = map.get(&n.node).copied().unwrap_or(n.node);
                }
                Some(l)
            });
            comp.relink(&copied.collect::<Vec<_>>());
            if let Level::In(g) = level {
                comp.sync_group_inputs(g);
            }
            comp.check_structure()?;
            Ok(copies)
        })
    }

    /// Adds new ids, to `map`, for everything inside `node`: its keys, and
    /// a group's nodes, backdrops and their keys.
    fn plan_ids(&mut self, node: &Node, map: &mut HashMap<Id, Id>) {
        for value in node.params.values() {
            for key in value.keys() {
                map.insert(key.id, self.new_id(IdKind::Key));
            }
        }
        if let Some(inner) = &node.graph {
            for id in inner.backdrops.keys() {
                map.insert(*id, self.new_id(IdKind::Backdrop));
            }
            for (id, n) in &inner.nodes {
                map.insert(*id, self.new_id(id.kind()));
                self.plan_ids(n, map);
            }
        }
    }

    /// The one level all of `ids` are at.
    fn one_level(&self, ids: &[Id]) -> Result<Level> {
        let mut level = None;
        for id in ids {
            self.node_or_err(*id)?;
            let here = self.level_of(*id).ok_or_else(|| missing(*id))?;
            if level.is_some_and(|l| l != here) {
                return Err(err(
                    ErrorCode::InvalidValue,
                    "These nodes are in different graphs; choose nodes from one.",
                ));
            }
            level = Some(here);
        }
        level.ok_or_else(|| err(ErrorCode::InvalidValue, "Choose at least one node."))
    }

    /// Puts `ids`, all at one level, into a new group. Connections into the
    /// set become the group's inputs, one Input node per source; the
    /// connection out of the set becomes its output. Refused if more than
    /// one output leaves the set: a group has one output.
    pub fn group_nodes(&mut self, reg: &Registry, ids: &[Id], group_name: Option<&str>) -> Result<Id> {
        self.guarded(reg, |comp| {
            let level = comp.one_level(ids)?;
            let links = comp.links();
            let set: BTreeSet<Id> = ids.iter().copied().collect();
            for id in &set {
                let ty = &comp.node_or_err(*id)?.ty;
                if ty.is(INPUT) || ty.is(OUTPUT) {
                    return Err(err(ErrorCode::InvalidValue, "A group's Input and Output nodes can't be grouped."));
                }
            }
            let outer = comp.graph_at(level)?.clone();
            let group_name = match group_name {
                Some(n) => {
                    name::check(n)?;
                    if outer.nodes.iter().any(|(id, o)| o.name == n && !set.contains(id)) {
                        return Err(name_taken(n));
                    }
                    n.to_string()
                }
                None => name::first_free("Group", |n| outer.nodes.values().any(|o| o.name == n)),
            };

            // What comes in and what goes out.
            let mut incoming: Vec<Source> = Vec::new();
            for id in &set {
                for src in outer.nodes[id].inputs.values().flatten() {
                    if !set.contains(&src.node) && !incoming.contains(src) {
                        incoming.push(src.clone());
                    }
                }
            }
            let mut outgoing: Vec<Source> = Vec::new();
            for (cid, c) in &outer.nodes {
                if set.contains(cid) {
                    continue;
                }
                for src in c.inputs.values().flatten() {
                    if set.contains(&src.node) && !outgoing.contains(src) {
                        outgoing.push(src.clone());
                    }
                }
            }
            if outgoing.len() > 1 {
                let list: Vec<String> = outgoing.iter().map(|s| format!("{}.{}", comp.label(s.node), s.port)).collect();
                return Err(err(
                    ErrorCode::InvalidValue,
                    format!("A group has one output, but {} leave these nodes: {}.", outgoing.len(), list.join(", ")),
                )
                .hint("Group fewer nodes, or join the outputs with a Merge first."));
            }
            let out_ty = outgoing
                .first()
                .and_then(|src| comp.ports(reg, src.node).ok().and_then(|p| p.output(&src.port)))
                .unwrap_or(PortType::Image);

            // The group, and the nodes moved into it.
            let gid = comp.new_id(IdKind::Group);
            let gm =
                reg.latest(GROUP).ok_or_else(|| err(ErrorCode::UnknownType, "The group type isn't registered."))?;
            let mut group = Node::new(&group_name, gm.type_ref());
            group.params = gm.params.iter().map(|(p, s)| (p.clone(), ParamValue::Const(s.default.clone()))).collect();
            let mut inner = Graph::default();
            let (mut min_x, mut max_x, mut sum) = (f64::MAX, f64::MIN, [0.0, 0.0]);
            for id in &set {
                let node = comp.graph_at_mut(level)?.nodes.remove(id).ok_or_else(|| missing(*id))?;
                min_x = min_x.min(node.pos[0]);
                max_x = max_x.max(node.pos[0]);
                sum = [sum[0] + node.pos[0], sum[1] + node.pos[1]];
                inner.nodes.insert(*id, node);
            }
            let n = set.len() as f64;
            group.pos = [sum[0] / n, sum[1] / n];

            // An Input for each source outside.
            let mut outside: BTreeMap<String, Source> = BTreeMap::new();
            for (i, src) in incoming.iter().enumerate() {
                let stem = match src.port.as_str() {
                    "out" => comp.label(src.node),
                    port => format!("{}_{port}", comp.label(src.node)),
                };
                let stem = if name::is_valid(&stem) && stem != "mask" { stem } else { "input".into() };
                let input_name = if inner.nodes.values().any(|o| o.name == stem) {
                    name::first_free(&stem, |x| inner.nodes.values().any(|o| o.name == x))
                } else {
                    stem
                };
                let ty = comp.ports(reg, src.node).ok().and_then(|p| p.output(&src.port)).unwrap_or(PortType::Image);
                let iid = comp.new_id(IdKind::Node);
                let mut input = Node::new(&input_name, TypeRef::new(INPUT, 1));
                input.params.insert("type".into(), ParamValue::constant(ty.as_str()));
                input.params.insert("optional".into(), ParamValue::constant(false));
                input.pos = [min_x - 200.0, 120.0 * i as f64];
                for node in inner.nodes.values_mut() {
                    for s in node.inputs.values_mut().flatten() {
                        if s == src {
                            *s = Source::out(iid);
                        }
                    }
                }
                inner.nodes.insert(iid, input);
                outside.insert(input_name, src.clone());
            }

            // The Output, for the one connection leaving.
            if let Some(src) = outgoing.first() {
                let oid = comp.new_id(IdKind::Node);
                let mut output = Node::new("Output", TypeRef::new(OUTPUT, 1));
                output.params.insert("type".into(), ParamValue::constant(out_ty.as_str()));
                output.inputs.insert("in".into(), Some(src.clone()));
                output.pos = [max_x + 200.0, 0.0];
                inner.nodes.insert(oid, output);
                for c in comp.graph_at_mut(level)?.nodes.values_mut() {
                    for s in c.inputs.values_mut().flatten() {
                        if s == src {
                            *s = Source::out(gid);
                        }
                    }
                }
            }

            group.graph = Some(inner);
            comp.graph_at_mut(level)?.nodes.insert(gid, group);
            comp.sync_group_inputs(gid);
            if let Some(g) = comp.node_mut(gid) {
                for (input, src) in outside {
                    g.inputs.insert(input, Some(src));
                }
            }
            comp.relink(&links);
            comp.check_structure()?;
            Ok(gid)
        })
    }

    /// Takes the nodes out of group `g` into the graph that holds it,
    /// connecting them as the group connected them. Its Input and Output
    /// nodes, knobs and looks go with the group.
    pub fn ungroup(&mut self, reg: &Registry, g: Id) -> Result<Vec<Id>> {
        self.guarded(reg, |comp| {
            let group = comp.group(g)?.clone();
            let links = comp.links();
            let level = comp.level_of(g).ok_or_else(|| no_group(g))?;
            let inner = group.graph.clone().ok_or_else(|| no_group(g))?;
            // What each Input node stood for outside, and what the Output took.
            let mut via: HashMap<Id, Option<Source>> = HashMap::new();
            for (id, n) in &inner.nodes {
                if n.ty.is(INPUT) {
                    via.insert(*id, group.inputs.get(&n.name).cloned().flatten());
                }
            }
            let resolve = |s: &Source| -> Option<Source> {
                match via.get(&s.node) {
                    Some(outside) => outside.clone(),
                    None => Some(s.clone()),
                }
            };
            let result = inner
                .nodes
                .values()
                .find(|n| n.ty.is(OUTPUT))
                .and_then(|o| o.inputs.get("in").cloned().flatten())
                .and_then(|s| resolve(&s));

            comp.graph_at_mut(level)?.nodes.remove(&g);
            let mut moved = Vec::new();
            for (id, mut node) in inner.nodes {
                if node.ty.is(INPUT) || node.ty.is(OUTPUT) {
                    continue;
                }
                for s in node.inputs.values_mut() {
                    if let Some(src) = s.clone() {
                        *s = resolve(&src);
                    }
                }
                node.pos = [node.pos[0] + group.pos[0], node.pos[1] + group.pos[1]];
                let graph = comp.graph_at(level)?;
                if graph.nodes.values().any(|o| o.name == node.name) {
                    node.name = name::first_free(&base_name(&node.name), |n| graph.nodes.values().any(|o| o.name == n));
                }
                comp.graph_at_mut(level)?.nodes.insert(id, node);
                moved.push(id);
            }
            let outer = comp.graph_at_mut(level)?;
            outer.backdrops.extend(inner.backdrops);
            for c in outer.nodes.values_mut() {
                for s in c.inputs.values_mut() {
                    if s.as_ref().is_some_and(|s| s.node == g) {
                        *s = result.clone();
                    }
                }
            }
            let gone: HashSet<Id> = inner_structural(&group);
            comp.viewer.slots.retain(|_, n| *n != g && !gone.contains(n));
            if let Level::In(parent) = level {
                comp.sync_group_inputs(parent);
            }
            comp.relink(&links);
            comp.check_structure()?;
            Ok(moved)
        })
    }

    /// Applies group `g`'s look `look`: sets every value it holds, as one
    /// edit.
    pub fn apply_look(&mut self, reg: &Registry, g: Id, look: &str) -> Result<()> {
        let group = self.group(g)?;
        let found = group.looks.iter().find(|l| l.name == look).cloned().ok_or_else(|| {
            let names: Vec<&str> = group.looks.iter().map(|l| l.name.as_str()).collect();
            err(ErrorCode::UnknownId, format!("{} has no look called {look}.", group.name)).hint(if names.is_empty() {
                "It has no looks.".into()
            } else {
                format!("Its looks are {}.", names.join(", "))
            })
        })?;
        self.guarded(reg, |comp| {
            for v in found.set {
                comp.set_param(reg, v.node, &v.param, v.value)?;
            }
            Ok(())
        })
    }
}

/// A name with its trailing digits taken off, to count up from: `Grade2`
/// gives `Grade`.
fn base_name(name: &str) -> String {
    let stem = name.trim_end_matches(|c: char| c.is_ascii_digit());
    if stem.is_empty() { "Node".into() } else { stem.to_string() }
}

/// Renames every id in `node` (and inside it) that `map` names.
fn remap(node: &mut Node, map: &HashMap<Id, Id>) {
    let swap = |id: &mut Id| {
        if let Some(new) = map.get(id) {
            *id = *new;
        }
    };
    for s in node.inputs.values_mut().flatten() {
        swap(&mut s.node);
    }
    for value in node.params.values_mut() {
        remap_value(value, map);
    }
    for knob in &mut node.knobs {
        for t in &mut knob.targets {
            swap(&mut t.node);
        }
    }
    for look in &mut node.looks {
        for v in &mut look.set {
            swap(&mut v.node);
        }
    }
    if let Some(inner) = &mut node.graph {
        let nodes = std::mem::take(&mut inner.nodes);
        for (id, mut n) in nodes {
            remap(&mut n, map);
            inner.nodes.insert(map.get(&id).copied().unwrap_or(id), n);
        }
        let backdrops = std::mem::take(&mut inner.backdrops);
        inner.backdrops = backdrops.into_iter().map(|(id, b)| (map.get(&id).copied().unwrap_or(id), b)).collect();
    }
}

fn remap_value(value: &mut ParamValue, map: &HashMap<Id, Id>) {
    match value {
        ParamValue::Keys(keys) => {
            for k in keys {
                if let Some(new) = map.get(&k.id) {
                    k.id = *new;
                }
            }
        }
        ParamValue::Split(parts) => parts.iter_mut().for_each(|p| remap_value(p, map)),
        ParamValue::Const(_) | ParamValue::Expr(_) => {}
    }
}

/// The ids of a group's own Input and Output nodes.
fn inner_structural(group: &Node) -> HashSet<Id> {
    group
        .graph
        .iter()
        .flat_map(|g| g.nodes.iter())
        .filter(|(_, n)| n.ty.is(INPUT) || n.ty.is(OUTPUT))
        .map(|(id, _)| *id)
        .collect()
}
