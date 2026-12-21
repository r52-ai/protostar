// SPDX-License-Identifier: MIT OR Apache-2.0
//! Expressions in a comp (ADR 0049): what references name, what they give,
//! and that they keep naming it while the graph changes around them.

mod common;

use common::{registry, ty};
use protostar_graph::{
    Comp, ErrorCode, Id, IdKind, Key, Knob, Level, Named, ParamType, ParamValue, Plain, Registry, Target,
};

struct Bed {
    reg: Registry,
    c: Comp,
}

impl Bed {
    fn new() -> Self {
        Self { reg: registry(), c: Comp::with_seed(31) }
    }

    fn grade(&mut self, level: Level, name: &str) -> Id {
        self.c.add_node(&self.reg, level, &ty("test.grade@1"), Some(name)).unwrap()
    }

    fn group(&mut self, level: Level, name: &str) -> Id {
        self.c.add_node(&self.reg, level, &ty("protostar.group@1"), Some(name)).unwrap()
    }

    fn set(&mut self, id: Id, param: &str, v: ParamValue) {
        self.c.set_param(&self.reg, id, param, v).unwrap();
    }

    fn expr(&mut self, id: Id, param: &str, text: &str) {
        self.set(id, param, ParamValue::Expr(text.into()));
        self.c.check_expr(&self.reg, id, param).unwrap_or_else(|e| panic!("{text}: {e:?}"));
    }

    /// Sets it, and gives the error that checking it finds.
    fn bad(&mut self, id: Id, param: &str, text: &str) -> protostar_graph::ModelError {
        let before = self.c.node(id).unwrap().params[param].clone();
        let set = self.c.set_param(&self.reg, id, param, ParamValue::Expr(text.into()));
        let e = set.and_then(|_| self.c.check_expr(&self.reg, id, param)).expect_err(text);
        self.set(id, param, before);
        e
    }

    fn at(&self, id: Id, param: &str, frame: f64) -> Plain {
        self.c.value_at(&self.reg, id, param, frame).unwrap()
    }

    fn text(&self, id: Id, param: &str) -> String {
        match &self.c.node(id).unwrap().params[param] {
            ParamValue::Expr(t) => t.clone(),
            v => panic!("{v:?} isn't an expression"),
        }
    }

    fn key(&mut self, frame: f64, v: f64) -> Key {
        Key::new(self.c.new_id(IdKind::Key), frame, Plain::Float(v))
    }
}

#[test]
fn references_read_keys_knobs_and_components() {
    let mut b = Bed::new();
    let a = b.grade(Level::Root, "A");
    let k = b.grade(Level::Root, "B");
    let keys = vec![b.key(1001.0, 1.0), b.key(1011.0, 3.0)];
    b.set(a, "gamma", ParamValue::Keys(keys));
    b.set(a, "gain", ParamValue::constant(Plain::floats([0.5, 0.6, 0.7, 1.0])));
    b.expr(k, "gamma", "A.gamma * 2");
    assert_eq!(b.at(k, "gamma", 1001.0), Plain::Float(2.0));
    assert_eq!(b.at(k, "gamma", 1011.0), Plain::Float(6.0));
    b.expr(k, "gamma", "value_at(A.gamma, frame + 10) + next_key(A.gamma) - 1011");
    assert_eq!(b.at(k, "gamma", 1001.0), Plain::Float(3.0));
    b.expr(k, "gamma", "A.gain.g + A.gain.y");
    assert_eq!(b.at(k, "gamma", 1.0), Plain::Float(1.2));
    // A whole colour, one number over a vector, a list of three as a colour.
    b.expr(k, "gain", "A.gain * 2");
    assert_eq!(b.at(k, "gain", 1.0), Plain::floats([1.0, 1.2, 1.4, 2.0]));
    b.expr(k, "gain", "[1, 2, 3]");
    assert_eq!(b.at(k, "gain", 1.0), Plain::floats([1.0, 2.0, 3.0, 1.0]));
    b.expr(k, "position", "self.gamma * 10");
    assert_eq!(b.at(k, "position", 1.0), Plain::floats([12.0, 12.0]));
    // Held to the hard limit.
    b.expr(k, "gamma", "0 - 5");
    assert_eq!(b.at(k, "gamma", 1.0), Plain::Float(0.0));
}

#[test]
fn mistakes_have_codes_and_characters() {
    let mut b = Bed::new();
    let a = b.grade(Level::Root, "A");
    let k = b.grade(Level::Root, "B");
    let at = b.c.pointer(k) + "/params/gamma/expr/";
    for (text, code, char, says) in [
        ("1 + ", ErrorCode::ExprParse, 5, "B.gamma"),
        ("1 + C.gamma", ErrorCode::UnknownNode, 5, "no node called C"),
        ("1 + A.strength", ErrorCode::UnknownParam, 5, "no parameter called strength"),
        ("A.gain.q", ErrorCode::UnknownParam, 1, ".q"),
        ("gamma", ErrorCode::UnknownParam, 1, "self.gamma"),
        ("A + 1", ErrorCode::UnknownParam, 1, "it's a node"),
        ("parent.gamma", ErrorCode::UnknownNode, 1, "isn't in a group"),
        ("frame > 0 ? 1 : C.gamma", ErrorCode::UnknownNode, 17, "no node called C"),
        ("1 + self.gamma", ErrorCode::Cycle, 5, "loop"),
    ] {
        let e = b.bad(k, "gamma", text);
        assert_eq!(e.code, code, "{text}: {e:?}");
        assert!(e.message.contains(says), "{text}: {e:?}");
        assert_eq!(e.path.as_deref(), Some(format!("{at}{char}").as_str()), "{text}");
    }
    assert_eq!(b.bad(k, "gamma", "A.gain").code, ErrorCode::InvalidValue);
    assert_eq!(b.bad(k, "gain", "2").code, ErrorCode::InvalidValue);
    // Dividing by zero is about a frame, not the writing.
    b.expr(k, "gamma", "1 / (frame - 1001)");
    assert_eq!(b.c.value_at(&b.reg, k, "gamma", 1001.0).unwrap_err().code, ErrorCode::RenderError);
    // A loop through two nodes.
    b.expr(a, "gamma", "B.gamma");
    let e = b.bad(k, "gamma", "A.gamma");
    assert_eq!(e.code, ErrorCode::Cycle, "{e:?}");
    // Set past the check, it still ends.
    b.set(k, "gamma", ParamValue::Expr("A.gamma".into()));
    assert_eq!(b.c.value_at(&b.reg, k, "gamma", 1.0).unwrap_err().code, ErrorCode::Cycle);
}

#[test]
fn renaming_and_grouping_keep_the_references() {
    let mut b = Bed::new();
    let a = b.grade(Level::Root, "A");
    let k = b.grade(Level::Root, "B");
    b.set(a, "gamma", ParamValue::constant(1.5));
    b.expr(k, "gamma", "A.gamma * 2 + A.gain.r");
    b.c.rename(a, "Warm").unwrap();
    assert_eq!(b.text(k, "gamma"), "Warm.gamma * 2 + Warm.gain.r");

    // One side goes into a group, then the other.
    let g = b.c.group_nodes(&b.reg, &[a], Some("G")).unwrap();
    assert_eq!(b.text(k, "gamma"), "G.Warm.gamma * 2 + G.Warm.gain.r");
    assert_eq!(b.at(k, "gamma", 1.0), Plain::Float(4.0));
    let h = b.c.group_nodes(&b.reg, &[k], Some("H")).unwrap();
    assert_eq!(b.text(k, "gamma"), "parent.G.Warm.gamma * 2 + parent.G.Warm.gain.r");
    b.c.rename(g, "Look").unwrap();
    assert_eq!(b.text(k, "gamma"), "parent.Look.Warm.gamma * 2 + parent.Look.Warm.gain.r");
    b.c.ungroup(&b.reg, g).unwrap();
    assert_eq!(b.text(k, "gamma"), "parent.Warm.gamma * 2 + parent.Warm.gain.r");
    b.c.ungroup(&b.reg, h).unwrap();
    assert_eq!(b.text(k, "gamma"), "Warm.gamma * 2 + Warm.gain.r");
    assert_eq!(b.at(k, "gamma", 1.0), Plain::Float(4.0));
}

#[test]
fn a_knob_is_read_and_when_its_group_goes_what_it_set_is() {
    let mut b = Bed::new();
    let g = b.group(Level::Root, "G");
    let inside = b.grade(Level::In(g), "In");
    b.set(inside, "position", ParamValue::constant(Plain::floats([3.0, 4.0])));
    let targets = vec![Target { node: inside, param: "position".into() }];
    let knob = Knob { name: "size".into(), label: "Size".into(), ty: ParamType::Float, targets };
    b.c.add_knob(&b.reg, g, knob).unwrap();
    let out = b.grade(Level::Root, "Out");
    let beside = b.grade(Level::In(g), "Beside");
    b.expr(out, "gamma", "G.size * 2");
    b.expr(beside, "gamma", "parent.size + 1");
    assert_eq!(b.at(out, "gamma", 1.0), Plain::Float(6.0));
    assert_eq!(b.at(beside, "gamma", 1.0), Plain::Float(4.0));
    assert_eq!(b.at(g, "size", 1.0), Plain::Float(3.0));
    b.c.ungroup(&b.reg, g).unwrap();
    assert_eq!(b.text(out, "gamma"), "In.position.x * 2");
    assert_eq!(b.at(out, "gamma", 1.0), Plain::Float(6.0));
    assert_eq!(b.at(beside, "gamma", 1.0), Plain::Float(4.0));
}

#[test]
fn copies_read_each_other_and_a_removed_node_is_told_of() {
    let mut b = Bed::new();
    let a = b.grade(Level::Root, "A");
    let k = b.grade(Level::Root, "B");
    b.expr(k, "gamma", "A.gamma");
    // Copied together, the copy reads the copy; alone, what it read.
    let both = b.c.duplicate(&b.reg, &[a, k], [10.0, 0.0]).unwrap();
    let name = b.c.label(both[&a]);
    assert_eq!(b.text(both[&k], "gamma"), format!("{name}.gamma"));
    let one = b.c.duplicate(&b.reg, &[k], [10.0, 0.0]).unwrap();
    assert_eq!(b.text(one[&k], "gamma"), "A.gamma");
    assert_eq!(b.text(k, "gamma"), "A.gamma");

    let told = b.c.remove_nodes(&b.reg, &[a], false).unwrap();
    assert!(told.iter().any(|t| t.contains("B.gamma")), "{told:?}");
    let e = b.c.value_at(&b.reg, k, "gamma", 1.0).unwrap_err();
    assert!(e.message.contains("B.gamma") && e.message.contains("no node called A"), "{e:?}");
}

#[test]
fn a_path_to_anything_names_it() {
    let mut b = Bed::new();
    let top = b.grade(Level::Root, "Top");
    let g = b.group(Level::Root, "G");
    let h = b.group(Level::In(g), "H");
    let deep = b.grade(Level::In(h), "Deep");
    let mid = b.grade(Level::In(g), "Mid");
    for (holder, node, path) in [
        (top, deep, "G.H.Deep.gamma"),
        (deep, top, "parent.parent.Top.gamma"),
        (deep, mid, "parent.Mid.gamma"),
        (mid, deep, "H.Deep.gamma"),
        (mid, mid, "self.gamma"),
    ] {
        let to = Named { node, name: "gamma".into(), component: None };
        assert_eq!(b.c.path_to(holder, &to), path);
        let words: Vec<String> = path.split('.').map(str::to_owned).collect();
        assert_eq!(b.c.named(holder, &words).unwrap(), to, "{path}");
    }
}

/// The deepest chain that is worked out, on a thread with a small stack; a
/// longer one is refused.
#[test]
fn a_long_chain_is_refused_and_not_run_out_of_stack() {
    let run = || {
        let mut b = Bed::new();
        let ids: Vec<Id> = (0..100).map(|i| b.grade(Level::Root, &format!("N{i}"))).collect();
        for (i, id) in ids.iter().enumerate().skip(1) {
            b.set(*id, "gamma", ParamValue::Expr(format!("N{}.gamma + (0)", i - 1)));
        }
        let most = (1..100).take_while(|i| b.c.value_at(&b.reg, ids[*i], "gamma", 1.0).is_ok()).count();
        assert!(most >= 40, "{most}");
        let e = b.c.value_at(&b.reg, ids[99], "gamma", 1.0).unwrap_err();
        assert!(e.message.contains("too deep"), "{e:?}");
    };
    std::thread::Builder::new().stack_size(512 * 1024).spawn(run).unwrap().join().unwrap();
}

/// Doubling references: each value is worked out once.
#[test]
fn shared_links_are_worked_out_once() {
    let mut b = Bed::new();
    let ids: Vec<Id> = (0..30).map(|i| b.grade(Level::Root, &format!("N{i}"))).collect();
    for (i, id) in ids.iter().enumerate().skip(1) {
        b.expr(*id, "gamma", &format!("(N{0}.gamma + N{0}.gamma) / 2", i - 1));
    }
    assert_eq!(b.at(ids[29], "gamma", 1.0), Plain::Float(1.0));
}
