// SPDX-License-Identifier: MIT OR Apache-2.0
//! Drive the real Viewer tool, including the transfer from a measured track.
mod common;

use common::{app, drag, node_id, settle, shoot, slash, steps, until};
use egui::accesskit::Role;
use egui_kittest::{Harness, kittest::Queryable};
use protostar_app::{App, Options};
use protostar_graph::{Id, paint::Paint};
use serde_json::json;

type Win = Harness<'static, App>;

fn press(h: &mut Win, name: &str) {
    h.get_by_role_and_label(Role::Button, name).click();
    steps(h, 3);
}

fn value(h: &Win, id: Id) -> Paint {
    Paint::from_node(h.state().session().comp().node(id).unwrap()).unwrap()
}

fn snap(h: &mut Win, label: &str) {
    if let Some(dir) = std::env::var_os("PROTOSTAR_APP_SHOTS") {
        let file = std::path::Path::new(&dir).join(format!("{label}.comp"));
        h.state_mut().send(json!({"cmd":"session.save_as","path":slash(&file)})).unwrap();
    }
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

fn ready(h: &mut Win) {
    settle(h);
    steps(h, 4);
    assert!(h.state().viewer.error.is_none(), "{:?}", h.state().viewer.error);
}

#[test]
fn tracked_stamp_and_path_are_undoable_and_persistent() {
    let Some(mut h) = app(Options::default(), [1740., 1080.]) else { return };
    h.state_mut().open_example("clean-a-panel");
    let track = node_id(&h, "Follow");
    h.state_mut().selection = vec![track];
    ready(&mut h);
    snap(&mut h, "Paint-Track");
    press(&mut h, "Track forward");
    until(&mut h, "track", |h| !h.state().tracking());
    ready(&mut h);
    assert_eq!(h.state().frame, 1041.);
    press(&mut h, "Ref  1001");
    ready(&mut h);
    press(&mut h, "Clone Paint");
    ready(&mut h);
    let id = node_id(&h, "ClonePaint1");
    assert_eq!(h.state().selection, vec![id]);
    let empty = value(&h, id);
    assert_eq!(empty.span(), Some([1001, 1041]));
    snap(&mut h, "Paint-Start");
    let history = h.state().session().log().0.len();
    press(&mut h, "Pick source");
    ready(&mut h);
    click(&mut h, [496., 292.]);
    assert!(value(&h, id).strokes.is_empty());
    let view = h.state().viewer.view_at.unwrap();
    h.hover_at(view.to_screen([592., 292.]));
    steps(&mut h, 3);
    shoot(&mut h, "paint-source");
    click(&mut h, [592., 292.]);
    ready(&mut h);
    let painted = value(&h, id);
    assert_eq!(painted.strokes.len(), 1);
    let first = &painted.strokes[0];
    assert!((first.source[0] - 496.).abs() < 1. && (first.points[0][0] - 592.).abs() < 1.);
    assert_eq!(first.range, None);
    assert_eq!(h.state().session().log().0.len(), history + 1);
    snap(&mut h, "Paint-Result");
    h.state_mut().frame = 1021.;
    ready(&mut h);
    shoot(&mut h, "paint-result");
    let view = h.state().viewer.view_at.unwrap();
    let pos = |x| view.to_screen([x, 300.]);
    h.get_by_label("Hold").click();
    steps(&mut h, 3);
    drag(&mut h, pos(558.), pos(602.));
    ready(&mut h);
    let two = value(&h, id);
    assert_eq!(two.strokes.len(), 2);
    assert_eq!(two.strokes[1].hold, Some(1021));
    assert!(two.strokes[1].points.len() >= 3);
    assert_eq!(two.strokes[0], painted.strokes[0]);
    press(&mut h, "Remove stroke");
    ready(&mut h);
    assert_eq!(value(&h, id), painted);
    h.state_mut().send(json!({"cmd":"undo"})).unwrap();
    assert_eq!(value(&h, id), two);
    h.state_mut().send(json!({"cmd":"undo"})).unwrap();
    assert_eq!(value(&h, id), painted);
    ready(&mut h);
    h.hover_at(pos(540.));
    h.step();
    h.drag_at(pos(540.));
    h.step();
    h.hover_at(pos(612.));
    h.step();
    h.key_press(egui::Key::Escape);
    h.step();
    h.drop_at(pos(612.));
    ready(&mut h);
    assert_eq!(value(&h, id), painted);
    let path = slash(&common::temp("clone-paint-save").join("reopen.comp"));
    h.state_mut().send(json!({"cmd":"session.save_as","path":path})).unwrap();
    h.state_mut().send(json!({"cmd":"session.open","path":path})).unwrap();
    assert_eq!(value(&h, id), painted);
    // Hold the clean frame and use the same source/destination coordinate.
    h.state_mut().selection = vec![id];
    h.state_mut().frame = 1041.;
    ready(&mut h);
    h.get_by_label("Hold").click();
    steps(&mut h, 4);
    press(&mut h, "Pick source");
    ready(&mut h);
    click(&mut h, [752., 252.]);
    h.state_mut().frame = 1001.;
    ready(&mut h);
    click(&mut h, [592., 292.]);
    ready(&mut h);
    let held = value(&h, id);
    assert_eq!(held.strokes.len(), 2);
    assert_eq!(held.strokes[1].hold, Some(1041));
    let [x, y] = held.strokes[1].source;
    assert!((x - 592.).hypot(y - 292.) < 0.1, "Tracked source landed at {x}, {y}");
    assert_eq!(held.strokes[0], painted.strokes[0]);
    h.get_by_label("Enable Stroke 1").click();
    ready(&mut h);
    assert!(!value(&h, id).strokes[0].enabled);
    snap(&mut h, "Paint-Held");
}

#[test]
fn planar_export_carries_perspective_into_paint() {
    let Some(mut h) = app(Options::default(), [1740., 1080.]) else { return };
    h.state_mut().open_example("track-a-screen");
    let track = node_id(&h, "Surface");
    h.state_mut().selection = vec![track];
    ready(&mut h);
    press(&mut h, "Draw surface");
    ready(&mut h);
    for point in [[168., 124.], [704., 124.], [704., 424.], [168., 424.]] {
        click(&mut h, point);
    }
    ready(&mut h);
    press(&mut h, "Step forward");
    until(&mut h, "measure", |h| !h.state().tracking());
    ready(&mut h);
    press(&mut h, "Clone Paint");
    ready(&mut h);
    let id = node_id(&h, "ClonePaint1");
    let data = value(&h, id);
    let tracks = protostar_graph::tracking::Tracks::from_node(h.state().session().comp().node(track).unwrap()).unwrap();
    assert_eq!(data.motion.len(), 2);
    for p in &data.motion {
        assert_eq!(Some(p.corners), protostar_nodes::planar::pose(&tracks, p.frame));
    }
    press(&mut h, "Pick source");
    ready(&mut h);
    click(&mut h, [260., 210.]);
    click(&mut h, [300., 210.]);
    ready(&mut h);
    assert_eq!(value(&h, id).strokes.len(), 1);
}
