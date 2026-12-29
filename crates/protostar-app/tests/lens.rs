// SPDX-License-Identifier: MIT OR Apache-2.0
//! Exercise the real inspector, Viewer and single-command lens exports.
mod common;
use common::{app, node_id, settle, shoot, slash, steps};
use egui_kittest::{Harness, kittest::Queryable};
use protostar_app::{App, Options};
use protostar_graph::{Id, Plain};
use serde_json::json;

type Win = Harness<'static, App>;

fn ready(h: &mut Win) {
    settle(h);
    steps(h, 4);
    assert!(h.state().viewer.error.is_none(), "{:?}", h.state().viewer.error);
}
fn press(h: &mut Win, label: &str) {
    h.get_by_label(label).click();
    steps(h, 4);
    ready(h);
}
fn field(h: &Win, id: Id, name: &str) -> Plain {
    let s = h.state().session();
    s.comp().value_at(s.registry(), id, name, 1001.).unwrap()
}
fn save(h: &mut Win, name: &str) {
    if let Some(dir) = std::env::var_os("PROTOSTAR_APP_SHOTS") {
        let p = std::path::Path::new(&dir).join(format!("{name}.comp"));
        h.state_mut().send(json!({"cmd":"session.save_as","path":slash(&p)})).unwrap();
    }
}
#[test]
fn compare_link_create_apply_and_reopen() {
    let Some(mut h) = app(Options::default(), [1740., 1080.]) else { return };
    h.state_mut().open_example("check-a-lens");
    let correct = node_id(&h, "Correct");
    let plate = node_id(&h, "Plate");
    h.state_mut().selection = vec![correct];
    ready(&mut h);
    assert_eq!(h.state().session().comp().graph.nodes.len(), 6);
    save(&mut h, "Lens-Lab");
    shoot(&mut h, "lens-correct");
    press(&mut h, "2  Plate");
    shoot(&mut h, "lens-plate");
    press(&mut h, "1  Correct");
    let changes = h.state().session().log().0.len();
    press(&mut h, "Viewer grid");
    assert_eq!(h.state().session().log().0.len(), changes);
    shoot(&mut h, "lens-guides");
    press(&mut h, "Viewer grid");
    press(&mut h, "Valid area");
    assert_eq!(field(&h, correct, "output").as_str(), Some("valid"));
    shoot(&mut h, "lens-support");
    press(&mut h, "Image");
    let before = h.state().session().comp().graph.nodes.len();
    press(&mut h, "Add redistort");
    let inverse = h.state().selection[0];
    assert_eq!(field(&h, inverse, "direction").as_str(), Some("redistort"));
    assert_eq!(field(&h, inverse, "k1"), Plain::Float(0.22));
    assert_eq!(field(&h, inverse, "center"), Plain::floats([0., 0.]));
    assert_eq!(h.state().session().comp().node(inverse).unwrap().inputs["in"].as_ref().unwrap().node, correct);
    h.state_mut().send(json!({"cmd":"undo"})).unwrap();
    assert_eq!(h.state().session().comp().graph.nodes.len(), before);
    assert_eq!(h.state().session().comp().viewer.slots["1"], correct);
    h.state_mut().selection = vec![correct];
    ready(&mut h);
    press(&mut h, "Create ST map");
    let map = h.state().selection[0];
    assert_eq!(field(&h, map, "output").as_str(), Some("stmap"));
    assert_eq!(field(&h, correct, "output").as_str(), Some("image"));
    shoot(&mut h, "lens-uv");
    press(&mut h, "Apply to source");
    let st = h.state().selection[0];
    let n = h.state().session().comp().node(st).unwrap();
    assert!(n.ty.is("protostar.st-map"));
    assert_eq!(n.inputs["in"].as_ref().unwrap().node, plate);
    assert_eq!(n.inputs["map"].as_ref().unwrap().node, map);
    shoot(&mut h, "lens-mapped");
    h.state_mut().send(json!({"cmd":"node.rename","node":correct,"name":"FixLens"})).unwrap();
    h.state_mut().send(json!({"cmd":"param.set","node":correct,"param":"k1","value":0.15})).unwrap();
    let path = slash(&common::temp("linked-lens").join("new.comp"));
    h.state_mut().send(json!({"cmd":"session.save_as","path":path})).unwrap();
    h.state_mut().send(json!({"cmd":"session.open","path":path})).unwrap();
    assert_eq!(field(&h, map, "k1"), Plain::Float(0.15));
    ready(&mut h);
}
