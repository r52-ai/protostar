// SPDX-License-Identifier: MIT OR Apache-2.0
//! The timeline's rows (ui-design.md, Timeline; ADR 0066): the nodes that
//! make the viewed picture, as lines over time. The graph says what is
//! connected to what and in which order it is composited; the rows only
//! list it, two ways:
//!
//! - **Sources first**: the footage, then what else is made from nothing,
//!   then each node after all that feeds it. A node is on one line however
//!   many it feeds.
//! - **Connections**: the viewed node, and under it what feeds it, input by
//!   input. A node that feeds several is named again, without a bar.

use std::collections::{BTreeMap, BTreeSet};

use protostar_graph::registry::DOT;
use protostar_graph::{Comp, Id, Registry};

use crate::time::marks;

/// How the rows are arranged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Arrange {
    #[default]
    Sources,
    Connections,
}

/// A line of the timeline.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Node {
        id: Id,
        depth: usize,
        /// The input it feeds, when the node it is under has several.
        input: Option<String>,
        /// Something is under it to fold away.
        folds: bool,
        /// Named already, further up: it feeds more than one node.
        again: bool,
    },
    Keys {
        node: Id,
        param: String,
        depth: usize,
    },
}

/// What to list.
#[derive(Clone, Copy, Debug)]
pub struct Show<'a> {
    pub arrange: Arrange,
    /// Only what has keys.
    pub animated: bool,
    /// The nodes whose rows are folded away.
    pub folded: &'a BTreeSet<Id>,
}

/// The rows of what makes the picture of `top`.
#[must_use]
pub fn rows(comp: &Comp, registry: &Registry, top: Id, show: Show<'_>) -> Vec<Row> {
    let feeds = Feeds { comp, registry };
    match show.arrange {
        Arrange::Sources => sources(&feeds, top, show),
        Arrange::Connections => {
            let mut w = Walk { feeds, show, seen: BTreeSet::new(), out: Vec::new() };
            if let Some(top) = w.feeds.past_dots(top) {
                w.go(top, 0, None);
            }
            w.out
        }
    }
}

/// Whether a node has keys: its own, or for a group those inside it.
#[must_use]
pub fn animated(comp: &Comp, id: Id) -> bool {
    comp.node(id).is_some_and(|n| !marks(n).is_empty())
}

/// The parameters of a node with keys, in order of name.
fn keyed(comp: &Comp, id: Id) -> Vec<String> {
    let Some(n) = comp.node(id) else { return Vec::new() };
    n.params.iter().filter(|(_, v)| !v.keys().is_empty()).map(|(p, _)| p.clone()).collect()
}

/// What feeds what, past the Dots: a joint in a wire is no node of its own
/// here. A group is one node: what is in it is its own.
struct Feeds<'a> {
    comp: &'a Comp,
    registry: &'a Registry,
}

impl Feeds<'_> {
    /// The node itself, or what feeds it when it is a Dot.
    fn past_dots(&self, mut id: Id) -> Option<Id> {
        // No wire goes round, so this ends; a broken file's could.
        for _ in 0..1000 {
            let n = self.comp.node(id)?;
            if !n.ty.is(DOT) {
                return Some(id);
            }
            id = n.inputs.get("in")?.as_ref()?.node;
        }
        None
    }

    /// A node's connected inputs and what feeds each, in the order of its
    /// ports: for a Merge the background, then the foreground.
    fn of(&self, id: Id) -> Vec<(String, Id)> {
        let Some(n) = self.comp.node(id) else { return Vec::new() };
        let names = self.comp.ports(self.registry, id).map(|p| p.inputs).unwrap_or_default();
        names
            .into_iter()
            .filter_map(|(name, _)| {
                let from = n.inputs.get(&name)?.as_ref()?.node;
                Some((name, self.past_dots(from)?))
            })
            .collect()
    }

    /// Where a node goes among the sources: footage 0, what else needs
    /// nothing to make a picture 1, everything else 2.
    fn rank(&self, id: Id) -> u8 {
        let Some(n) = self.comp.node(id) else { return 2 };
        let inputs = self.comp.ports(self.registry, id).map(|p| p.inputs).unwrap_or_default();
        let files = self.registry.get(&n.ty).is_some_and(|m| m.category == "input-output");
        if inputs.is_empty() && files {
            0
        } else if self.of(id).is_empty() && inputs.iter().all(|(_, i)| i.optional) {
            1
        } else {
            2
        }
    }
}

/// Every node that `top` is made from, and `top`, each once and after all
/// that feeds it. The order is that of the inputs, the background's before
/// the foreground's, so it is the same each time and moving a node in the
/// graph changes nothing.
fn contributing(feeds: &Feeds<'_>, top: Id) -> Vec<Id> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let Some(top) = feeds.past_dots(top) else { return out };
    seen.insert(top);
    // A long chain would overrun the stack, so the walk keeps its own.
    let mut open = vec![(top, feeds.of(top).into_iter())];
    while let Some((id, rest)) = open.last_mut() {
        match rest.next() {
            Some((_, from)) if seen.insert(from) => open.push((from, feeds.of(from).into_iter())),
            Some(_) => {}
            None => {
                out.push(*id);
                open.pop();
            }
        }
    }
    out
}

fn sources(feeds: &Feeds<'_>, top: Id, show: Show<'_>) -> Vec<Row> {
    let mut all = contributing(feeds, top);
    let ranks: BTreeMap<Id, u8> = all.iter().map(|id| (*id, feeds.rank(*id))).collect();
    // Stable: within a rank the order is as it was.
    all.sort_by_key(|id| ranks[id]);
    let mut out = Vec::new();
    for id in all {
        if show.animated && !animated(feeds.comp, id) {
            continue;
        }
        let keys = keyed(feeds.comp, id);
        out.push(Row::Node { id, depth: 0, input: None, folds: !keys.is_empty(), again: false });
        if !show.folded.contains(&id) {
            out.extend(keys.into_iter().map(|param| Row::Keys { node: id, param, depth: 0 }));
        }
    }
    out
}

struct Walk<'a> {
    feeds: Feeds<'a>,
    show: Show<'a>,
    seen: BTreeSet<Id>,
    out: Vec<Row>,
}

impl Walk<'_> {
    /// `id`'s row, its keys', and those of what feeds it. A node that is
    /// left out for having no keys takes no step in.
    fn go(&mut self, id: Id, depth: usize, input: Option<String>) {
        let again = !self.seen.insert(id);
        let mut from = self.feeds.of(id);
        // The foreground over the background, as they are composited.
        from.sort_by_key(|(name, _)| name == "b");
        let keys = keyed(self.feeds.comp, id);
        let listed = !self.show.animated || animated(self.feeds.comp, id);
        let folds = !again && (!keys.is_empty() || from.len() > 1);
        if listed {
            self.out.push(Row::Node { id, depth, input: input.clone(), folds, again });
        }
        if again {
            return;
        }
        let folded = listed && self.show.folded.contains(&id);
        if !folded {
            self.out.extend(keys.into_iter().map(|param| Row::Keys { node: id, param, depth }));
        }
        if let [(_, only)] = from[..] {
            self.go(only, depth, if listed { None } else { input });
        } else if !folded {
            let under = depth + usize::from(listed);
            for (name, from) in from {
                self.go(from, under, Some(name));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protostar_commands::Session;
    use serde_json::{Value as Json, json};

    struct Graph {
        s: Session,
    }

    impl Graph {
        fn new(nodes: Json) -> Self {
            let (reg, _) = protostar_nodes::standard();
            let mut s = Session::new(reg);
            s.journal = false;
            let mut g = Self { s };
            g.ok(json!({"cmd": "graph.build", "nodes": nodes}));
            g
        }

        fn ok(&mut self, r: Json) -> Json {
            let v = self.s.handle(r.clone(), "cli");
            assert_eq!(v["ok"], json!(true), "{r}: {v}");
            v["result"].clone()
        }

        fn id(&self, name: &str) -> Id {
            let all = self.s.comp().graph.nodes.iter();
            all.into_iter().find(|(_, n)| n.name == name).map(|(id, _)| *id).unwrap()
        }

        fn key(&mut self, node: &str, param: &str) {
            self.ok(json!({"cmd": "param.animate", "node": node, "param": param, "frame": 1001.0}));
        }

        /// The rows in words: a step in is two spaces, `A:` the input, `*`
        /// one named again, and a key row its parameter after a dot.
        fn rows(&self, top: &str, arrange: Arrange, animated: bool, folded: &[&str]) -> Vec<String> {
            let folded: BTreeSet<Id> = folded.iter().map(|n| self.id(n)).collect();
            let show = Show { arrange, animated, folded: &folded };
            let name = |id: &Id| self.s.comp().node(*id).unwrap().name.clone();
            rows(self.s.comp(), self.s.registry(), self.id(top), show)
                .iter()
                .map(|r| match r {
                    Row::Node { id, depth, input, again, .. } => {
                        let input = input.as_ref().map(|i| format!("{}: ", i.to_uppercase())).unwrap_or_default();
                        format!("{}{input}{}{}", "  ".repeat(*depth), name(id), if *again { "*" } else { "" })
                    }
                    Row::Keys { node, param, depth } => format!("{}{}.{param}", "  ".repeat(*depth), name(node)),
                })
                .collect()
        }
    }

    /// The review's comp: sparks that glow, added to themselves, over an
    /// environment. The wires to Merge3 go round by a Dot.
    fn sparks() -> Graph {
        Graph::new(json!([
            {"name": "sparks", "type": "read"},
            {"name": "environment", "type": "read"},
            {"name": "Glow1", "type": "glow", "inputs": {"in": "sparks"}},
            {"name": "Merge2", "type": "merge", "inputs": {"a": "Glow1", "b": "sparks"}},
            {"name": "Joint", "type": "dot", "inputs": {"in": "Merge2"}},
            {"name": "Merge3", "type": "merge", "inputs": {"a": "Joint", "b": "environment"}}
        ]))
    }

    use Arrange::{Connections, Sources};

    #[test]
    fn every_read_is_at_the_top_then_each_node_after_what_feeds_it() {
        let mut g = sparks();
        let order = ["environment", "sparks", "Glow1", "Merge2", "Merge3"];
        assert_eq!(g.rows("Merge3", Sources, false, &[]), order, "a shared Read is on one line, a Dot on none");
        // Only its own keys go under a node, and fold.
        g.key("Merge3", "mix");
        g.key("Glow1", "gain");
        let all = ["environment", "sparks", "Glow1", "Glow1.gain", "Merge2", "Merge3", "Merge3.mix"];
        assert_eq!(g.rows("Merge3", Sources, false, &[]), all);
        assert_eq!(g.rows("Merge3", Sources, false, &["Glow1"]).len(), all.len() - 1);
        assert_eq!(g.rows("Merge3", Sources, false, &["Merge2"]), all, "a branch doesn't fold here");
        // What is viewed is what is listed.
        assert_eq!(g.rows("Merge2", Sources, false, &[]), ["sparks", "Glow1", "Glow1.gain", "Merge2"]);
        // Where a node lies in the graph has no say.
        let id = g.id("sparks");
        g.ok(json!({"cmd": "node.move", "nodes": [id], "pos": [4000, -900]}));
        assert_eq!(g.rows("Merge3", Sources, false, &[]), all);
    }

    #[test]
    fn connections_have_the_result_first_and_its_inputs_by_letter() {
        let mut g = sparks();
        g.key("Merge3", "mix");
        let all =
            ["Merge3", "Merge3.mix", "  A: Merge2", "    A: Glow1", "    sparks", "    B: sparks*", "  B: environment"];
        assert_eq!(g.rows("Merge3", Connections, false, &[]), all);
        assert_eq!(g.rows("Merge3", Connections, false, &["Merge2"]), [all[0], all[1], all[2], all[6]]);
        assert_eq!(g.rows("Merge3", Connections, false, &["Merge3"]), ["Merge3"]);
    }

    #[test]
    fn one_bar_a_node_whichever_way_it_is_arranged() {
        let g = sparks();
        for arrange in [Sources, Connections] {
            let none = BTreeSet::new();
            let show = Show { arrange, animated: false, folded: &none };
            let all = rows(g.s.comp(), g.s.registry(), g.id("Merge3"), show);
            let bars: Vec<Id> = all
                .iter()
                .filter_map(|r| if let Row::Node { id, again: false, .. } = r { Some(*id) } else { None })
                .collect();
            assert_eq!(bars.len(), 5, "{arrange:?}");
            assert_eq!(bars.iter().collect::<BTreeSet<_>>().len(), 5, "{arrange:?}");
        }
    }

    #[test]
    fn only_what_has_keys_is_listed_when_asked() {
        let mut g = sparks();
        for arrange in [Sources, Connections] {
            assert!(g.rows("Merge3", arrange, true, &[]).is_empty(), "{arrange:?}");
        }
        g.key("Glow1", "gain");
        assert_eq!(g.rows("Merge3", Sources, true, &[]), ["Glow1", "Glow1.gain"]);
        // It takes the place of the nodes left out over it, and their steps.
        assert_eq!(g.rows("Merge3", Connections, true, &[]), ["A: Glow1", "Glow1.gain"]);
        g.key("Merge3", "mix");
        assert_eq!(g.rows("Merge3", Sources, true, &[]), ["Glow1", "Glow1.gain", "Merge3", "Merge3.mix"]);
        assert_eq!(
            g.rows("Merge3", Connections, true, &[]),
            ["Merge3", "Merge3.mix", "  A: Glow1", "  Glow1.gain"],
            "under what has keys, a step in"
        );
    }

    #[test]
    fn what_is_made_from_nothing_follows_the_footage() {
        let g = Graph::new(json!([
            {"name": "Sky", "type": "ramp"},
            {"name": "Matte", "type": "roto"},
            {"name": "Plate", "type": "read"},
            {"name": "Loose", "type": "grade"},
            {"name": "Under", "type": "merge", "inputs": {"a": "Plate", "b": "Sky", "mask": "Matte:matte"}},
            {"name": "Out", "type": "merge", "inputs": {"a": "Loose", "b": "Under"}}
        ]));
        // Loose has nothing to grade: it is no source.
        assert_eq!(g.rows("Out", Sources, false, &[]), ["Plate", "Sky", "Matte", "Under", "Loose", "Out"]);
    }

    #[test]
    fn a_group_is_one_row_with_its_own_inside() {
        let mut g = sparks();
        g.key("Glow1", "gain");
        let (glow, merge) = (g.id("Glow1"), g.id("Merge2"));
        let r = g.ok(json!({"cmd": "group.create", "nodes": [glow, merge], "name": "Sparkle"}));
        assert!(r["id"].is_string(), "{r}");
        assert_eq!(g.rows("Merge3", Sources, false, &[]), ["environment", "sparks", "Sparkle", "Merge3"]);
        // Its keys inside count as its own.
        assert_eq!(g.rows("Merge3", Sources, true, &[]), ["Sparkle"]);
    }
}
