// SPDX-License-Identifier: MIT OR Apache-2.0
//! Exercise real Viewer pointer events, command history and a generated plate.
mod common;

use common::{app, drag, node_id, settle, shoot, slash, steps, until};
use egui::accesskit::Role;
use egui_kittest::{Harness, kittest::Queryable};
use protostar_app::{App, Options};
use protostar_graph::{Id, tracking::Tracks};
use serde_json::json;

type Win = Harness<'static, App>;

fn press(h: &mut Win, label: &str) {
    h.get_by_role_and_label(Role::Button, label).click();
    steps(h, 3);
}
fn tracks(h: &Win, id: Id) -> Tracks {
    Tracks::from_node(h.state().session().comp().node(id).unwrap()).unwrap()
}

#[test]
fn track_correct_and_stabilize() {
    let Some(mut h) = app(Options::default(), [1800., 1100.]) else { return };
    h.state_mut().open_example("track-a-sign");
    settle(&mut h);
    let id = node_id(&h, "Follow");
    h.state_mut().selection = vec![id];
    steps(&mut h, 4);
    assert_eq!(h.state().frame, 1001.);
    if let Some(dir) = std::env::var_os("PROTOSTAR_APP_SHOTS") {
        let path = std::path::Path::new(&dir).join("Tracker2D-Lab.comp");
        h.state_mut().send(json!({"cmd":"session.save_as","path":slash(&path)})).unwrap();
    }
    press(&mut h, "Add point");
    settle(&mut h);
    assert!(h.state().viewer.error.is_none(), "{:?}", h.state().viewer.error);
    let p = h.state().viewer.view_at.unwrap().to_screen([240., 232.]);
    h.hover_at(p);
    h.step();
    h.drag_at(p);
    h.step();
    h.drop_at(p);
    steps(&mut h, 3);
    settle(&mut h);
    shoot(&mut h, "tracker-seed");
    assert_eq!(tracks(&h, id).count(), 1);
    let n = h.state().session().log().0.len();
    press(&mut h, "Step forward");
    until(&mut h, "one match", |h| h.state().frame == 1002.);
    press(&mut h, "Track forward");
    until(&mut h, "whole range", |h| h.state().frame == 1041.);
    settle(&mut h);
    steps(&mut h, 3);
    let result = tracks(&h, id);
    assert_eq!(result.count(), 41);
    let last = result.points[0].sample(1041).unwrap();
    assert!(last.score.unwrap() > 0.98);
    assert!((last.at[0] - 560.).abs() < 1.);
    assert_eq!(h.state().session().log().0.len(), n + 2);
    shoot(&mut h, "tracker-result");
    press(&mut h, "Stabilize plate");
    let t = node_id(&h, "Transform1");
    let transform = h.state().session().comp().node(t).unwrap();
    let keys = &transform.params["translate"];
    assert_eq!(keys.keys().len(), 41);
    let v = keys.at(1021.).unwrap().numbers().unwrap();
    assert!((v[0] + 160.).abs() < 0.2 && (v[1] - 80.).abs() < 0.2, "{v:?}");
    h.state_mut().send(json!({"cmd":"undo"})).unwrap();
    assert!(h.state().session().comp().node(t).is_none());
    h.state_mut().frame = 1021.;
    settle(&mut h);
    let view = h.state().viewer.view_at.unwrap();
    let at = result.points[0].sample(1021).unwrap().at;
    drag(&mut h, view.to_screen(at), view.to_screen([403., 155.]));
    settle(&mut h);
    let manual = tracks(&h, id).points[0].sample(1021).unwrap();
    assert!(manual.score.is_none());
    assert!((manual.at[0] - 403.).abs() < 1.);
    press(&mut h, "Track back");
    until(&mut h, "back to start", |h| h.state().frame == 1001.);
    assert_eq!(tracks(&h, id).points[0].sample(1021), Some(manual));
    h.state_mut().send(json!({"cmd":"undo"})).unwrap();
    h.state_mut().send(json!({"cmd":"undo"})).unwrap();
    assert_eq!(tracks(&h, id), result);
    let path = common::temp("track-roundtrip").join("Follow.comp");
    h.state_mut().send(json!({"cmd":"session.save_as","path":slash(&path)})).unwrap();
    h.state_mut().send(json!({"cmd":"session.open","path":slash(&path)})).unwrap();
    assert_eq!(tracks(&h, id), result);
}

#[test]
fn four_points_export_a_pin_and_a_copy_of_the_mask() {
    let Some(mut h) = app(Options::default(), [1760., 1100.]) else { return };
    h.state_mut().open_example("track-a-sign");
    settle(&mut h);
    let id = node_id(&h, "Follow");
    let src = node_id(&h, "Mask");
    h.state_mut().selection = vec![id];
    let mut data = tracks(&h, id);
    for at in [[240., 232.], [720., 232.], [720., 488.], [240., 488.]] {
        data.add(1001, at).unwrap();
    }
    h.state_mut().send(json!({"cmd":"param.set","node":id,"param":"tracks","value":{"const":data}})).unwrap();
    settle(&mut h);
    steps(&mut h, 4);
    // A late result cannot overwrite an intervening edit, even on the same node.
    let ctx = h.ctx.clone();
    let run = protostar_app::ask::Ask::Track { node: id, end: 1041 };
    h.state_mut().answer(vec![run.clone()], &ctx);
    h.state_mut().send(json!({"cmd":"param.set","node":id,"param":"search","value":16})).unwrap();
    steps(&mut h, 4);
    assert_eq!(tracks(&h, id), data);
    h.state_mut().answer(vec![run, protostar_app::ask::Ask::CancelTrack], &ctx);
    steps(&mut h, 3);
    assert_eq!(tracks(&h, id), data);
    press(&mut h, "Track forward");
    until(&mut h, "four corners", |h| h.state().frame == 1041.);
    settle(&mut h);
    assert_eq!(tracks(&h, id).count(), 164);
    shoot(&mut h, "tracker-four");
    press(&mut h, "CornerPin");
    let pin = node_id(&h, "CornerPin1");
    let out = h.state().session().comp().node(pin).unwrap();
    let xy = out.params["bottom_right"].at(1021.).unwrap().numbers().unwrap();
    assert!((xy[0] - 880.).abs() < 0.2 && (xy[1] - 408.).abs() < 0.2);
    h.get_by_role_and_label(Role::ComboBox, "Roto source").click();
    steps(&mut h, 3);
    h.get_all_by_label("Mask").last().unwrap().click();
    steps(&mut h, 3);
    press(&mut h, "Track Roto copy");
    let copy = node_id(&h, "Roto1");
    let comp = h.state().session().comp();
    assert_eq!(comp.node(copy).unwrap().params["shapes"].keys().len(), 41);
    assert!(comp.node(src).unwrap().params["shapes"].keys().is_empty());
    h.get_by_role_and_label(Role::ComboBox, "Insert source").click();
    steps(&mut h, 3);
    // Nodes have random IDs. Title can be below the fold in the Insert
    // popup even though it is already in the accessibility tree.
    h.get_all_by_label("Title").last().unwrap().scroll_to_me();
    steps(&mut h, 8);
    h.get_all_by_label("Title").last().unwrap().click();
    steps(&mut h, 3);
    press(&mut h, "Match move");
    let transform = node_id(&h, "Transform1");
    let title = node_id(&h, "Title");
    let t = h.state().session().comp().node(transform).unwrap();
    assert_eq!(t.inputs["in"].as_ref().unwrap().node, title);
    assert_eq!(t.params["scale"].keys().len(), 41);
}

#[test]
fn lost_track_stops_without_a_key_and_can_be_reseeded() {
    let Some(mut h) = app(Options::default(), [1690., 980.]) else { return };
    h.state_mut().open_example("track-a-sign");
    settle(&mut h);
    let id = node_id(&h, "Follow");
    h.state_mut().selection = vec![id];
    let mut data = tracks(&h, id);
    data.add(1001, [240., 232.]).unwrap();
    for (param, value) in [("tracks", json!({"const":data})), ("search", json!(1)), ("threshold", json!(0.99))] {
        h.state_mut().send(json!({"cmd":"param.set","node":id,"param":param,"value":value})).unwrap();
    }
    settle(&mut h);
    steps(&mut h, 3);
    press(&mut h, "Track forward");
    until(&mut h, "first weak match", |h| !h.state().tracking());
    assert_eq!(tracks(&h, id), data);
    assert_eq!(h.state().frame, 1001.);
    shoot(&mut h, "tracker-recovery");
    press(&mut h, "Fix frame 1002");
    settle(&mut h);
    let view = h.state().viewer.view_at.unwrap();
    drag(&mut h, view.to_screen([240., 232.]), view.to_screen([248., 228.]));
    settle(&mut h);
    let anchor = tracks(&h, id).points[0].sample(1002).unwrap();
    assert!(anchor.score.is_none());
    h.state_mut().send(json!({"cmd":"param.set","node":id,"param":"search","value":24})).unwrap();
    steps(&mut h, 4);
    press(&mut h, "Step forward");
    until(&mut h, "resume", |h| !h.state().tracking());
    assert_eq!(h.state().frame, 1003.);
    assert_eq!(tracks(&h, id).count(), 3);
    press(&mut h, "Trim before");
    assert_eq!(tracks(&h, id).count(), 1);
    h.state_mut().send(json!({"cmd":"undo"})).unwrap();
    assert_eq!(tracks(&h, id).count(), 3);
}

/// Local, read-only plate trial. Each test run is independent of user comps.
/// PROTOSTAR_TRACK_PLATE points at a #### image sequence. The seed is
/// start, end, X, Y, pattern radius, search radius in full-size pixels.
#[test]
#[ignore = "requires PROTOSTAR_TRACK_PLATE and PROTOSTAR_TRACK_SEED"]
fn local_plate_trial() {
    let path = std::env::var("PROTOSTAR_TRACK_PLATE").unwrap();
    let spec = std::env::var("PROTOSTAR_TRACK_SEED").unwrap();
    let [first, end, x, y, pattern, search]: [i64; 6] =
        spec.split(',').map(|s| s.trim().parse().unwrap()).collect::<Vec<_>>().try_into().unwrap();
    let mut h = app(Options::default(), [1760., 1100.]).expect("GPU for local plate trial");
    let send = |h: &mut Win, req: serde_json::Value| h.state_mut().send(req).expect("trial command");
    send(&mut h, json!({"cmd":"comp.set_settings","frames":{"first":first.min(end),"last":first.max(end)}}));
    let reader = send(
        &mut h,
        json!({"cmd":"node.add","name":"Plate","type":"protostar.read@1","params":{"path":path},"pos":[0,0]}),
    );
    let mut data = Tracks { version: 1, reference: first, points: vec![] };
    data.add(first, [x as f64, y as f64]).unwrap();
    send(
        &mut h,
        json!({"cmd":"node.add","type":"protostar.tracker-2d@1","name":"Follow","pos":[0,180],
        "params":{"tracks":{"const":data},"pattern":pattern,"search":search},"inputs":{"in":{"node":reader["id"]}}}),
    );
    let id = node_id(&h, "Follow");
    h.state_mut().frame = first as f64;
    let ctx = h.ctx.clone();
    h.state_mut().answer(vec![protostar_app::ask::Ask::ShowTracker(id)], &ctx);
    settle(&mut h);
    assert!(h.state().viewer.error.is_none(), "{:?}", h.state().viewer.error);
    let now = std::time::Instant::now();
    press(&mut h, if first < end { "Track forward" } else { "Track back" });
    until(&mut h, "plate analysis", |h| !h.state().tracking());
    if h.state().frame == first as f64 {
        shoot(&mut h, "first-frame-stop");
        let fix = format!("Fix frame {}", first + (end - first).signum());
        assert!(h.query_by_role_and_label(Role::Button, &fix).is_some(), "expected a lost-match warning");
    }
    let elapsed = now.elapsed();
    settle(&mut h);
    let out = tracks(&h, id);
    let keys = &out.points[0].keys;
    let last = h.state().frame as i64;
    let worst = keys.iter().filter_map(|s| s.score).fold(1., f64::min);
    eprintln!(
        "Plate {first} toward {end}: {} samples through {last}, min {worst:.3}, final position {:?} ({elapsed:?})",
        keys.len(),
        out.points[0].sample(last).unwrap().at
    );
    assert_eq!(keys.len(), 1 + first.abs_diff(last) as usize);
    assert!(keys.iter().filter_map(|s| s.score).all(|v| v >= 0.75));
    let label = format!("Tracker2D-Plate-{first}-{end}");
    shoot(&mut h, &label);
    if let Some(dir) = std::env::var_os("PROTOSTAR_APP_SHOTS") {
        let path = std::path::Path::new(&dir).join(format!("{label}.comp"));
        send(&mut h, json!({"cmd":"session.save_as","path":slash(&path)}));
    }
}
