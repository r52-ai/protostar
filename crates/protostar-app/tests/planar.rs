// SPDX-License-Identifier: MIT OR Apache-2.0
//! Native controls, measured image motion, both exports, recovery and persistence.
mod common;

use common::{app, drag, node_id, settle, shoot, slash, steps, until};
use egui::accesskit::Role;
use egui_kittest::{Harness, kittest::Queryable};
use protostar_app::{App, Options, ask::Ask};
use protostar_graph::{Id, tracking::Tracks};
use protostar_nodes::planar::{self, Projection, Quad};
use serde_json::{Value as Json, json};

type Win = Harness<'static, App>;

fn press(h: &mut Win, name: &str) {
    h.get_by_role_and_label(Role::Button, name).click();
    steps(h, 3);
}
fn send(h: &mut Win, req: Json) {
    h.state_mut().send(req.clone()).unwrap_or_else(|| panic!("Rejected {req}"));
}
fn snapshot(h: &mut Win, label: &str) {
    if let Some(dir) = std::env::var_os("PROTOSTAR_APP_SHOTS") {
        let file = std::path::Path::new(&dir).join(format!("{label}.comp"));
        send(h, json!({"cmd":"session.save_as","path":slash(&file)}));
    }
}
fn data(h: &Win, id: Id) -> Tracks {
    Tracks::from_node(h.state().session().comp().node(id).unwrap()).unwrap()
}
fn expected(h: &Win, node: Id, frame: i64) -> Quad {
    let params = &h.state().session().comp().node(node).unwrap().params;
    ["top_left", "top_right", "bottom_right", "bottom_left"].map(|p| {
        let v = params[p].at(frame as f64).unwrap().numbers().unwrap();
        [v[0], v[1]]
    })
}
fn seed(h: &mut Win) -> Id {
    h.state_mut().open_example("track-a-screen");
    let id = node_id(h, "Surface");
    h.state_mut().selection = vec![id];
    settle(h);
    steps(h, 4);
    assert_eq!(h.state().frame, 1001.);
    assert!(h.state().viewer.error.is_none(), "{:?}", h.state().viewer.error);
    press(h, "Draw surface");
    settle(h);
    let before = h.state().session().log().0.len();
    for at in [[168., 124.], [704., 124.], [704., 424.], [168., 424.]] {
        let p = h.state().viewer.view_at.unwrap().to_screen(at);
        h.hover_at(p);
        h.step();
        h.drag_at(p);
        h.step();
        h.drop_at(p);
        steps(h, 3);
    }
    settle(h);
    assert_eq!(data(h, id).count(), 4);
    assert_eq!(h.state().session().log().0.len(), before + 1);
    id
}

#[test]
fn screen_replacement_through_occlusion() {
    let Some(mut h) = app(Options::default(), [1760., 1060.]) else { return };
    let id = seed(&mut h);
    shoot(&mut h, "surface-setup");
    snapshot(&mut h, "Planar-Screen");
    press(&mut h, "Step forward");
    until(&mut h, "step", |h| !h.state().tracking());
    assert_eq!(h.state().frame, 1002.);
    press(&mut h, "Track forward");
    until(&mut h, "surface run", |h| !h.state().tracking());
    settle(&mut h);
    steps(&mut h, 3);
    let result = data(&h, id);
    assert_eq!(h.state().frame, 1041., "Last pose {:?}", result.points[0].keys.last());
    assert_eq!(result.count(), 164);
    let truth = node_id(&h, "DisplayMotion");
    let mut errors = vec![];
    for frame in 1001..=1041 {
        let current = planar::pose(&result, frame).unwrap();
        for (p, q) in current.into_iter().zip(expected(&h, truth, frame)) {
            errors.push((p[0] - q[0]).hypot(p[1] - q[1]));
        }
    }
    errors.sort_by(f64::total_cmp);
    eprintln!(
        "Corner px error median {:.4}, peak {:.4}, middle support {:?}",
        errors[82],
        errors[163],
        result.points[0].sample(1021).unwrap().score
    );
    assert!(errors[82] < 1. && errors[163] < 2.);
    h.state_mut().frame = 1021.;
    settle(&mut h);
    steps(&mut h, 4);
    shoot(&mut h, "surface-crossing");
    h.get_by_role_and_label(Role::ComboBox, "Insert source").click();
    steps(&mut h, 3);
    h.get_all_by_label("Artwork").last().unwrap().scroll_to_me();
    steps(&mut h, 8);
    h.get_all_by_label("Artwork").last().unwrap().click();
    steps(&mut h, 4);
    press(&mut h, "CornerPin");
    let pin = node_id(&h, "CornerPin1");
    let graphic = node_id(&h, "Artwork");
    assert_eq!(h.state().session().comp().node(pin).unwrap().inputs["in"].as_ref().unwrap().node, graphic);
    assert_eq!(expected(&h, pin, 1021), planar::pose(&result, 1021).unwrap());
    press(&mut h, "Stabilize plate");
    let steady = node_id(&h, "CornerPin2");
    let format = [[0., 0.], [960., 0.], [960., 540.], [0., 540.]];
    for f in 1001..=1041 {
        let warp = Projection::between(format, expected(&h, steady, f)).unwrap();
        for (a, b) in
            warp.quad(planar::pose(&result, f).unwrap()).unwrap().into_iter().zip(planar::pose(&result, 1001).unwrap())
        {
            assert!((a[0] - b[0]).hypot(a[1] - b[1]) < 1e-4);
        }
    }
    let background = node_id(&h, "Background");
    let column = node_id(&h, "Foreground");
    let plate = node_id(&h, "Plate");
    for (name, a, b, y) in [("Replace", pin, background, 1190), ("Finished", column, background, 1350)] {
        let base = if name == "Finished" { node_id(&h, "Replace") } else { b };
        send(
            &mut h,
            json!({"cmd":"node.add","name":name,"type":"protostar.merge@1","pos":[-260,y],
            "inputs":{"a":{"node":a},"b":{"node":base}}}),
        );
    }
    let finished = node_id(&h, "Finished");
    for (slot, node) in [("1", finished), ("2", plate), ("3", steady)] {
        send(&mut h, json!({"cmd":"viewer.set_slot","slot":slot,"node":node}));
    }
    h.state_mut().selection = vec![finished];
    settle(&mut h);
    assert!(h.state().viewer.error.is_none(), "{:?}", h.state().viewer.error);
    shoot(&mut h, "surface-replacement");
    h.state_mut().frame = 1041.;
    settle(&mut h);
    shoot(&mut h, "surface-finished");
    snapshot(&mut h, "Planar-Result");
    let path = slash(&common::temp("planar-saved").join("check.comp"));
    send(&mut h, json!({"cmd":"session.save_as","path":path}));
    send(&mut h, json!({"cmd":"session.open","path":path}));
    assert_eq!(data(&h, id), result);
    assert_eq!(expected(&h, pin, 1021), planar::pose(&result, 1021).unwrap());
}

#[test]
fn edits_cancel_undo_and_reject_stale_results() {
    let Some(mut h) = app(Options::default(), [1550., 980.]) else { return };
    let id = seed(&mut h);
    let first = data(&h, id);
    let ctx = h.ctx.clone();
    let run = Ask::Track { node: id, end: 1041 };
    h.state_mut().answer(vec![run.clone(), Ask::CancelTrack], &ctx);
    steps(&mut h, 3);
    assert_eq!(data(&h, id), first);
    h.state_mut().answer(vec![run], &ctx);
    send(&mut h, json!({"cmd":"param.set","node":id,"param":"search","value":15}));
    steps(&mut h, 4);
    assert!(!h.state().tracking());
    assert_eq!(data(&h, id), first);
    settle(&mut h);
    let view = h.state().viewer.view_at.unwrap();
    drag(&mut h, view.to_screen([168., 124.]), view.to_screen([180., 133.]));
    settle(&mut h);
    let now = data(&h, id);
    let xy = planar::pose(&now, 1001).unwrap()[0];
    assert!((xy[0] - 180.).abs() < 1. && (xy[1] - 133.).abs() < 1.);
    send(&mut h, json!({"cmd":"undo"}));
    assert_eq!(data(&h, id), first);
    settle(&mut h);
    press(&mut h, "Redraw here");
    h.key_press(egui::Key::Escape);
    steps(&mut h, 4);
    assert_eq!(data(&h, id), first);
}
