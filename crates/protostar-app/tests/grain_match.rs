// SPDX-License-Identifier: MIT OR Apache-2.0
//! Match an insert to a patch of the actual Viewer output.
mod common;
use common::{app, node_id, settle, shoot, slash, steps};
use egui_kittest::{Harness, kittest::Queryable};
use protostar_app::{App, Options};
use protostar_graph::{Id, Plain};
use serde_json::json;
use std::time::{Duration, Instant};

type Win = Harness<'static, App>;
fn ready(h: &mut Win) {
    settle(h);
    steps(h, 4);
    assert!(h.state().viewer.error.is_none(), "{:?}", h.state().viewer.error);
}

fn click(h: &mut Win, p: [f64; 2]) {
    let pos = h.state().viewer.view_at.unwrap().to_screen(p);
    h.hover_at(pos);
    h.step();
    h.drag_at(pos);
    h.step();
    h.drop_at(pos);
    steps(h, 4);
}

fn wait_for(h: &mut Win, text: &str) {
    let start = Instant::now();
    while h.query_by_label_contains(text).is_none() {
        if start.elapsed() > Duration::from_secs(8) {
            shoot(h, "grain-timeout");
            panic!("no {text}");
        }
        std::thread::sleep(Duration::from_millis(5));
        h.step();
    }
    steps(h, 3);
}
fn value(h: &Win, node: Id, param: &str) -> Plain {
    let session = h.state().session();
    session.comp().value_at(session.registry(), node, param, h.state().frame).unwrap()
}
fn press(h: &mut Win, button: &str) {
    h.get_by_label(button).click();
    steps(h, 4);
    ready(h);
}
fn save(h: &mut Win, label: &str) {
    if let Some(dir) = std::env::var_os("PROTOSTAR_APP_SHOTS") {
        let file = std::path::Path::new(&dir).join(format!("{label}.comp"));
        h.state_mut().send(json!({"cmd":"session.save_as","path":slash(&file)})).unwrap();
    }
}

#[test]
fn sample_preview_apply_undo_and_reopen() {
    let Some(mut h) = app(Options::default(), [1740., 1080.]) else { return };
    h.state_mut().open_example("match-grain");
    let grain = node_id(&h, "Match");
    h.state_mut().selection = vec![grain];
    ready(&mut h);
    save(&mut h, "Grain-Start");
    shoot(&mut h, "grain-before");
    let history = h.state().session().log().0.len();
    let previous = h.state().session().comp().node(grain).unwrap().params.clone();
    press(&mut h, "Sample Viewer");
    press(&mut h, "Cancel sample");
    press(&mut h, "Sample Viewer");
    click(&mut h, [696., 270.]);
    wait_for(&mut h, "No measurable");
    assert!(h.query_by_label("Apply match").is_none());
    press(&mut h, "Sample Viewer");
    let centre = h.state().viewer.view_at.unwrap().to_screen([264., 270.]);
    h.hover_at(centre);
    steps(&mut h, 3);
    shoot(&mut h, "grain-sample");
    click(&mut h, [264., 270.]);
    wait_for(&mut h, "Proposed");
    assert_eq!(h.state().session().log().0.len(), history);
    assert_eq!(h.state().session().comp().node(grain).unwrap().params, previous);
    shoot(&mut h, "grain-review");
    press(&mut h, "Apply match");
    assert_eq!(h.state().session().log().0.len(), history + 1);
    assert_eq!(value(&h, grain, "amount"), Plain::Float(1.));
    assert_eq!(value(&h, grain, "seed"), Plain::Int(731));
    let shared = value(&h, grain, "shared_grain").as_f64().unwrap();
    assert!((shared - 0.74).abs() < 0.05, "{shared}");
    shoot(&mut h, "grain-after");
    assert!(h.query_by_label_contains("Match applied").is_some());
    let result = h.state().session().comp().node(grain).unwrap().params.clone();
    h.state_mut().send(json!({"cmd":"undo"})).unwrap();
    ready(&mut h);
    assert_eq!(h.state().session().comp().node(grain).unwrap().params, previous);
    assert!(h.query_by_label("Apply match").is_some());
    h.state_mut().send(json!({"cmd":"redo"})).unwrap();
    ready(&mut h);
    assert_eq!(h.state().session().comp().node(grain).unwrap().params, result);
    save(&mut h, "Grain-Matched");
    let path = slash(&common::temp("grain-fit").join("match.comp"));
    h.state_mut().send(json!({"cmd":"session.save_as","path":path})).unwrap();
    h.state_mut().send(json!({"cmd":"session.open","path":path})).unwrap();
    h.state_mut().selection = vec![grain];
    ready(&mut h);
    assert!((value(&h, grain, "shared_grain").as_f64().unwrap() - shared).abs() < 1e-12);
    assert!(h.query_by_label("Clear sample").is_none());
    press(&mut h, "3  Plate");
    h.state_mut().viewer.proxy = protostar_engine::Proxy::Half;
    ready(&mut h);
    press(&mut h, "Sample Viewer");
    click(&mut h, [264., 270.]);
    wait_for(&mut h, "Proposed");
    assert!(h.query_by_label_contains("Plate  ·  f1001").is_some());
    // Even a partial match must never replace an artist's animation.
    h.state_mut().send(json!({"cmd":"key.set","node":grain,"param":"amount","frame":1001,"value":0.8})).unwrap();
    ready(&mut h);
    assert!(h.query_by_label_contains("A key or expression").is_some());
    assert!(h.query_by_label("Apply match").is_none());
    press(&mut h, "Clear sample");
    assert_eq!(value(&h, grain, "amount"), Plain::Float(0.8));
}
