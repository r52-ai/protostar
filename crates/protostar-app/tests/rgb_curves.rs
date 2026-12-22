// SPDX-License-Identifier: MIT OR Apache-2.0
//! Exercise the colour editor through the real Properties and GPU Viewer.
mod common;

use common::{app, drag, node_id, settle, shoot, steps, type_into};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use protostar_app::layout::Pane;
use protostar_app::{App, Options};
use protostar_graph::curve;
use serde_json::json;

type Win = egui_kittest::Harness<'static, App>;

fn editor(name: &str, flow: bool) -> Option<Win> {
    let folder = common::temp(name);
    let mut h = app(
        Options { layout: Some(folder.join("layout.json")), ..Options::default() },
        if flow { [1800., 1200.] } else { [1440., 960.] },
    )?;
    if flow {
        h.state_mut().use_layout("Flow");
    }
    h.state_mut()
        .try_send(json!({"cmd":"comp.set_settings","format":{"width":320,"height":180,"aspect":1.0}}))
        .unwrap();
    h.state_mut()
        .try_send(
            json!({"cmd":"node.add","type":"protostar.constant@1","name":"Grey","params":{"colour":[0.5,0.5,0.5,1.0]}}),
        )
        .unwrap();
    let src = node_id(&h, "Grey");
    h.state_mut().try_send(json!({"cmd":"node.add","type":"protostar.curves@1","name":"Tone","pos":[150.,160.],"inputs":{"in":{"node":src}}})).unwrap();
    let node = node_id(&h, "Tone");
    h.state_mut().try_send(json!({"cmd":"viewer.set_slot","slot":"1","node":node})).unwrap();
    h.state_mut().selection = vec![node];
    h.state_mut().show_pane(Pane::Properties);
    settle(&mut h);
    steps(&mut h, 3);
    Some(h)
}

fn pixel(h: &Win) -> [u8; 4] {
    let (w, height, px) = h.state().viewer.read_back(0).unwrap();
    px[(height / 2 * w + w / 2) as usize]
}

fn points(h: &Win, name: &str) -> Vec<[f64; 2]> {
    let node = node_id(h, "Tone");
    let plain = h.state().session().comp().node(node).unwrap().params[name].at(1001.).unwrap();
    curve::points(&plain).unwrap()
}

fn click(h: &mut Win, label: &str) {
    h.get_by_label(label).click();
    steps(h, 3);
}

#[test]
fn curves_add_drag_undo_and_redraw() {
    let Some(mut h) = editor("curve-drag", false) else { return };
    let grey = pixel(&h);
    shoot(&mut h, "curves-start");
    click(&mut h, "Add");
    assert_eq!(points(&h, "master"), vec![[0., 0.], [0.5, 0.5], [1., 1.]]);
    let rect = h.get_by_label("Curve plot").rect();
    let center = rect.center() + egui::vec2(10.5, -5.5);
    let history = h.state().session().log().0.len();
    drag(&mut h, center, center - egui::vec2(0., 36.));
    settle(&mut h);
    assert!(points(&h, "master")[1][1] > 0.6);
    assert_eq!(h.state().session().log().0.len(), history + 1);
    assert!(pixel(&h)[0] > grey[0] + 10);
    shoot(&mut h, "curves-drag");
    h.state_mut().try_send(json!({"cmd":"undo"})).unwrap();
    settle(&mut h);
    assert_eq!(points(&h, "master")[1], [0.5, 0.5]);
    assert_eq!(pixel(&h), grey);
    click(&mut h, "Remove");
    assert_eq!(points(&h, "master").len(), 2);
    click(&mut h, "Curve plot");
    assert_eq!(points(&h, "master").len(), 3);
    click(&mut h, "Reset");
    assert_eq!(points(&h, "master"), vec![[0., 0.], [1., 1.]]);
}

#[test]
fn curves_precise_single_channel_and_hdr() {
    let Some(mut h) = editor("curve-fields", true) else { return };
    let grey = pixel(&h);
    shoot(&mut h, "curves-wide");
    click(&mut h, "Blue");
    click(&mut h, "Add");
    type_into(&mut h, "Curve Output", "0.25");
    settle(&mut h);
    assert_eq!(points(&h, "blue")[1], [0.5, 0.25]);
    let warm = pixel(&h);
    // ACEScg to display RGB mixes channels. Check isolation before the view.
    let node = node_id(&h, "Tone");
    let sample =
        h.state_mut().try_send(json!({"cmd":"frame.sample","node":node,"frame":1001,"points":[[100,100]]})).unwrap();
    assert_eq!(sample["layers"]["rgba"]["points"][0]["value"], json!([0.5, 0.5, 0.25, 1.0]));
    assert!(warm[2] + 25 < grey[2]);
    shoot(&mut h, "curves-blue");
    click(&mut h, "Next curve point");
    type_into(&mut h, "Curve Input", "4");
    type_into(&mut h, "Curve Output", "2.5");
    assert_eq!(points(&h, "blue")[2], [4., 2.5]);
    h.get_by_role_and_label(Role::ComboBox, "Curve range").click();
    steps(&mut h, 3);
    click(&mut h, "HDR  −1 to 4");
    shoot(&mut h, "curves-hdr");
    type_into(&mut h, "Curve Input", "0.1");
    assert_eq!(points(&h, "blue")[2], [4., 2.5]);
}

#[test]
fn curves_run_before_the_view_lut_and_mix_is_animatable() {
    let Some(mut h) = editor("curve-display", true) else { return };
    let cube = common::temp("curve-cube").join("negative.cube");
    // A small negative display cube distinguishes grading before vs after the view.
    std::fs::write(&cube, "LUT_3D_SIZE 2\n1 1 1\n0 1 1\n1 0 1\n0 0 1\n1 1 0\n0 1 0\n1 0 0\n0 0 0\n").unwrap();
    h.state_mut()
        .try_send(json!({"cmd":"comp.set_settings","colour":{
        "config":"builtin:aces-cg","working":"ACEScg","display_lut":{"path":common::slash(&cube)}}}))
        .unwrap();
    click(&mut h, "Add");
    type_into(&mut h, "Curve Output", "0.75");
    settle(&mut h);
    let graded = pixel(&h);
    // The grade maps 0.5 to 0.75. The display cube then maps 0.75 to 0.25.
    assert!(graded[..3].iter().all(|c| c.abs_diff(64) <= 1), "{graded:?}");
    let node = node_id(&h, "Tone");
    h.state_mut().try_send(json!({"cmd":"param.animate","node":node,"param":"mix","frame":1001})).unwrap();
    h.state_mut().try_send(json!({"cmd":"param.set","node":node,"param":"mix","frame":1002,"value":0.0})).unwrap();
    h.state_mut().frame = 1002.;
    settle(&mut h);
    let bypassed = pixel(&h);
    assert!(bypassed[..3].iter().all(|c| c.abs_diff(128) <= 1), "{bypassed:?}");
    h.state_mut().frame = 1001.;
    settle(&mut h);
    assert_eq!(pixel(&h), graded);
}

#[test]
#[ignore = "set PROTOSTAR_CURVES_REVIEW to a local comp with an edited Curves node in slot 1 and its input in slot 2"]
fn review_curves_on_a_local_shot() {
    let comp = std::path::PathBuf::from(std::env::var_os("PROTOSTAR_CURVES_REVIEW").unwrap());
    let options = Options { comp: Some(comp), journal: false, ..Options::default() };
    let mut h = app(options, [1920., 1200.]).expect("GPU needed for a review");
    h.state_mut().use_layout("Flow");
    let slots = &h.state().session().comp().viewer.slots;
    let (look, preview) = (slots["1"], slots["2"]);
    assert!(h.state().session().comp().node(look).unwrap().ty.is("protostar.curves"));
    h.state_mut().selection = vec![look];
    h.state_mut().show_pane(Pane::Properties);
    h.state_mut().graph.frame(Vec::new());
    let range = &h.state().session().comp().settings.frames;
    h.state_mut().frame = range.first.midpoint(range.last) as f64;
    settle(&mut h);
    steps(&mut h, 6);
    assert!(h.state().viewer.error.is_none());
    h.get_by_label("Curve plot");
    let graded = h.state().viewer.read_back(0).unwrap().2;
    shoot(&mut h, "curves-look");
    h.state_mut().try_send(json!({"cmd":"viewer.set_slot","slot":"1","node":preview})).unwrap();
    settle(&mut h);
    assert!(h.state().viewer.error.is_none());
    let before = h.state().viewer.read_back(0).unwrap().2;
    assert_eq!(graded.len(), before.len());
    assert!(graded.iter().zip(&before).any(|(a, b)| a != b));
}
