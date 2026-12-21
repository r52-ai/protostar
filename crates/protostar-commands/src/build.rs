// SPDX-License-Identifier: MIT OR Apache-2.0
//! `graph.build`: many nodes in one command, connected by name. An agent
//! lays a whole comp out in one call, and the artist undoes it in one step.

use std::collections::{BTreeMap, BTreeSet};

use protostar_graph::{Comp, ErrorCode, Id, Level, ModelError, Registry, Result, Source};
use serde_json::{Map, json};

use crate::apply::{Applied, resolve};
use crate::request::BuildNode;

/// The space between cards, across and down. The graph runs top to bottom.
const STEP: [f64; 2] = [240.0, 190.0];

/// Adds `nodes` to the graph at `level`.
///
/// # Errors
/// As the single commands refuse; the message says which node it was.
pub fn build(comp: &mut Comp, reg: &Registry, level: Level, nodes: &[BuildNode]) -> Result<Applied> {
    if nodes.is_empty() {
        return Err(ModelError::new(ErrorCode::InvalidValue, "graph.build needs at least one node."));
    }
    // Beside what is there already.
    let beside = comp
        .graph_at(level)?
        .nodes
        .values()
        .map(|n| n.pos[0])
        .fold(None, |a: Option<f64>, x| Some(a.map_or(x, |a| a.max(x))))
        .map_or(0.0, |x| x + STEP[0]);
    let at = |name: &str| {
        let name = name.to_owned();
        move |e: ModelError| {
            let mut e = e;
            e.message = format!("{name}: {}", e.message);
            e
        }
    };
    let mut ids: BTreeMap<&str, Id> = BTreeMap::new();
    for n in nodes {
        let id = comp.add_node(reg, level, &n.ty, Some(&n.name)).map_err(at(&n.name))?;
        ids.insert(&n.name, id);
    }
    for n in nodes {
        for (input, from) in &n.inputs {
            let source = source(comp, level, &ids, from).map_err(at(&n.name))?;
            comp.connect(reg, ids[n.name.as_str()], input, source).map_err(at(&n.name))?;
        }
    }
    // After the names exist, so an expression may read any of them.
    for n in nodes {
        let id = ids[n.name.as_str()];
        for (param, value) in &n.params {
            let v = resolve(comp, reg, id, param, value.clone(), None).map_err(at(&n.name))?;
            comp.set_param(reg, id, param, v).map_err(at(&n.name))?;
        }
    }
    for n in nodes {
        for param in n.params.keys() {
            comp.check_expr(reg, ids[n.name.as_str()], param).map_err(at(&n.name))?;
        }
    }
    let places = layout(reg, nodes);
    for (n, place) in nodes.iter().zip(places) {
        let pos = n.pos.unwrap_or([beside + place[0] * STEP[0], place[1] * STEP[1]]);
        comp.move_node(ids[n.name.as_str()], pos)?;
    }
    let made: Map<_, _> = ids.iter().map(|(n, id)| ((*n).to_owned(), json!(id))).collect();
    Ok(Applied { result: Some(json!({ "nodes": made })), warnings: Vec::new() })
}

/// `name`, `name:port`, or the same with an id. A name in this build comes
/// before one already in the graph.
fn source(comp: &Comp, level: Level, ids: &BTreeMap<&str, Id>, from: &str) -> Result<Source> {
    let find = |name: &str| {
        ids.get(name)
            .copied()
            .or_else(|| name.parse().ok().filter(|id| comp.node(*id).is_some()))
            .or_else(|| comp.graph_at(level).ok()?.nodes.iter().find(|(_, n)| n.name == name).map(|(id, _)| *id))
    };
    if let Some(node) = find(from) {
        return Ok(Source { node, port: "out".into() });
    }
    if let Some((name, port)) = from.rsplit_once(':')
        && let Some(node) = find(name)
    {
        return Ok(Source { node, port: port.into() });
    }
    Err(ModelError::new(ErrorCode::UnknownNode, format!("There is no node called {from} to connect from."))
        .hint("Name a node in this build or in the graph, with :port for an output other than out."))
}

/// A column and row for each node, as Nuke lays a script out: results at
/// the bottom, each node's first input straight above it, and what feeds
/// its other inputs to the right, as blocks packed close that don't overlap.
fn layout(reg: &Registry, nodes: &[BuildNode]) -> Vec<[f64; 2]> {
    let index: BTreeMap<&str, usize> = nodes.iter().enumerate().map(|(i, n)| (n.name.as_str(), i)).collect();
    let feeds: Vec<Vec<usize>> = nodes
        .iter()
        .map(|n| {
            let order = reg.get(&n.ty).map(|m| m.inputs.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>());
            order
                .unwrap_or_default()
                .into_iter()
                .filter_map(|k| n.inputs.get(k))
                .filter_map(|f| index.get(f.as_str()).or_else(|| index.get(f.rsplit_once(':')?.0)).copied())
                .collect()
        })
        .collect();
    // How far each is from the end of its chain, longest way. The graph has
    // no loops: connect refused them.
    let mut far = vec![0usize; nodes.len()];
    for _ in 0..nodes.len() {
        let mut moved = false;
        for i in 0..nodes.len() {
            for &f in &feeds[i] {
                if far[f] < far[i] + 1 {
                    far[f] = far[i] + 1;
                    moved = true;
                }
            }
        }
        if !moved {
            break;
        }
    }
    let widest = far.iter().copied().max().unwrap_or(0);
    let fed: BTreeSet<usize> = feeds.iter().flatten().copied().collect();
    let mut row = vec![0usize; nodes.len()];
    let mut seen = vec![false; nodes.len()];
    let mut top = 0;
    for end in (0..nodes.len()).filter(|i| !fed.contains(i)) {
        let block = block(end, &feeds, &far, &mut seen);
        for &(i, r) in &block {
            row[i] = top + r;
        }
        top += block.iter().map(|c| c.1 + 1).max().unwrap_or(0);
    }
    (0..nodes.len()).map(|i| [row[i] as f64, (widest - far[i]) as f64]).collect()
}

/// `end` and all that feeds it and has no place yet, each with its row in
/// the block: a chain along the top, and the blocks that join it below.
fn block(end: usize, feeds: &[Vec<usize>], far: &[usize], seen: &mut [bool]) -> Vec<(usize, usize)> {
    let mut chain = vec![end];
    seen[end] = true;
    while let Some(&next) = feeds[chain[chain.len() - 1]].first().filter(|f| !seen[**f]) {
        seen[next] = true;
        chain.push(next);
    }
    let mut out: Vec<(usize, usize)> = chain.iter().map(|i| (*i, 0)).collect();
    // What is taken: the nearest and furthest column, and the rows.
    let mut taken: Vec<([usize; 2], [usize; 2])> = Vec::new();
    // From the far end, so what is built first stays together at the top.
    for &at in chain.iter().rev() {
        for &f in &feeds[at] {
            if seen[f] {
                continue;
            }
            let side = block(f, feeds, far, seen);
            let furthest = side.iter().map(|c| far[c.0]).max().unwrap_or(far[f]);
            let columns = [far[at] + 1, furthest];
            let tall = side.iter().map(|c| c.1 + 1).max().unwrap_or(1);
            let free = |r: usize| {
                taken
                    .iter()
                    .all(|(c, rows)| columns[1] < c[0] || c[1] < columns[0] || r + tall <= rows[0] || rows[1] <= r)
            };
            let r = (1..).find(|r| free(*r)).unwrap_or(1);
            taken.push((columns, [r, r + tall]));
            out.extend(side.into_iter().map(|(i, down)| (i, r + down)));
        }
    }
    out
}
