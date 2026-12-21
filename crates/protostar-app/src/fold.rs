// SPDX-License-Identifier: MIT OR Apache-2.0
//! The graph's overview (ui-design.md, Graph view; ADR 0064): in a pane too
//! short for a comp that runs down, the same nodes and wires laid out from
//! left to right. It is worked out from the wires each time and never kept:
//! the comp's own places are as the artist left them.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use egui::{Pos2, Rect, Vec2, vec2};
use protostar_graph::{Graph, Id, Node};

/// The room between two columns, for an arrow and its name.
const ACROSS: f32 = 72.0;
/// The room between two rows.
const UP: f32 = 40.0;

/// Where each node goes: the middle of its card.
pub type Places = HashMap<Id, Pos2>;

/// Each node's inputs that are wired to a node of this level.
fn sources<'a>(nodes: &'a BTreeMap<Id, &'a Node>, id: Id) -> impl Iterator<Item = (&'a str, Id)> {
    let inputs = nodes.get(&id).into_iter().flat_map(|n| n.inputs.iter());
    inputs.filter_map(|(i, s)| Some((i.as_str(), s.as_ref()?.node))).filter(|(_, s)| nodes.contains_key(s))
}

/// How many nodes are above each, on its longest way up.
fn depths(nodes: &BTreeMap<Id, &Node>) -> HashMap<Id, usize> {
    let mut depth: HashMap<Id, usize> = nodes.keys().map(|i| (*i, 0)).collect();
    // A graph has no loops, so this many passes settle it.
    for _ in 0..nodes.len() {
        let mut moved = false;
        for id in nodes.keys() {
            let d = sources(nodes, *id).map(|(_, s)| depth[&s] + 1).max().unwrap_or(0);
            if d > depth[id] {
                depth.insert(*id, d);
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    depth
}

/// The cells, column and row up: the longest chain along the bottom, each
/// source above the node it feeds, and other branches above, just before
/// the node they join. `raised` takes a node
/// with several wires out of the bottom row, so none runs behind another;
/// `beside` puts a part that isn't joined to the first next to it, not over
/// it.
fn cells(nodes: &BTreeMap<Id, &Node>, raised: bool, beside: bool) -> HashMap<Id, (i32, i32)> {
    let depth = depths(nodes);
    let mut uses: HashMap<Id, usize> = HashMap::new();
    for id in nodes.keys() {
        for (_, s) in sources(nodes, *id) {
            *uses.entry(s).or_default() += 1;
        }
    }
    let mut at: HashMap<Id, (i32, i32)> = HashMap::new();
    let mut taken: BTreeSet<(i32, i32)> = BTreeSet::new();
    let mut ends: Vec<Id> = nodes.keys().copied().filter(|i| !uses.contains_key(i)).collect();
    ends.sort_by_key(|i| (std::cmp::Reverse(depth[i]), *i));
    let mut floor = 0;
    for end in ends {
        // Up the longest way from this end; then what joins each of them.
        let apart = beside && !at.is_empty() && !joined(nodes, end, &at);
        let first = if apart { taken.iter().map(|(c, _)| c + 1).max().unwrap_or(0) } else { 0 };
        let mut todo = vec![(end, first + depth[&end] as i32, if apart { 0 } else { floor })];
        while let Some((id, col, row)) = todo.pop() {
            if at.contains_key(&id) {
                continue;
            }
            let mut row = row;
            if raised && uses.get(&id).is_some_and(|n| *n > 1) {
                row += 1;
            }
            while taken.contains(&(col, row)) {
                row += 1;
            }
            at.insert(id, (col, row));
            taken.insert((col, row));
            let mut up: Vec<(&str, Id)> = sources(nodes, id).collect();
            // The main wire last, so it is taken first: the deepest, and of
            // two as deep, a Merge's B.
            up.sort_by_key(|(i, s)| (depth[s], *i == "b"));
            let main = up.last().map(|(_, s)| *s);
            let alone = up.len() == 1;
            for (_, s) in up {
                // A source that joins here alone hangs straight above it;
                // the main wire comes along the row.
                let source = depth[&s] == 0 && uses[&s] == 1;
                if source && (alone || Some(s) != main) && !taken.contains(&(col, row + 1)) {
                    at.insert(s, (col, row + 1));
                    taken.insert((col, row + 1));
                } else {
                    todo.push((s, col - 1, if Some(s) == main { row } else { row + 1 }));
                }
            }
        }
        floor = taken.iter().map(|(_, r)| r + 1).max().unwrap_or(0);
    }
    at
}

/// Whether anything above `end` has its place already.
fn joined(nodes: &BTreeMap<Id, &Node>, end: Id, at: &HashMap<Id, (i32, i32)>) -> bool {
    let (mut seen, mut todo) = (BTreeSet::new(), vec![end]);
    while let Some(id) = todo.pop() {
        if at.contains_key(&id) {
            return true;
        }
        if seen.insert(id) {
            todo.extend(sources(nodes, id).map(|(_, s)| s));
        }
    }
    false
}

/// How many wires pass behind a card that isn't one of their ends.
fn crossings(nodes: &BTreeMap<Id, &Node>, places: &Places, size: &dyn Fn(Id) -> Vec2) -> usize {
    let rects: Vec<(Id, Rect)> = places.iter().map(|(i, p)| (*i, Rect::from_center_size(*p, size(*i)))).collect();
    let mut n = 0;
    for id in nodes.keys() {
        for (_, s) in sources(nodes, *id) {
            let (a, b) = (places[&s], places[id]);
            let behind = |r: &Rect| (1..24).any(|k| r.contains(a + (b - a) * (k as f32 / 24.0)));
            n += rects.iter().filter(|(i, r)| *i != s && i != id && behind(r)).count();
        }
    }
    n
}

/// Lays out `graph` from left to right; `size` is a node's card, in graph
/// units, and `zoom` how large a layout of some bounds can be shown.
#[must_use]
pub fn fold(graph: &Graph, size: &dyn Fn(Id, &Node) -> Vec2, zoom: &dyn Fn(Rect) -> f32) -> Places {
    let nodes: BTreeMap<Id, &Node> = graph.nodes.iter().map(|(i, n)| (*i, n)).collect();
    let sized = |i: Id| nodes.get(&i).map_or(Vec2::ZERO, |n| size(i, n));
    let place = |cells: &HashMap<Id, (i32, i32)>| -> Places {
        let mut widest: BTreeMap<i32, f32> = BTreeMap::new();
        let mut tallest = 0.0f32;
        for (id, (col, _)) in cells {
            let s = sized(*id);
            let w = widest.entry(*col).or_default();
            *w = w.max(s.x);
            tallest = tallest.max(s.y);
        }
        let mut x = 0.0;
        let mut middle: HashMap<i32, f32> = HashMap::new();
        for (col, w) in &widest {
            middle.insert(*col, x + w / 2.0);
            x += w + ACROSS;
        }
        cells.iter().map(|(id, (c, r))| (*id, Pos2::new(middle[c], -(*r as f32) * (tallest + UP)))).collect()
    };
    // The one with the fewest wires behind cards, and of those the one that
    // shows largest; the plainest of equals.
    let mut best: Option<(usize, f32, Places)> = None;
    for (raised, beside) in [(false, false), (false, true), (true, false), (true, true)] {
        let p = place(&cells(&nodes, raised, beside));
        let (n, z) = (crossings(&nodes, &p, &sized), zoom(bounds(&p, graph, size)));
        if best.as_ref().is_none_or(|(m, y, _)| n < *m || n == *m && z > *y * 1.02) {
            best = Some((n, z, p));
        }
    }
    best.map(|b| b.2).unwrap_or_default()
}

/// The room `places` takes.
#[must_use]
pub fn bounds(places: &Places, graph: &Graph, size: &dyn Fn(Id, &Node) -> Vec2) -> Rect {
    let mut b = Rect::NOTHING;
    for (id, n) in &graph.nodes {
        if let Some(p) = places.get(id) {
            b = b.union(Rect::from_center_size(*p, size(*id, n).max(vec2(1.0, 1.0))));
        }
    }
    b
}

#[cfg(test)]
mod tests {
    use protostar_graph::Source;

    use super::*;

    fn id(n: u32) -> Id {
        format!("n_{n:06}").parse().unwrap()
    }

    fn graph(wires: &[(u32, &str, u32)], count: u32) -> Graph {
        let mut g = Graph::default();
        for i in 1..=count {
            g.nodes.insert(id(i), Node::new(&format!("N{i}"), "protostar.grade@1".parse().unwrap()));
        }
        for (to, input, from) in wires {
            g.nodes.get_mut(&id(*to)).unwrap().inputs.insert((*input).into(), Some(Source::out(id(*from))));
        }
        g
    }

    const CARD: Vec2 = vec2(150.0, 48.0);

    /// In a pane 1200 by 200.
    fn fold(g: &Graph, size: &dyn Fn(Id, &Node) -> Vec2) -> Places {
        super::fold(g, size, &|b| (1200.0 / b.width()).min(200.0 / b.height()).min(1.0))
    }

    fn clear(p: &Places) {
        let r: Vec<Rect> = p.values().map(|c| Rect::from_center_size(*c, CARD)).collect();
        for (i, a) in r.iter().enumerate() {
            assert!(r[..i].iter().all(|b| !a.intersects(*b)), "{p:?}");
        }
    }

    #[test]
    fn the_longest_chain_runs_along_the_bottom_and_the_rest_joins_from_above() {
        // 1 → 2 → 3.a, 4 → 3.b, 3 → 5.b, 6 → 5.a, 5 → 7.
        let g = graph(&[(2, "in", 1), (3, "a", 2), (3, "b", 4), (5, "b", 3), (5, "a", 6), (7, "in", 5)], 7);
        let p = fold(&g, &|_, _| CARD);
        clear(&p);
        let row: Vec<f32> = [2, 3, 5, 7].iter().map(|i| p[&id(*i)].x).collect();
        assert!(row.windows(2).all(|w| w[0] < w[1]), "{row:?}");
        assert!([2, 3, 5, 7].iter().all(|i| p[&id(*i)].y == 0.0));
        for (source, feeds) in [(1, 2), (4, 3), (6, 5)] {
            assert_eq!(p[&id(source)].x, p[&id(feeds)].x, "straight above the node it feeds");
            assert!(p[&id(source)].y < 0.0);
        }
        assert!(bounds(&p, &g, &|_, _| CARD).height() < 140.0);
    }

    #[test]
    fn a_node_with_two_wires_is_raised_so_neither_runs_behind_a_card() {
        // 1 → 2 → 3 → 4.a and 1 → 4.b.
        let g = graph(&[(2, "in", 1), (3, "in", 2), (4, "a", 3), (4, "b", 1)], 4);
        let p = fold(&g, &|_, _| CARD);
        clear(&p);
        assert!(p[&id(1)].y < 0.0);
    }

    #[test]
    fn parts_that_dont_join_and_loose_nodes_each_get_their_room() {
        let g = graph(&[(2, "in", 1), (4, "in", 3)], 6);
        let p = fold(&g, &|_, _| CARD);
        clear(&p);
        assert!(bounds(&p, &g, &|_, _| CARD).height() < 150.0, "side by side in a short pane: {p:?}");
    }
}
