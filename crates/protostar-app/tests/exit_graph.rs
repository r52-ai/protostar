// SPDX-License-Identifier: MIT OR Apache-2.0
//! M9's exit (phase-2.md): build shot 1's graph by hand, and apply the
//! recipe from the browser, both undoable step by step. Driven as the
//! artist would, by clicks, drags, typing and keys, off screen.

mod common;

use std::collections::BTreeMap;

use common::{app, click_card, connect, media, node_id, pane_tab, settle, shoot, slash, steps, type_into};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use protostar_app::layout::Pane;
use protostar_app::{App, Options};
use protostar_graph::{Comp, Graph, Id};
use serde_json::{Value as Json, json};

const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };
const CTRL_SHIFT: Modifiers = Modifiers { alt: false, ctrl: true, shift: true, mac_cmd: false, command: true };

type Win = Harness<'static, App>;

/// The comp after each undo step, by the log's length: what undo and redo
/// must come back to.
struct Steps(BTreeMap<usize, Json>);

impl Steps {
    fn mark(&mut self, h: &Win, what: &str) {
        let n = h.state().session().log().0.len();
        let last = *self.0.last_key_value().unwrap().0;
        assert!(n <= last + 1, "{what} is one undo step, not {}", n - last);
        self.0.insert(n, h.state().session().comp().document());
    }
}

/// Adds a node from the command bar, away from the others, and names it.
fn add(h: &mut Win, log: &mut Steps, find: &str, name: &str, cell: [f32; 2]) {
    // Nothing selected, so it isn't connected for us.
    h.state_mut().selection.clear();
    let view = h.state().graph.rect.unwrap();
    h.hover_at(view.min + egui::vec2(130.0 + cell[0] * 240.0, 110.0 + cell[1] * 160.0));
    h.step();
    h.key_press(Key::Tab);
    steps(h, 2);
    h.get_by_role_and_label(Role::TextInput, "Search").type_text(find);
    h.step();
    h.key_press(Key::Enter);
    steps(h, 2);
    log.mark(h, &format!("adding {name}"));
    h.state_mut().show_pane(Pane::Properties);
    steps(h, 2);
    type_into(h, "Name", name);
    log.mark(h, &format!("naming {name}"));
}

fn set(h: &mut Win, log: &mut Steps, node: &str, field: &str, value: &str) {
    if h.state().selected() != Some(node_id(h, node)) {
        click_card(h, node);
    }
    type_into(h, field, value);
    log.mark(h, &format!("setting {node}'s {field}"));
    assert!(h.state().toasts.is_empty(), "{node} {field}: {:?}", h.state().toasts);
}

fn wire(h: &mut Win, log: &mut Steps, from: &str, to: &str) {
    connect(h, from, to);
    log.mark(h, &format!("connecting {from} to {to}"));
    let (node, input) = to.split_once('.').unwrap();
    let id = node_id(h, node);
    let src = h.state().session().comp().node(id).unwrap().inputs[input].clone();
    let src = src.unwrap_or_else(|| panic!("{from} to {to} didn't connect"));
    assert_eq!(src.node, node_id(h, from.split_once('.').unwrap().0), "{from} to {to}");
}

/// What a group holds, by name: each node's type, parameters, and where
/// each input comes from, through the group's Input nodes.
fn inside(comp: &Comp, group: Id) -> BTreeMap<String, Json> {
    let g = comp.node(group).unwrap();
    let inner: &Graph = g.graph.as_ref().unwrap();
    let mut out = BTreeMap::new();
    for n in inner.nodes.values().filter(|n| n.ty.id != "protostar.input" && n.ty.id != "protostar.output") {
        let inputs: BTreeMap<&String, Json> = n
            .inputs
            .iter()
            .filter_map(|(i, s)| Some((i, s.as_ref()?)))
            .filter_map(|(i, s)| {
                let from = &inner.nodes[&s.node];
                if from.ty.id != "protostar.input" {
                    return Some((i, json!([from.name, s.port])));
                }
                let outer = g.inputs.get(&from.name)?.as_ref()?;
                Some((i, json!([comp.node(outer.node).unwrap().name, outer.port])))
            })
            .collect();
        out.insert(n.name.clone(), json!({"type": n.ty, "params": n.params, "inputs": inputs}));
    }
    out
}

/// Undoes every step with Ctrl+Z, then redoes every one, checking the comp
/// at each against what it was.
fn there_and_back(h: &mut Win, log: &Steps) {
    let total = h.state().session().log().0.len();
    assert_eq!(log.0.len(), total + 1, "every undo step was one thing the artist did");
    for n in (0..total).rev() {
        h.key_press_modifiers(CTRL, Key::Z);
        h.step();
        assert_eq!(h.state().session().log().0.len(), n);
        assert_eq!(h.state().session().comp().document(), log.0[&n], "undone to step {n}");
    }
    for n in 1..=total {
        h.key_press_modifiers(CTRL_SHIFT, Key::Z);
        h.step();
        assert_eq!(h.state().session().comp().document(), log.0[&n], "redone to step {n}");
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn build_shot_1_by_hand_and_apply_its_recipe_both_undoable_step_by_step() {
    let Some(mut h) = app(Options::default(), [3400.0, 1200.0]) else { return };
    // The graph at full height, for nodes laid out by hand.
    h.state_mut().use_layout("Canvas");
    h.state_mut().send(json!({"cmd": "comp.set_settings", "frames": {"first": 1001, "last": 1024},
        "format": {"width": 960, "height": 540, "aspect": 1.0}}));
    steps(&mut h, 2);
    let mut log = Steps(BTreeMap::from([(1, h.state().session().comp().document())]));

    // The sources.
    let shot = media();
    add(&mut h, &mut log, "Read", "Plate", [0.0, 0.0]);
    set(&mut h, &mut log, "Plate", "File", &slash(&shot.join("plate/sh_ex.####.exr")));
    add(&mut h, &mut log, "Read", "Background", [0.0, 4.0]);
    set(&mut h, &mut log, "Background", "File", &slash(&shot.join("background/bg_ex.exr")));
    add(&mut h, &mut log, "Roto", "Garbage", [0.0, 2.0]);
    wire(&mut h, &mut log, "Plate.out", "Garbage.in");
    // Its shapes are drawn in the viewer from M10; until then, by command.
    let shapes: Json = serde_json::from_str(protostar_nodes::plate::garbage_shapes()).unwrap();
    let garbage = node_id(&h, "Garbage");
    h.state_mut().send(json!({"cmd": "param.set", "node": garbage, "param": "shapes", "value": shapes}));
    log.mark(&h, "the garbage shapes");

    // The recipe's nodes, by hand.
    for (ty, name, cell) in [
        ("Despill", "Despill", [1.0, 0.0]),
        ("Keyer", "Key", [1.0, 2.0]),
        ("MatteOp", "GarbageOut", [1.0, 4.0]),
        ("Erode", "Choke", [2.0, 4.0]),
        ("EdgeBlur", "EdgeSoften", [2.0, 2.0]),
        ("CopyMatte", "CutOut", [2.0, 0.0]),
        ("Merge", "OverBackground", [3.0, 0.0]),
        ("LightWrap", "LightWrap", [3.0, 2.0]),
        ("Grain", "GrainMatch", [3.0, 4.0]),
    ] {
        add(&mut h, &mut log, ty, name, cell);
    }
    shoot(&mut h, "by-hand-nodes");
    for (from, to) in [
        ("Plate.out", "Despill.in"),
        ("Plate.out", "Key.in"),
        ("Key.matte", "GarbageOut.a"),
        ("Garbage.matte", "GarbageOut.garbage"),
        ("GarbageOut.out", "Choke.in"),
        ("Choke.out", "EdgeSoften.in"),
        ("Despill.out", "CutOut.in"),
        ("EdgeSoften.out", "CutOut.matte"),
        ("CutOut.out", "OverBackground.a"),
        ("Background.out", "OverBackground.b"),
        ("OverBackground.out", "LightWrap.in"),
        ("EdgeSoften.out", "LightWrap.matte"),
        ("Background.out", "LightWrap.background"),
        ("LightWrap.out", "GrainMatch.in"),
    ] {
        wire(&mut h, &mut log, from, to);
    }
    for (node, field, value) in [
        ("Despill", "Screen colour R", "0.05"),
        ("Despill", "Screen colour G", "0.3"),
        ("Despill", "Screen colour B", "0.08"),
        ("Key", "Screen colour R", "0.05"),
        ("Key", "Screen colour G", "0.3"),
        ("Key", "Screen colour B", "0.08"),
        ("Key", "Clip black", "0.15"),
        ("Key", "Clip white", "0.7"),
        ("Choke", "Size", "0"),
        ("EdgeSoften", "Size X", "2"),
        ("EdgeSoften", "Size Y", "2"),
        ("LightWrap", "Intensity", "0.2"),
        ("GrainMatch", "Amount", "0.3"),
    ] {
        set(&mut h, &mut log, node, field, value);
    }

    // The nine in a group, with an Output inside for the result.
    h.state_mut().selection.clear();
    h.step();
    for n in
        ["Despill", "Key", "GarbageOut", "Choke", "EdgeSoften", "CutOut", "OverBackground", "LightWrap", "GrainMatch"]
    {
        h.get_by_role_and_label(Role::Button, n).click_modifiers(Modifiers::SHIFT);
        h.step();
    }
    assert_eq!(h.state().selection.len(), 9);
    h.key_press_modifiers(CTRL, Key::G);
    steps(&mut h, 2);
    log.mark(&h, "grouping");
    type_into(&mut h, "Name", "HandKey");
    log.mark(&h, "naming the group");
    let hand = h.state().selected().unwrap();
    click_card(&mut h, "HandKey");
    h.key_press(Key::Enter);
    steps(&mut h, 3);
    click_card(&mut h, "GrainMatch");
    h.key_press(Key::Tab);
    steps(&mut h, 2);
    h.get_by_role_and_label(Role::TextInput, "Search").type_text("Output");
    h.step();
    h.key_press(Key::Enter);
    steps(&mut h, 2);
    log.mark(&h, "the group's output");
    shoot(&mut h, "by-hand-inside");
    h.key_press(Key::Escape);
    steps(&mut h, 2);
    assert_eq!(h.state().selected(), Some(hand), "Esc goes up, the group selected");
    h.key_press(Key::Num1);
    settle(&mut h);
    log.mark(&h, "the group in slot 1");
    assert!(h.state().viewer.error.is_none(), "{:?}", h.state().viewer.error);
    h.key_press_modifiers(Modifiers::SHIFT, Key::F);
    steps(&mut h, 2);
    shoot(&mut h, "by-hand");
    let by_hand = h.state().viewer.read_back(0).unwrap();

    // The recipe from the browser: a click, its slots suggested by name, no
    // first pass so its values are the ones typed above.
    pane_tab(&mut h, "Recipes");
    steps(&mut h, 2);
    h.get_by_label("Use Green or blue screen key").click();
    steps(&mut h, 2);
    let form = h.state().form.clone().expect("the slot form");
    let slot = |n: &str| form.slots.iter().find(|(s, _)| s == n).unwrap().1.as_ref().map(|s| s.node);
    assert_eq!(slot("plate"), Some(node_id(&h, "Plate")));
    assert_eq!(slot("background"), Some(node_id(&h, "Background")));
    assert_eq!(slot("garbage"), Some(node_id(&h, "Garbage")));
    shoot(&mut h, "recipe-form");
    h.get_by_label("Set it up from the footage").click();
    h.step();
    h.get_by_label("Apply").click();
    steps(&mut h, 3);
    assert!(h.state().form.is_none(), "applied: {:?}", h.state().form);
    log.mark(&h, "the recipe");
    let applied = h.state().selected().expect("the recipe's group is selected");

    // The same graph, and the same picture.
    let comp = h.state().session().comp();
    let (a, b) = (inside(comp, hand), inside(comp, applied));
    assert_eq!(a.keys().collect::<Vec<_>>(), b.keys().collect::<Vec<_>>());
    for (name, n) in &a {
        assert_eq!(n, &b[name], "{name}, by hand and from the recipe");
    }
    h.key_press(Key::Num2);
    settle(&mut h);
    log.mark(&h, "the recipe in slot 2");
    shoot(&mut h, "from-recipe");
    let from_recipe = h.state().viewer.read_back(0).unwrap();
    assert_eq!((from_recipe.0, from_recipe.1), (by_hand.0, by_hand.1));
    let off = from_recipe.2.iter().zip(&by_hand.2).filter(|(a, b)| a != b).count();
    assert_eq!(off, 0, "of {} pixels, the two render the same", by_hand.2.len());

    // Undo and redo, step by step. The first entry is the comp's settings,
    // sent before the artist began.
    log.0.insert(0, {
        let mut c = Comp::from_text(&log.0[&1].to_string()).unwrap();
        c.settings = Comp::new().settings;
        c.document()
    });
    there_and_back(&mut h, &log);
    settle(&mut h);
    println!("{} undo steps", log.0.len() - 1);
}
