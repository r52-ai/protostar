// SPDX-License-Identifier: MIT OR Apache-2.0
//! Image layers in Properties (ui-design.md, Image layers; ADR 0066), and
//! what can be animated beside them: Merge's layers are picked from the
//! images connected to it, none is swapped for another, and none is ever
//! the value K keys.

mod common;

use common::{multilayer, node_id, settle, shoot, slash, started, steps, temp, until};
use egui::Key;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use protostar_app::images::{self, Known};
use protostar_app::{App, Options};
use protostar_graph::Id;
use serde_json::{Value as Json, json};

type Win = Harness<'static, App>;

const W: u32 = common::LAYERED[0];
const H: u32 = common::LAYERED[1];

fn ok(h: &mut Win, r: Json) -> Json {
    let v = h.state_mut().send(r.clone());
    v.unwrap_or_else(|| panic!("{r}: {:?}", h.state().toasts))
}

/// The render over a ramp, with a Dot in the render's wire, and the Merge
/// selected and viewed.
fn merge(name: &str, size: [f32; 2]) -> Option<(Win, Id)> {
    let path = multilayer(&temp(name));
    let mut h = started(Options::default(), size)?;
    ok(
        &mut h,
        json!({"cmd": "comp.set_settings", "frames": {"first": 1, "last": 48},
        "format": {"width": W, "height": H, "aspect": 1.0}}),
    );
    let nodes = json!([
        {"name": "CGBeauty", "type": "read", "pos": [0, 0], "params": {"path": slash(&path)}},
        {"name": "Joint", "type": "dot", "pos": [60, 110], "inputs": {"in": "CGBeauty"}},
        {"name": "Sky", "type": "ramp", "pos": [280, 0], "params": {"start": [0, 0], "end": [0, H],
            "start_colour": [0.02, 0.03, 0.09, 1], "end_colour": [0.2, 0.3, 0.4, 1]}},
        {"name": "Comp", "type": "merge", "pos": [280, 200], "inputs": {"a": "Joint", "b": "Sky"}}
    ]);
    ok(&mut h, json!({"cmd": "graph.build", "nodes": nodes}));
    let id = node_id(&h, "Comp");
    ok(&mut h, json!({"cmd": "viewer.set_slot", "slot": "1", "node": id}));
    h.state_mut().use_layout("Focus");
    h.state_mut().selection = vec![id];
    h.state_mut().graph.frame(Vec::new());
    settle(&mut h);
    read(&mut h);
    Some((h, id))
}

/// Waits for the layers the lists asked about.
fn read(h: &mut Win) {
    steps(h, 2);
    until(h, "the layers", |h| h.state().images.settled());
    steps(h, 2);
}

fn value(h: &Win, id: Id, param: &str) -> String {
    h.state().session().comp().node(id).unwrap().params[param].at(1.0).unwrap().as_str().unwrap().to_owned()
}

/// What a heading says of the settings folded under it.
fn told(h: &Win, name: &str) -> String {
    h.get_by_role_and_label(Role::Button, name).accesskit_node().value().unwrap_or_default()
}

fn press(h: &mut Win, label: &str) {
    h.get_by_role_and_label(Role::Button, label).click();
    steps(h, 3);
}

fn open(h: &mut Win, list: &str) {
    h.get_by_role_and_label(Role::ComboBox, list).click();
    steps(h, 3);
}

fn undos(h: &Win) -> usize {
    h.state().session().log().0.len()
}

#[test]
fn a_merge_names_its_inputs_and_picks_their_layers() {
    let Some((mut h, id)) = merge("layers", [1600.0, 960.0]) else { return };
    // As it comes: folded, its routing told, and what A and B are.
    assert_eq!(told(&h, "Image layers"), "A rgba · B rgba → rgba");
    assert!(h.query_by_role_and_label(Role::ComboBox, "A layer").is_none());
    h.get_by_label("A is CGBeauty");
    h.get_by_label("B is Sky");
    h.get_by_label("Place A over B, using the alpha of A.");
    shoot(&mut h, "merge-rgba");

    press(&mut h, "Image layers");
    read(&mut h);
    shoot(&mut h, "merge-layers");
    let n = undos(&h);
    open(&mut h, "A layer");
    for l in ["rgba", "key", "rim", "depth"] {
        assert!(h.query_by_role_and_label(Role::Button, l).is_some(), "{l} is in the file");
    }
    shoot(&mut h, "merge-list");
    press(&mut h, "key");
    assert_eq!((value(&h, id, "a_layer"), value(&h, id, "b_layer")), ("key".into(), "rgba".into()));
    assert_eq!(undos(&h), n + 1);
    h.state_mut().send(json!({"cmd": "undo"}));
    steps(&mut h, 2);
    assert_eq!(value(&h, id, "a_layer"), "rgba");
    // B's are its own: a ramp has rgba and no lights.
    read(&mut h);
    open(&mut h, "B layer");
    assert!(h.query_by_role_and_label(Role::Button, "key").is_none());
    h.key_press(Key::Escape);
    steps(&mut h, 2);

    // Found by what is typed, and Enter takes the first.
    open(&mut h, "A layer");
    h.get_by_role_and_label(Role::TextInput, "Find a layer").click();
    steps(&mut h, 2);
    h.get_by_role_and_label(Role::TextInput, "Find a layer").type_text("de");
    steps(&mut h, 2);
    assert!(h.query_by_role_and_label(Role::Button, "key").is_none());
    h.key_press(Key::Enter);
    steps(&mut h, 3);
    assert_eq!(value(&h, id, "a_layer"), "depth");
}

#[test]
fn a_layer_that_is_gone_stays_named_until_the_artist_picks() {
    let Some((mut h, id)) = merge("missing", [1600.0, 960.0]) else { return };
    ok(&mut h, json!({"cmd": "param.set", "node": id, "param": "a_layer", "value": "volume"}));
    read(&mut h);
    // It opens by itself, and says so.
    h.get_by_role_and_label(Role::ComboBox, "A layer");
    assert!(h.query_by_label_contains("CGBeauty has no layer volume").is_some());
    assert_eq!(value(&h, id, "a_layer"), "volume", "nothing was swapped");
    shoot(&mut h, "merge-missing");
    press(&mut h, "Image layers");
    assert_eq!(told(&h, "Image layers"), "A volume (missing) · B rgba → rgba");
    press(&mut h, "Image layers");
    press(&mut h, "Use rgba");
    assert_eq!(value(&h, id, "a_layer"), "rgba");
}

#[test]
fn a_result_goes_in_a_new_layer_and_is_viewed_there() {
    let Some((mut h, id)) = merge("new", [1600.0, 960.0]) else { return };
    press(&mut h, "Image layers");
    read(&mut h);
    let name = |h: &mut Win, text: &str| {
        h.get_by_role_and_label(Role::TextInput, "Write to: new layer").click();
        steps(h, 2);
        h.get_by_role_and_label(Role::TextInput, "Write to: new layer").type_text(text);
        steps(h, 2);
        press(h, "Create the typed name");
    };
    open(&mut h, "Write to");
    press(&mut h, "Create the typed name");
    assert!(h.query_by_label("Give it a name.").is_some());
    name(&mut h, "rgba");
    assert!(h.query_by_label_contains("rgba is already there").is_some());
    assert_eq!(value(&h, id, "output"), "rgba");
    h.key_press(Key::Escape);
    steps(&mut h, 2);
    open(&mut h, "Write to");
    name(&mut h, "light");
    assert_eq!(value(&h, id, "output"), "light");
    press(&mut h, "View light");
    settle(&mut h);
    assert_eq!(h.state().viewer.layer, "light");
    assert!(h.state().viewer.error.is_none(), "{:?}", h.state().viewer.error);
    shoot(&mut h, "merge-new-layer");
}

#[test]
fn what_is_not_known_is_said_and_a_name_can_be_typed() {
    let Some((mut h, id)) = merge("unknown", [1600.0, 960.0]) else { return };
    let names = h.state().session().registry().latest("protostar.merge").unwrap();
    let names = names.param("a_layer").unwrap().layers.clone().unwrap();
    let known = |h: &Win| {
        let s = h.state();
        images::look(&s.images, s.session().comp(), id, &names, "rgba").known
    };
    assert!(matches!(known(&h), Known::Layers(l) if l.len() == 4), "read through the Dot");
    press(&mut h, "Image layers");

    let cg = node_id(&h, "CGBeauty");
    ok(&mut h, json!({"cmd": "param.set", "node": cg, "param": "path", "value": "Z:/gone/cg.exr"}));
    read(&mut h);
    until(&mut h, "it is found gone", |h| {
        let s = h.state();
        matches!(images::look(&s.images, s.session().comp(), id, &names, "rgba").known, Known::Unavailable(_))
    });
    steps(&mut h, 2);
    open(&mut h, "A layer");
    h.get_by_role_and_label(Role::TextInput, "A layer: type a name").click();
    steps(&mut h, 2);
    h.get_by_role_and_label(Role::TextInput, "A layer: type a name").type_text("key");
    press(&mut h, "Use the typed name");
    assert_eq!(value(&h, id, "a_layer"), "key");
    shoot(&mut h, "merge-unavailable");

    ok(&mut h, json!({"cmd": "node.disconnect", "node": id, "input": "a"}));
    steps(&mut h, 3);
    assert_eq!(known(&h), Known::NotConnected);
    shoot(&mut h, "merge-disconnected");
}

#[test]
fn a_search_finds_what_is_folded() {
    let Some((mut h, _)) = merge("search", [1600.0, 960.0]) else { return };
    h.state_mut().props.filter = "image layers".into();
    steps(&mut h, 3);
    h.get_by_role_and_label(Role::ComboBox, "Write to");
    h.state_mut().props.filter = "sky".into();
    steps(&mut h, 3);
    h.get_by_role_and_label(Role::ComboBox, "B layer");
    assert!(h.query_by_role_and_label(Role::ComboBox, "A layer").is_none());
    h.state_mut().props.filter.clear();
    steps(&mut h, 3);
    assert!(h.query_by_role_and_label(Role::ComboBox, "B layer").is_none(), "folded again");
}

#[test]
fn only_what_can_be_animated_is_what_k_keys() {
    let Some((mut h, id)) = merge("animated", [1600.0, 960.0]) else { return };
    let mix = Some((id, "mix".to_owned()));
    assert_eq!(h.state().active(), None, "nothing has keys");
    press(&mut h, "Image layers");
    read(&mut h);
    // A setting that can't change over time never is, and gets no key.
    open(&mut h, "Write to");
    h.key_press(Key::Escape);
    steps(&mut h, 2);
    assert_eq!(h.state().fields.focused, Some((id, "output".into())), "the help is about it");
    assert_eq!(h.state().active(), None);
    let n = undos(&h);
    h.key_press(Key::K);
    steps(&mut h, 2);
    assert_eq!(undos(&h), n);
    assert!(h.state().toasts.iter().any(|t| t.text.contains("Write to can't change over time")));
    h.state_mut().toasts.clear();
    steps(&mut h, 2);

    // Mix is; and stays so while a still setting is looked at.
    press(&mut h, "Key Mix");
    assert_eq!(h.state().active(), mix);
    open(&mut h, "Write to");
    assert_eq!(h.state().active(), mix);
    // K while a name is typed is a letter.
    let n = undos(&h);
    h.get_by_role_and_label(Role::TextInput, "Write to: new layer").click();
    steps(&mut h, 2);
    h.get_by_role_and_label(Role::TextInput, "Write to: new layer").type_text("k");
    h.key_press(Key::K);
    steps(&mut h, 2);
    assert_eq!(undos(&h), n, "no key was set or removed");
    h.key_press(Key::Escape);
    steps(&mut h, 2);
    press(&mut h, "Image layers");
    h.state_mut().frame = 20.0;
    steps(&mut h, 2);
    h.key_press(Key::K);
    steps(&mut h, 2);
    let keys = h.state().session().comp().node(id).unwrap().params["mix"].keys().len();
    assert_eq!(keys, 2, "K keys Mix");
}

#[test]
fn screen_pick_uses_the_unkeyed_input_and_keeps_the_viewer_slots() {
    let Some(mut h) = started(Options::default(), [1600.0, 960.0]) else { return };
    ok(
        &mut h,
        json!({"cmd":"graph.build","nodes":[
        {"name":"Plate","type":"constant","params":{"colour":[0.125,0.75,0.25,1]}},
        {"name":"Key","type":"keyer","inputs":{"in":"Plate"}}]}),
    );
    let id = node_id(&h, "Key");
    ok(&mut h, json!({"cmd":"viewer.set_slot","slot":"1","node":id}));
    h.state_mut().selection = vec![id];
    h.state_mut().use_layout("Focus");
    settle(&mut h);
    let before = undos(&h);
    let slots = h.state().session().comp().viewer.slots.clone();
    press(&mut h, "View Matte");
    assert_eq!(h.state().viewer.peek.as_ref().unwrap().part, "matte");
    press(&mut h, "View White");
    settle(&mut h);
    let white = h.state().viewer.read_back(0).unwrap();
    press(&mut h, "View Result");
    settle(&mut h);
    assert!(white != h.state().viewer.read_back(0).unwrap());
    press(&mut h, "Sample screen");
    settle(&mut h);
    assert_eq!(h.state().viewer.peek.as_ref().unwrap().part, "in");
    let pos = h.state().viewer.image_rect.unwrap().center();
    h.event(egui::Event::PointerMoved(pos));
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        steps(&mut h, 2);
    }
    let sample =
        h.state().session().comp().node(id).unwrap().params["screen_colour"].at(1.0).unwrap().numbers().unwrap();
    assert_eq!(sample, vec![0.125, 0.75, 0.25, 1.0]);
    assert!(h.state().viewer.peek.is_none());
    assert_eq!(before + 1, undos(&h));
    assert_eq!(h.state().session().comp().viewer.slots, slots);
}

#[test]
fn the_inputs_are_looked_at_without_an_edit() {
    let Some((mut h, id)) = merge("peek", [1600.0, 960.0]) else { return };
    ok(&mut h, json!({"cmd": "param.set", "node": id, "param": "a_layer", "value": "rim"}));
    let n = undos(&h);
    let slots = h.state().session().comp().viewer.slots.clone();
    let picture = |h: &mut Win| {
        steps(h, 2);
        settle(h);
        assert!(h.state().viewer.error.is_none(), "{:?}", h.state().viewer.error);
        h.state().viewer.read_back(0).unwrap()
    };
    let result = picture(&mut h);
    press(&mut h, "View A");
    let a = picture(&mut h);
    assert_eq!(h.state().viewer.layer, "rim", "A is seen by the layer the Merge reads");
    shoot(&mut h, "merge-peek-a");
    press(&mut h, "View B");
    let b = picture(&mut h);
    assert_eq!(h.state().viewer.layer, "rgba");
    assert!(a != b && b != result && a != result, "three pictures");
    // The layer picked while A is looked at is the one seen.
    press(&mut h, "View A");
    ok(&mut h, json!({"cmd": "param.set", "node": id, "param": "a_layer", "value": "key"}));
    steps(&mut h, 2);
    assert_eq!(h.state().viewer.layer, "key");
    ok(&mut h, json!({"cmd": "param.set", "node": id, "param": "a_layer", "value": "rim"}));
    press(&mut h, "View Result");
    assert!(picture(&mut h) == result);
    assert_eq!(h.state().viewer.layer, "rgba");
    assert_eq!(undos(&h), n + 2, "only the layers picked are edits");
    assert_eq!(h.state().session().comp().viewer.slots, slots);

    // On to another node, and the viewer is back on its slot.
    press(&mut h, "View B");
    h.state_mut().selection = vec![node_id(&h, "Sky")];
    steps(&mut h, 3);
    assert!(h.state().viewer.peek.is_none());
    assert!(h.query_by_label("View A").is_none());
}
