// SPDX-License-Identifier: MIT OR Apache-2.0
mod common;
use common::{app, node_id, settle, shoot, slash, steps};
use egui_kittest::kittest::Queryable;
use protostar_app::Options;
use protostar_graph::Plain;
use serde_json::json;

#[test]
fn aperture_presets_are_one_edit_and_keep_the_focus_pull() {
    let Some(mut h) = app(Options::default(), [1740., 1080.]) else { return };
    h.state_mut().open_example("shape-bokeh");
    let iris = node_id(&h, "Iris");
    let rack = node_id(&h, "FocusPull");
    h.state_mut().selection = vec![iris];
    settle(&mut h);
    steps(&mut h, 5);
    assert!(h.state().viewer.error.is_none(), "{:?}", h.state().viewer.error);
    if let Some(dir) = std::env::var_os("PROTOSTAR_APP_SHOTS") {
        let path = slash(&std::path::Path::new(&dir).join("Defocus-Lab.comp"));
        h.state_mut().send(json!({"cmd":"session.save_as","path":path})).unwrap();
    }
    steps(&mut h, 5);
    shoot(&mut h, "bokeh-hex");
    let before = h.state().session().comp().node(iris).unwrap().params.clone();
    let n = h.state().session().log().0.len();
    h.get_by_label("Anamorphic").click();
    steps(&mut h, 4);
    settle(&mut h);
    assert_eq!(h.state().session().log().0.len(), n + 1);
    assert_eq!(h.state().session().comp().node(iris).unwrap().params["aspect"].at(1001.), Some(Plain::Float(0.5)));
    assert!(h.query_by_label("Blade count").is_none());
    shoot(&mut h, "bokeh-oval");
    h.state_mut().send(json!({"cmd":"undo"})).unwrap();
    settle(&mut h);
    assert_eq!(before, h.state().session().comp().node(iris).unwrap().params);
    h.state_mut().send(json!({"cmd":"redo"})).unwrap();
    settle(&mut h);
    assert_eq!(h.state().session().comp().node(iris).unwrap().params["aspect"].at(1001.), Some(Plain::Float(0.5)));
    h.state_mut().send(json!({"cmd":"undo"})).unwrap();
    settle(&mut h);
    h.get_by_label("Pentagon").click();
    steps(&mut h, 4);
    settle(&mut h);
    assert_eq!(h.state().session().comp().node(iris).unwrap().params["blades"].at(1001.), Some(Plain::Int(5)));
    h.state_mut().send(json!({"cmd":"undo"})).unwrap();
    h.state_mut().selection = vec![rack];
    h.get_by_label("4  FocusPull").click();
    steps(&mut h, 5);
    settle(&mut h);
    shoot(&mut h, "bokeh-near");
    let focus = h.state().session().comp().node(rack).unwrap().params["focus"].clone();
    assert_eq!(focus.at(1001.), Some(Plain::Float(2.)));
    assert_eq!(focus.at(1018.), Some(Plain::Float(4.)));
    assert_eq!(focus.at(1041.), Some(Plain::Float(2.)));
    h.state_mut().frame = 1018.;
    steps(&mut h, 5);
    settle(&mut h);
    shoot(&mut h, "bokeh-far");
    h.get_by_label("Anamorphic").click();
    steps(&mut h, 4);
    settle(&mut h);
    assert_eq!(h.state().session().comp().node(rack).unwrap().params["focus"], focus);
    assert!(h.state().viewer.error.is_none());

    // A preset may change the iris over a focus pull, but it cannot
    // replace an animated iris. Check both the UI and the stored keys.
    for (frame, value) in [(1001, 0.5), (1018, 0.7)] {
        h.state_mut().send(json!({"cmd":"key.set","node":rack,"param":"aspect","frame":frame,"value":value})).unwrap();
    }
    steps(&mut h, 4);
    settle(&mut h);
    let keyed = h.state().session().comp().node(rack).unwrap().params.clone();
    let history = h.state().session().log().0.len();
    assert!(h.query_by_label_contains("Edit the keyed or linked aperture").is_some());
    h.get_by_label("Hexagon").click();
    steps(&mut h, 5);
    settle(&mut h);
    assert_eq!(h.state().session().comp().node(rack).unwrap().params, keyed);
    assert_eq!(h.state().session().log().0.len(), history);
}
