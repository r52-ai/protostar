// SPDX-License-Identifier: MIT OR Apache-2.0
//! Every screen at every size it has to hold up at (ui-design.md, Tests):
//! from a small laptop's window to a 4K screen at 200 %. Nothing in the bar
//! at the top leaves the window or lies over anything else in it, and what
//! a screen is for can be reached. With `PROTOSTAR_APP_SHOTS` set it takes
//! their pictures, to be looked at.

mod common;

use common::{LAYERED, multilayer, node_id, settle, shoot, slash, started, steps, temp, until};
use egui::accesskit::Role;
use egui::{Rect, pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use protostar_app::{App, Options};
use serde_json::{Value as Json, json};

type Win = Harness<'static, App>;

/// The bar at the top.
const BAR: f32 = 40.0;

fn ok(h: &mut Win, r: Json) -> Json {
    let v = h.state_mut().send(r.clone());
    v.unwrap_or_else(|| panic!("{r}: {:?}", h.state().toasts))
}

fn press(h: &mut Win, label: &str) {
    h.get_by_role_and_label(Role::Button, label).click();
    steps(h, 3);
    settle(h);
}

/// Waits for the nodes' pictures, which come while the viewer is idle.
fn pictures(h: &mut Win) {
    for _ in 0..40 {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(8));
    }
}

/// A glow over a plate with a Grade on it all, keyed.
fn comp(h: &mut Win) {
    ok(
        h,
        json!({"cmd": "comp.set_settings", "frames": {"first": 1, "last": 120},
        "format": {"width": 960, "height": 540, "aspect": 1.0}}),
    );
    let nodes = json!([
        {"name": "Aura", "type": "shape", "pos": [0, 0], "params": {"shape": "ellipse", "position": [160, -40],
            "size": [150, 260], "softness": 20, "colour": [0.55, 0.2, 0.9, 0.8]}},
        {"name": "BasePlate", "type": "ramp", "pos": [270, 0], "params": {"start": [0, 0], "end": [0, 540],
            "start_colour": [0.01, 0.02, 0.06, 1], "end_colour": [0.25, 0.45, 0.6, 1]}},
        {"name": "AuraGlow", "type": "glow", "pos": [0, 190], "inputs": {"in": "Aura"}},
        {"name": "AddAura", "type": "merge", "pos": [290, 232], "inputs": {"b": "BasePlate", "a": "AuraGlow"},
            "params": {"operation": "plus"}},
        {"name": "FinalLook", "type": "grade", "pos": [270, 420], "inputs": {"in": "AddAura"}}
    ]);
    ok(h, json!({"cmd": "graph.build", "nodes": nodes}));
    ok(h, json!({"cmd": "param.animate", "node": "FinalLook", "param": "gain", "frame": 1}));
    for (f, v) in [(1, 0.8), (60, 1.28), (120, 1.0)] {
        ok(h, json!({"cmd": "param.set", "node": "FinalLook", "param": "gain", "value": [v, v, v, 1.0], "frame": f}));
    }
    let look = node_id(h, "FinalLook");
    ok(h, json!({"cmd": "viewer.set_slot", "slot": "1", "node": look}));
    h.state_mut().selection = vec![look];
    h.state_mut().frame = 60.0;
    h.state_mut().graph.frame(Vec::new());
    settle(h);
    pictures(h);
}

/// What is in the top bar is inside the window, and nothing lies over
/// another; then the screen's picture.
fn look(h: &mut Win, case: &str, screen: &str, size: [f32; 2]) {
    let window = Rect::from_min_max(pos2(0.0, 0.0), pos2(size[0], size[1]));
    let bar: Vec<(String, Rect)> = h
        .root()
        .children_recursive()
        .filter(|n| matches!(n.accesskit_node().role(), Role::Button | Role::ComboBox))
        .map(|n| (n.accesskit_node().label().unwrap_or_default(), n.rect()))
        .filter(|(_, r)| r.max.y < BAR && r.is_positive())
        .collect();
    assert!(!bar.is_empty(), "{case} {screen}");
    for (i, (a, r)) in bar.iter().enumerate() {
        assert!(window.contains_rect(*r), "{case} {screen}: {a} leaves the window: {r:?}");
        for (b, q) in &bar[i + 1..] {
            let over = r.intersect(*q);
            let apart = over.width() <= 1.0 || over.height() <= 1.0;
            assert!(apart, "{case} {screen}: {a} {r:?} and {b} {q:?} overlap");
        }
    }
    shoot(h, &format!("at-{case}-{screen}"));
}

/// `label`'s button is all in the window, to be pressed.
fn reached(h: &Win, case: &str, label: &str, size: [f32; 2]) {
    let window = Rect::from_min_max(pos2(0.0, 0.0), pos2(size[0], size[1]));
    let all: Vec<Rect> = h.query_all_by_role_and_label(Role::Button, label).map(|n| n.rect()).collect();
    assert!(all.iter().any(|r| window.contains_rect(*r)), "{case}: {label} is at {all:?}");
}

fn every_screen(case: &str, size: [f32; 2], scale: f32) {
    let dir = temp(&format!("screens-{case}"));
    let pixels = size.map(|s| s * scale);
    let options = Options { lessons: Some(dir.join("lessons")), ..Options::default() };
    let Some(mut h) = started(options, pixels) else { return };
    h.set_pixels_per_point(scale);
    comp(&mut h);
    for name in ["Flow", "Focus", "Motion"] {
        press(&mut h, &format!("{name} workspace"));
        pictures(&mut h);
        look(&mut h, case, &name.to_lowercase(), size);
        reached(&h, case, "Playback cache", size);
    }
    press(&mut h, "Focus workspace");
    for (node, screen) in [("AuraGlow", "glow"), ("FinalLook", "grade")] {
        h.state_mut().selection = vec![node_id(&h, node)];
        steps(&mut h, 3);
        look(&mut h, case, screen, size);
    }

    // A proposal, compared, and then in the Assistant.
    let set = h.state_mut().receive(json!({"cmd": "changeset.begin", "label": "Softer highlights"}), "mcp:test");
    let id = set["result"]["changeset"].clone();
    let change = json!({"cmd": "param.set", "node": "FinalLook", "param": "mix", "value": 0.4, "changeset": id});
    assert_eq!(h.state_mut().receive(change, "mcp:test")["ok"], json!(true));
    steps(&mut h, 3);
    press(&mut h, "Compare");
    look(&mut h, case, "compare", size);
    for b in ["Compare", "Apply", "Discard"] {
        reached(&h, case, b, size);
    }
    let y = |b: &str| h.get_by_role_and_label(Role::Button, b).rect().center().y;
    assert!((y("Compare") - y("Discard")).abs() < 1.0, "{case}: the three are on a line");
    h.get_by_label("1 to review").click();
    steps(&mut h, 3);
    settle(&mut h);
    look(&mut h, case, "assistant", size);
    reached(&h, case, "Apply", size);
    press(&mut h, "Discard");

    // A graph with a good deal in it.
    h.state_mut().open_example("sitting-in-the-light");
    press(&mut h, "Flow workspace");
    h.state_mut().graph.frame(Vec::new());
    settle(&mut h);
    pictures(&mut h);
    // Its welcome is read; it isn't what is looked at here.
    assert_eq!(h.state().toasts[0].text, "Sitting in the light");
    h.state_mut().toasts.clear();
    steps(&mut h, 3);
    look(&mut h, case, "graph", size);

    h.state_mut().open_lesson("what-compositing-is");
    settle(&mut h);
    let l = h.state_mut().lesson.as_mut().unwrap();
    l.page = l.pages.iter().position(|p| p.task).unwrap();
    steps(&mut h, 2);
    pictures(&mut h);
    look(&mut h, case, "learn", size);
    for b in ["Check result", "Show both nodes", "Next"] {
        reached(&h, case, b, size);
    }

    h.state_mut().open_library(None);
    steps(&mut h, 3);
    until(&mut h, "the pictures", |h| !h.state().learn.pictures.busy());
    look(&mut h, case, "library", size);
    for b in ["Resume", "Create lesson", "Import lesson"] {
        reached(&h, case, b, size);
    }
    press(&mut h, "Create lesson");
    until(&mut h, "the pictures", |h| !h.state().learn.pictures.busy());
    press(&mut h, "Light spilling from a sign");
    settle(&mut h);
    until(&mut h, "the measures", |h| !h.state().studio.as_ref().unwrap().measures.busy());
    look(&mut h, case, "creator", size);
    for b in ["1 issue", "Test lesson"] {
        reached(&h, case, b, size);
    }
    press(&mut h, "1 issue");
    look(&mut h, case, "creator-issue", size);
    press(&mut h, "Go to Author");
    reached(&h, case, "1 issue", size);
}

/// Two Reads, one with layers of its own, through two Merges that share a
/// matte, with keys on the last.
fn layered(h: &mut Win, dir: &std::path::Path) {
    let [w, high] = LAYERED;
    ok(
        h,
        json!({"cmd": "comp.set_settings", "frames": {"first": 1, "last": 96},
        "format": {"width": w, "height": high, "aspect": 1.0}}),
    );
    let path = slash(&multilayer(dir));
    let nodes = json!([
        {"name": "Hero", "type": "read", "pos": [0, 0], "params": {"path": path}},
        {"name": "Background", "type": "read", "pos": [560, 0], "params": {"path": path}},
        {"name": "Haze", "type": "ramp", "pos": [280, 0], "params": {"start": [0, 0], "end": [0, high],
            "start_colour": [0.02, 0.03, 0.09, 1], "end_colour": [0.2, 0.3, 0.4, 1]}},
        {"name": "HeroGrade", "type": "grade", "pos": [0, 120], "inputs": {"in": "Hero"}},
        {"name": "HazeOver", "type": "merge", "pos": [280, 160], "inputs": {"a": "Haze", "b": "Background"}},
        {"name": "HeroOver", "type": "merge", "pos": [280, 300], "inputs": {"a": "HeroGrade", "b": "HazeOver"}},
        {"name": "FinalGrade", "type": "grade", "pos": [280, 420], "inputs": {"in": "HeroOver"}}
    ]);
    ok(h, json!({"cmd": "graph.build", "nodes": nodes}));
    ok(h, json!({"cmd": "param.set", "node": "HazeOver", "param": "mix", "value": 0.6}));
    for (f, v) in [(12, 0.0), (36, 1.0), (72, 1.0), (90, 0.2)] {
        ok(h, json!({"cmd": "key.set", "node": "HeroOver", "param": "mix", "frame": f, "value": v}));
    }
    for (f, v) in [(24, 0.9), (60, 1.4)] {
        ok(h, json!({"cmd": "key.set", "node": "HeroGrade", "param": "gain", "frame": f, "value": [v, v, v, 1.0]}));
    }
    let over = node_id(h, "HeroOver");
    ok(h, json!({"cmd": "viewer.set_slot", "slot": "1", "node": over}));
    h.state_mut().selection = vec![over];
    h.state_mut().frame = 36.0;
    h.state_mut().graph.frame(Vec::new());
    settle(h);
}

/// The timeline's tools, and what tells its rows apart, are in the window
/// and clear of each other; then its picture.
fn timeline(h: &mut Win, case: &str, screen: &str, size: [f32; 2]) {
    steps(h, 2);
    settle(h);
    let window = Rect::from_min_max(pos2(0.0, 0.0), pos2(size[0], size[1]));
    let mut all = Vec::new();
    for name in [
        "Parameter to animate",
        "Keys",
        "Curves",
        "Linear",
        "Ease",
        "Smooth",
        "Hold",
        "Retime",
        "Fit view",
        "Timeline view",
        "Sources first",
        "Connections",
        "Animated only",
        "Inputs to HeroOver",
    ] {
        all.extend(h.query_all_by_label(name).map(|n| (name, n.rect())));
    }
    assert!(all.len() >= 9, "{case} {screen}: {all:?}");
    for (i, (a, r)) in all.iter().enumerate() {
        assert!(window.contains_rect(*r), "{case} {screen}: {a} leaves the window: {r:?}");
        for (b, q) in &all[i + 1..] {
            let over = r.intersect(*q);
            assert!(over.width() <= 1.0 || over.height() <= 1.0, "{case} {screen}: {a} {r:?} and {b} {q:?} overlap");
        }
    }
    look(h, case, screen, size);
}

/// Merge's settings and the timeline, in each way they can be.
fn merge_and_timeline(case: &str, size: [f32; 2], scale: f32) {
    let dir = temp(&format!("timeline-{case}"));
    let options = Options { lessons: Some(dir.join("lessons")), ..Options::default() };
    let Some(mut h) = started(options, size.map(|s| s * scale)) else { return };
    h.set_pixels_per_point(scale);
    layered(&mut h, &dir);
    press(&mut h, "Focus workspace");
    pictures(&mut h);
    look(&mut h, case, "merge", size);
    ok(&mut h, json!({"cmd": "param.set", "node": "HeroOver", "param": "a_layer", "value": "rim"}));
    until(&mut h, "the layers", |h| h.state().images.settled());
    settle(&mut h);
    look(&mut h, case, "merge-layers", size);
    h.get_by_role_and_label(Role::ComboBox, "A layer").click();
    steps(&mut h, 3);
    look(&mut h, case, "merge-list", size);
    h.key_press(egui::Key::Escape);
    ok(&mut h, json!({"cmd": "undo"}));

    press(&mut h, "Motion workspace");
    timeline(&mut h, case, "sources", size);
    let arrange = |h: &mut Win, way: &str| {
        let menu = h.query_by_label("Timeline view").is_some();
        if menu {
            press(h, "Timeline view");
        }
        h.get_by_label(way).click();
        steps(h, 2);
        if menu {
            h.key_press(egui::Key::Escape);
            steps(h, 2);
        }
    };
    arrange(&mut h, "Connections");
    timeline(&mut h, case, "connections", size);
    arrange(&mut h, "Sources first");
    arrange(&mut h, "Animated only");
    timeline(&mut h, case, "animated", size);
    arrange(&mut h, "Animated only");
    // Two keys picked, to see the tools they light. Selecting the node
    // brings its keys into view.
    let over = node_id(&h, "HeroOver");
    for id in [node_id(&h, "Hero"), over] {
        h.state_mut().selection = vec![id];
        steps(&mut h, 3);
    }
    let keys: Vec<_> =
        h.state().session().comp().node(over).unwrap().params["mix"].keys().iter().map(|k| k.id).collect();
    for k in &keys[..2] {
        let at = h.state().layers.spots.iter().find(|(id, _)| id == k).unwrap().1;
        let shift = egui::Modifiers::SHIFT;
        h.event(egui::Event::PointerMoved(at));
        h.step();
        for pressed in [true, false] {
            let button = egui::PointerButton::Primary;
            h.event_modifiers(egui::Event::PointerButton { pos: at, button, pressed, modifiers: shift }, shift);
            h.step();
        }
    }
    assert_eq!(h.state().layers.keys.len(), 2, "{case}");
    timeline(&mut h, case, "keys", size);
    h.get_by_label("Curves").click();
    timeline(&mut h, case, "curves", size);
    assert_eq!(h.state().layers.keys.len(), 2, "{case}: the keys stay picked");

    h.state_mut().open_lesson("time-and-keyframes");
    settle(&mut h);
    let l = h.state_mut().lesson.as_mut().unwrap();
    l.page = l.pages.iter().position(|p| p.task).unwrap();
    press(&mut h, "Motion workspace");
    pictures(&mut h);
    look(&mut h, case, "learn-keys", size);
}

#[test]
fn at_1024_by_720() {
    every_screen("1024", [1024.0, 720.0], 1.0);
}

#[test]
fn at_1366_by_768() {
    every_screen("1366", [1366.0, 768.0], 1.0);
}

#[test]
fn at_1600_by_960() {
    every_screen("1600", [1600.0, 960.0], 1.0);
}

#[test]
fn at_1920_by_1080() {
    every_screen("1920", [1920.0, 1080.0], 1.0);
}

#[test]
fn at_4k_and_200_per_cent() {
    every_screen("4k", [1920.0, 1080.0], 2.0);
}

#[test]
fn merge_and_timeline_at_1024() {
    merge_and_timeline("1024", [1024.0, 720.0], 1.0);
}

#[test]
fn merge_and_timeline_at_1366() {
    merge_and_timeline("1366", [1366.0, 768.0], 1.0);
}

#[test]
fn merge_and_timeline_at_1600() {
    merge_and_timeline("1600", [1600.0, 960.0], 1.0);
}

#[test]
fn merge_and_timeline_at_1920() {
    merge_and_timeline("1920", [1920.0, 1080.0], 1.0);
}

#[test]
fn merge_and_timeline_at_4k() {
    merge_and_timeline("4k", [1920.0, 1080.0], 2.0);
}
