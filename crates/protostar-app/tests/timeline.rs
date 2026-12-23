// SPDX-License-Identifier: MIT OR Apache-2.0
//! The timeline, the curve editor, the viewer's overlays and the cards'
//! pictures (ui-design.md), driven by clicks, drags and keys.

mod common;

use common::{app, click_card, drag, node_id, over_viewer, settle, shoot, shot1, steps, temp, type_into};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use protostar_app::layout::Pane;
use protostar_app::{App, Options};
use protostar_graph::{Id, Interp, ParamValue, Plain, TimeRange};
use serde_json::{Value as Json, json};

type Win = Harness<'static, App>;

const ALT: Modifiers = Modifiers { alt: true, ctrl: false, shift: false, mac_cmd: false, command: false };

const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };

/// Shot 1 with a Transform after its key, viewed in slot 1, its move keyed
/// at 1005 and 1015.
fn moving(name: &str) -> Option<(Win, Id)> {
    let comp = shot1(&temp(name));
    let mut h = app(Options { comp: Some(comp), ..Options::default() }, [1900.0, 1000.0])?;
    let key = node_id(&h, "GreenScreenKey");
    let t = send(
        &mut h,
        json!({"cmd": "node.add", "type": "protostar.transform@1", "name": "Move", "pos": [700, 0],
        "inputs": {"in": {"node": key, "port": "out"}}}),
    );
    let id: Id = serde_json::from_value(t["id"].clone()).unwrap();
    for (f, v) in [(1005.0, [0.0, 0.0]), (1015.0, [60.0, 20.0])] {
        send(&mut h, json!({"cmd": "key.set", "node": id, "param": "translate", "frame": f, "value": v}));
    }
    send(&mut h, json!({"cmd": "viewer.set_slot", "slot": "1", "node": id}));
    h.key_press_modifiers(Modifiers::SHIFT, Key::F);
    steps(&mut h, 2);
    click_card(&mut h, "Move");
    settle(&mut h);
    Some((h, id))
}

fn send(h: &mut Win, r: Json) -> Json {
    h.state_mut().send(r.clone()).unwrap_or_else(|| panic!("{r} was refused"))
}

fn view(h: &mut Win, key: Key) {
    h.key_press_modifiers(ALT, key);
    steps(h, 3);
}

fn value(h: &Win, id: Id, param: &str) -> ParamValue {
    h.state().session().comp().node(id).unwrap().params[param].clone()
}

fn frames(h: &Win, id: Id) -> Vec<f64> {
    value(h, id, "translate").keys().iter().map(|k| k.frame).collect()
}

fn undos(h: &Win) -> usize {
    h.state().session().log().0.len()
}

fn spot(h: &Win, n: usize) -> Pos2 {
    h.state().layers.spots[n].1
}

/// Points per frame in the layers view.
fn step(h: &Win) -> f32 {
    (spot(h, 1).x - spot(h, 0).x) / 10.0
}

#[test]
fn keys_are_picked_moved_scaled_and_eased() {
    let Some((mut h, id)) = moving("keys") else { return };
    view(&mut h, Key::Num2);
    shoot(&mut h, "layers");
    let s = step(&h);

    // One key dragged three frames on, on to whole frames.
    let n = undos(&h);
    let at = spot(&h, 0);
    drag(&mut h, at, at + vec2(s * 3.2, 0.0));
    assert_eq!(frames(&h, id), [1008.0, 1015.0]);
    assert_eq!(undos(&h), n + 1, "a drag is one undo step");
    assert_eq!(h.state().layers.keys.len(), 1, "the dragged key is picked");

    // On to the other key's frame is refused; the last good place stands.
    let at = spot(&h, 0);
    drag(&mut h, at, at + vec2(s * 7.0, 0.0));
    let f = frames(&h, id);
    assert_eq!((f.len(), f[1]), (2, 1015.0));
    assert!(f[0] < 1015.0, "{f:?}");
    assert!(h.state().toasts.is_empty(), "a drag's refusal is not an error");
    h.key_press_modifiers(CTRL, Key::Z);
    steps(&mut h, 2);
    assert_eq!(frames(&h, id), [1008.0, 1015.0]);

    // Both by a box, then Alt on the last spreads them from the first.
    let (a, b) = (spot(&h, 0), spot(&h, 1));
    drag(&mut h, a + vec2(-s * 1.5, -2.0), b + vec2(s * 1.5, 4.0));
    assert_eq!(h.state().layers.keys.len(), 2);
    h.hover_at(b);
    h.step();
    h.event_modifiers(
        egui::Event::PointerButton { pos: b, button: egui::PointerButton::Primary, pressed: true, modifiers: ALT },
        ALT,
    );
    h.step();
    for k in 1..=4 {
        h.event_modifiers(egui::Event::PointerMoved(b + vec2(s * 1.75 * k as f32, 0.0)), ALT);
        h.step();
    }
    h.drop_at(b + vec2(s * 7.0, 0.0));
    steps(&mut h, 2);
    assert_eq!(frames(&h, id), [1008.0, 1022.0]);

    // F9 eases both, Shift+F9 only in, the toolbar holds.
    h.key_press(Key::F9);
    steps(&mut h, 2);
    let both =
        |h: &Win| value(h, id, "translate").keys().iter().map(|k| (k.in_interp, k.out_interp)).collect::<Vec<_>>();
    assert_eq!(both(&h), [(Interp::Ease, Interp::Ease); 2]);
    h.get_by_label("Hold").click();
    steps(&mut h, 2);
    assert_eq!(both(&h), [(Interp::Hold, Interp::Hold); 2]);

    // A typed offset, then Delete takes the keys and not the node.
    h.get_by_role_and_label(Role::SpinButton, "Move (frames)").click();
    steps(&mut h, 2);
    h.get_by_role_and_label(Role::SpinButton, "Move (frames)").type_text("2");
    h.key_press(Key::Enter);
    steps(&mut h, 2);
    assert_eq!(frames(&h, id), [1010.0, 1024.0]);
    h.key_press(Key::Delete);
    steps(&mut h, 2);
    assert!(matches!(value(&h, id, "translate"), ParamValue::Const(_)), "no keys left");
    assert!(h.state().session().comp().node(id).is_some(), "Delete was the keys'");
}

#[test]
fn a_bar_trims_by_its_ends_and_slides_with_its_keys() {
    let Some((mut h, id)) = moving("bars") else { return };
    view(&mut h, Key::Num3);
    // It opens at the sources; what is selected then comes into view.
    click_card(&mut h, "GreenScreenKey");
    steps(&mut h, 2);
    click_card(&mut h, "Move");
    settle(&mut h);
    let s = step(&h);
    let bar = |h: &Win| h.state().layers.bars.iter().find(|(n, _)| *n == id).unwrap().1;
    let time = |h: &Win| h.state().session().comp().node(id).unwrap().time;
    let n = undos(&h);
    let b = bar(&h);
    let left = b.left_center() + vec2(2.0, 0.0);
    drag(&mut h, left, left + vec2(s * 2.0, 0.0));
    assert_eq!(time(&h), Some(TimeRange { first: 1003, last: 1024, offset: 0 }));
    let right = bar(&h).right_center() - vec2(2.0, 0.0);
    drag(&mut h, right, right - vec2(s * 4.0, 0.0));
    shoot(&mut h, "trim");
    assert_eq!(time(&h), Some(TimeRange { first: 1003, last: 1020, offset: 0 }));
    let mid = bar(&h).center();
    drag(&mut h, mid, mid + vec2(s * 3.0, 0.0));
    assert_eq!(time(&h), Some(TimeRange { first: 1006, last: 1023, offset: 3 }));
    assert_eq!(frames(&h, id), [1008.0, 1018.0], "its keys went along");
    assert_eq!(undos(&h), n + 3, "each drag is one undo step");
    settle(&mut h);
    shoot(&mut h, "split");

    // A row and its card are one selection.
    h.get_by_label("GreenScreenKey layer").click();
    steps(&mut h, 2);
    assert_eq!(h.state().selected(), Some(node_id(&h, "GreenScreenKey")));
    // Folding it, among its connections, leaves one row of its own.
    h.get_by_label("Timeline view").click();
    steps(&mut h, 3);
    h.get_by_label("Connections").click();
    steps(&mut h, 2);
    h.key_press(Key::Escape);
    steps(&mut h, 3);
    let rows = h.state().layers.bars.len();
    h.get_by_label("Fold GreenScreenKey").click();
    steps(&mut h, 2);
    assert!(h.state().layers.bars.len() < rows);
}

#[test]
fn arranging_the_timeline_edits_nothing() {
    let Some((mut h, id)) = moving("arrange") else { return };
    view(&mut h, Key::Num2);
    let (a, b) = (spot(&h, 0), spot(&h, 1));
    drag(&mut h, a + vec2(-20.0, -2.0), b + vec2(20.0, 4.0));
    assert_eq!(h.state().layers.keys.len(), 2);
    let state = |h: &Win| {
        let s = h.state();
        let comp = format!("{:?}", s.session().comp());
        (comp, s.selection.clone(), s.layers.keys.clone(), s.frame, s.range(), undos(h), s.session().log().1.len())
    };
    let before = state(&h);
    let names = |h: &Win| {
        let comp = h.state().session().comp();
        h.state().layers.bars.iter().map(|(n, _)| comp.node(*n).unwrap().name.clone()).collect::<Vec<_>>()
    };
    let sources = names(&h);
    assert_eq!(sources.last().unwrap(), "Move", "the viewed node comes after all that feeds it");
    for name in ["Connections", "Animated only", "Curves", "Keys", "Animated only", "Sources first"] {
        h.get_by_label(name).click();
        steps(&mut h, 3);
        assert!(state(&h) == before, "{name} changed more than the view");
        match name {
            "Connections" => {
                let mut now = names(&h);
                assert_eq!(now[0], "Move", "the viewed node leads");
                let mut all = sources.clone();
                now.sort();
                all.sort();
                assert_eq!(now, all, "each has one bar, either way");
            }
            "Curves" => assert!(h.state().layers.curves),
            _ => {}
        }
    }
    assert_eq!(names(&h), sources);

    // With nothing keyed, Animated only says so and has the way back.
    let keys = h.state().layers.keys.clone();
    send(&mut h, json!({"cmd": "key.remove", "keys": keys}));
    let keyed: Vec<Id> = h
        .state()
        .session()
        .comp()
        .graph
        .nodes
        .iter()
        .filter(|(_, n)| n.params.values().any(|v| !v.keys().is_empty()))
        .map(|(i, _)| *i)
        .collect();
    for id in keyed {
        let comp = h.state().session().comp();
        let keys: Vec<Id> = comp.node(id).unwrap().params.values().flat_map(|v| v.keys()).map(|k| k.id).collect();
        send(&mut h, json!({"cmd": "key.remove", "keys": keys}));
    }
    h.get_by_label("Animated only").click();
    steps(&mut h, 3);
    assert!(h.state().layers.bars.is_empty());
    shoot(&mut h, "animated-none");
    h.get_by_label("Show every node").click();
    steps(&mut h, 3);
    assert_eq!(names(&h), sources);
    assert!(h.state().session().comp().node(id).is_some());
}

#[test]
fn the_timeline_chooses_what_k_keys() {
    let Some((mut h, id)) = moving("choose") else { return };
    view(&mut h, Key::Num3);
    h.get_by_label("Parameter to animate").click();
    steps(&mut h, 3);
    shoot(&mut h, "choose");
    let left = |n: &egui_kittest::Node<'_>| n.rect().min.x;
    h.query_all_by_label("Rotate").min_by(|a, b| left(a).total_cmp(&left(b))).unwrap().click();
    steps(&mut h, 3);
    assert_eq!(h.state().active(), Some((id, "rotate".to_owned())));
    let n = undos(&h);
    h.key_press(Key::K);
    steps(&mut h, 2);
    assert_eq!(value(&h, id, "rotate").keys().len(), 1, "K keys what was chosen");
    assert_eq!(frames(&h, id), [1005.0, 1015.0], "and nothing else");
    assert_eq!(undos(&h), n + 1);
}

#[test]
fn a_curve_drags_by_its_keys_and_handles() {
    let Some((mut h, id)) = moving("curves") else { return };
    view(&mut h, Key::Num2);
    h.key_press(Key::C);
    steps(&mut h, 3);
    assert!(h.state().layers.curves);
    // The y of the second key, up: only that number changes.
    let plot = h.state().layers.curve.spots.clone();
    let (_, at) = *plot.iter().rfind(|(l, _)| l == "Move.translate.y").unwrap();
    let n = undos(&h);
    drag(&mut h, at, at - vec2(0.0, 60.0));
    let v = value(&h, id, "translate");
    let Plain::List(xy) = &v.keys()[1].value else { panic!() };
    assert_eq!(xy[0].as_f64(), Some(60.0), "x stays");
    assert!(xy[1].as_f64().unwrap() > 23.0, "{xy:?}");
    assert_eq!(v.keys()[1].frame, 1015.0);
    assert_eq!(undos(&h), n + 1);
    // Eased, it has a handle; dragging that shapes the ease.
    h.key_press(Key::F9);
    steps(&mut h, 2);
    shoot(&mut h, "curves");
    let (_, at) = *h.state().layers.curve.handles.first().unwrap();
    let s = step_of(&h);
    drag(&mut h, at, at - vec2(s * 2.0, 0.0));
    let e = value(&h, id, "translate").keys()[1].ease_in.unwrap();
    assert!((e.influence - (1.0 / 3.0 + 0.2)).abs() < 0.02, "{e:?}");
}

/// Points per frame, from the curve's two keys.
fn step_of(h: &Win) -> f32 {
    let s: Vec<_> = h.state().layers.curve.spots.iter().filter(|(l, _)| l == "Move.translate.x").collect();
    (s[1].1.x - s[0].1.x) / 10.0
}

#[test]
fn the_transform_box_moves_scales_and_keys() {
    let Some((mut h, id)) = moving("box") else { return };
    h.state_mut().frame = 1015.0;
    settle(&mut h);
    shoot(&mut h, "transform");
    let view = |h: &Win| h.state().viewer.view_at.unwrap();
    // Zoom out, so the corners are in the viewer.
    h.state_mut().viewer.zoom = Some(view(&h).vp.zoom * 0.6);
    settle(&mut h);
    let v = view(&h);
    let n = undos(&h);
    let (a, b) = (v.to_screen([300.0, 200.0]), v.to_screen([340.0, 230.0]));
    drag(&mut h, a, b);
    let t = value(&h, id, "translate");
    let at = t.at(1015.0).unwrap().numbers().unwrap();
    assert!((at[0] - 100.0).abs() < 1.0 && (at[1] - 50.0).abs() < 1.0, "down the screen is down: {at:?}");
    assert_eq!(t.keys().len(), 2, "the key there was changed");
    assert_eq!(t.at(1005.0).unwrap().numbers().unwrap(), [0.0, 0.0]);
    assert_eq!(undos(&h), n + 1);
    // The bottom right corner, pulled out: the frame's corner is under the
    // pointer. Scale isn't animated, so it gets no key.
    let (a, b) = (v.to_screen([1060.0, 590.0]), v.to_screen([1156.0, 644.0]));
    drag(&mut h, a, b);
    let s = value(&h, id, "scale");
    assert!(s.keys().is_empty());
    let s = s.at(1015.0).unwrap().numbers().unwrap();
    assert!((s[0] - 1.2).abs() < 0.01 && (s[1] - 1.2).abs() < 0.01, "{s:?}");
    settle(&mut h);
    shoot(&mut h, "transform_scaled");
}

#[test]
fn the_ruler_holds_still_as_the_frame_changes() {
    let Some(mut h) = app(Options::default(), [1600.0, 900.0]) else { return };
    let ruler = |h: &mut Win, frame: f64| {
        h.state_mut().frame = frame;
        steps(h, 3);
        h.get_by_role_and_label(Role::Slider, "Ruler").rect()
    };
    // Digits differ in width: 1 is narrow, 8 is wide.
    let at = ruler(&mut h, 1011.0);
    for f in [1008.0, 1001.0, 1088.0, 1100.0] {
        assert_eq!(ruler(&mut h, f), at, "the ruler moved at frame {f}");
    }
}

#[test]
fn shape_and_corner_pin_handles_follow_the_pointer() {
    let Some(mut h) = app(Options::default(), [1600.0, 900.0]) else { return };
    let shape = send(&mut h, json!({"cmd": "node.add", "type": "protostar.shape@1", "name": "Box", "pos": [0, 0]}));
    let shape: Id = serde_json::from_value(shape["id"].clone()).unwrap();
    let pin = send(
        &mut h,
        json!({"cmd": "node.add", "type": "protostar.corner-pin@1", "name": "Pin", "pos": [300, 0],
        "inputs": {"in": {"node": shape, "port": "out"}}}),
    );
    let pin: Id = serde_json::from_value(pin["id"].clone()).unwrap();
    send(&mut h, json!({"cmd": "viewer.set_slot", "slot": "1", "node": pin}));
    h.key_press_modifiers(Modifiers::SHIFT, Key::F);
    steps(&mut h, 2);
    click_card(&mut h, "Box");
    settle(&mut h);
    // Zoom out, so the frame's corners are in the viewer.
    h.state_mut().viewer.zoom = Some(h.state().viewer.view_at.unwrap().vp.zoom * 0.6);
    settle(&mut h);
    let v = h.state().viewer.view_at.unwrap();
    let numbers = |h: &Win, id: Id, p: &str| value(h, id, p).at(1.0).unwrap().numbers().unwrap();
    let close = |a: Vec<f64>, b: [f64; 2]| (a[0] - b[0]).abs() < 1.5 && (a[1] - b[1]).abs() < 1.5;
    let n = undos(&h);
    // The Shape's middle, moved right and down.
    drag(&mut h, v.to_screen([960.0, 540.0]), v.to_screen([1060.0, 590.0]));
    assert!(close(numbers(&h, shape, "position"), [100.0, 50.0]), "{:?}", numbers(&h, shape, "position"));
    // Its bottom right corner, pulled out: it grows about its middle.
    drag(&mut h, v.to_screen([1360.0, 740.0]), v.to_screen([1460.0, 790.0]));
    assert!(close(numbers(&h, shape, "size"), [800.0, 400.0]), "{:?}", numbers(&h, shape, "size"));
    assert_eq!(undos(&h), n + 2, "a drag is one step");
    shoot(&mut h, "shape-handles");
    // The CornerPin's top left, pulled in.
    click_card(&mut h, "Pin");
    settle(&mut h);
    drag(&mut h, v.to_screen([0.0, 0.0]), v.to_screen([120.0, 60.0]));
    assert!(close(numbers(&h, pin, "top_left"), [120.0, 60.0]), "{:?}", numbers(&h, pin, "top_left"));
    assert!(close(numbers(&h, pin, "top_right"), [1920.0, 0.0]), "the others stay");
    settle(&mut h);
    shoot(&mut h, "corner-pin-handles");
}

#[test]
fn roto_points_are_dragged_added_and_removed_at_every_key() {
    let comp = shot1(&temp("points"));
    let Some(mut h) = app(Options { comp: Some(comp), ..Options::default() }, [1900.0, 1000.0]) else { return };
    click_card(&mut h, "Plate");
    h.key_press(Key::Num1);
    click_card(&mut h, "Garbage");
    settle(&mut h);
    let id = node_id(&h, "Garbage");
    send(&mut h, json!({"cmd": "param.animate", "node": id, "param": "shapes", "frame": 1001.0}));
    send(&mut h, json!({"cmd": "param.animate", "node": id, "param": "shapes", "frame": 1020.0}));
    steps(&mut h, 2);
    let counts = |h: &Win| -> Vec<usize> {
        let v = value(h, id, "shapes");
        v.keys().iter().map(|k| k.value.as_list().unwrap()[0].get("points").unwrap().as_list().unwrap().len()).collect()
    };
    assert_eq!(counts(&h), [4, 4]);
    let on = |h: &Win, p: [f64; 2]| h.state().viewer.view_at.unwrap().to_screen(p);

    // Right-click a side: a point there, at both keys.
    let side = on(&h, [500.0, 10.0]);
    h.hover_at(side);
    h.step();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: side,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        h.step();
    }
    steps(&mut h, 2);
    h.get_by_label("Add a point here").click();
    steps(&mut h, 3);
    assert_eq!(counts(&h), [5, 5]);

    // It is picked: dragged, it moves at this key only.
    let to = on(&h, [500.0, 60.0]);
    drag(&mut h, side, to);
    let y = |h: &Win, f: f64| protostar_app::roto::shapes_at(&value(h, id, "shapes"), f)[0].points[1].at[1];
    assert!(
        (y(&h, 1001.0) - 60.0).abs() < 1.0 && (y(&h, 1020.0) - 10.0).abs() < 1.0,
        "{} {}",
        y(&h, 1001.0),
        y(&h, 1020.0)
    );
    settle(&mut h);
    shoot(&mut h, "roto_points");
    h.key_press(Key::Delete);
    steps(&mut h, 2);
    assert_eq!(counts(&h), [4, 4], "Delete takes the point");
    assert!(h.state().session().comp().node(id).is_some());
    assert!(h.state().viewer.error.is_none());
}

#[test]
fn the_ruler_scrubs_and_holds_the_play_range() {
    let Some((mut h, _)) = moving("ruler") else { return };
    over_viewer(&mut h);
    h.state_mut().frame = 1010.0;
    h.key_press(Key::I);
    h.step();
    h.state_mut().frame = 1012.0;
    h.key_press(Key::O);
    h.step();
    assert_eq!(h.state().range(), [1010, 1012]);
    // Shift and the arrows go to the Transform's keys.
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowLeft);
    h.step();
    assert_eq!(h.state().frame, 1005.0);
    // A press on the ruler goes there.
    let r = h.get_by_role_and_label(Role::Slider, "Ruler").rect();
    let at = egui::pos2(r.min.x + r.width() * (12.5 / 24.0), r.min.y + 6.0);
    drag(&mut h, at, at + vec2(1.0, 0.0));
    assert_eq!(h.state().frame, 1013.0);
    // Played, it loops in the range.
    h.key_press(Key::P);
    let mut seen = std::collections::BTreeSet::new();
    let start = std::time::Instant::now();
    while start.elapsed() < std::time::Duration::from_millis(1500) {
        h.step();
        seen.insert(h.state().frame as i64);
    }
    h.key_press(Key::Escape);
    h.step();
    assert!(!h.state().playing(), "Esc stops");
    seen.remove(&1013);
    assert_eq!(seen.into_iter().collect::<Vec<_>>(), [1010, 1011, 1012]);
    // Typed, the frame is clamped to the comp.
    h.state_mut().frame = 1001.0;
    h.step();
    let f = h.get_by_role_and_label(Role::SpinButton, "Frame");
    f.click();
    steps(&mut h, 2);
    h.get_by_role_and_label(Role::SpinButton, "Frame").type_text("5000");
    h.key_press(Key::Enter);
    steps(&mut h, 2);
    assert_eq!(h.state().frame, 1024.0);
}

#[test]
fn thumbnails_show_each_cards_result() {
    let Some((mut h, _)) = moving("thumbs") else { return };
    assert!(h.state().layout.thumbnails, "on by default");
    h.key_press_modifiers(Modifiers::SHIFT, Key::F);
    let start = std::time::Instant::now();
    while h.state().viewer.thumbs.textures().len() < 5 {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert!(start.elapsed().as_secs() < 30, "{} pictures", h.state().viewer.thumbs.textures().len());
    }
    steps(&mut h, 2);
    shoot(&mut h, "thumbnails");
    // Turned off, then a value typed still reads and the viewer settles.
    h.state_mut().layout.thumbnails = false;
    h.state_mut().show_pane(Pane::Properties);
    steps(&mut h, 2);
    type_into(&mut h, "Rotate", "10");
    settle(&mut h);
    assert!(h.state().viewer.error.is_none());
}

/// Steps until the range is cached or the caching ends.
fn cached(h: &mut Win) {
    let start = std::time::Instant::now();
    while h.state().viewer.caching() {
        assert!(start.elapsed().as_secs() < 60, "{:?}", h.state().viewer.kept);
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    steps(h, 2);
}

/// What the readout by the ruler says.
fn readout(h: &Win) -> String {
    h.get_by_role_and_label(Role::Button, "Playback cache").value().unwrap_or_default()
}

#[test]
fn paused_look_ahead_survives_fit_resize_and_respects_clear_and_proxy() {
    use std::time::{Duration, Instant};

    let dir = temp("fit-playback");
    let Some(mut h) = app(Options { comp: Some(shot1(&dir)), ..Options::default() }, [1600.0, 960.0]) else {
        return;
    };
    let bg = node_id(&h, "Background");
    send(&mut h, json!({"cmd": "viewer.set_slot", "slot": "1", "node": bg}));
    settle(&mut h);
    let at = h.state().frame;
    let wait = Instant::now();
    while h.state().viewer.kept.len() < 9 {
        assert!(wait.elapsed() < Duration::from_secs(30), "{:?}", h.state().viewer.error);
        std::thread::sleep(Duration::from_millis(5));
        h.step();
    }
    let held = h.state().viewer.kept.clone();
    assert_eq!(held.len(), 9);
    for [w, height] in [[1400., 860.], [1850., 970.], [1600., 960.]] {
        h.set_size(vec2(w, height));
        steps(&mut h, 4);
        assert_eq!(h.state().viewer.kept, held);
        assert_eq!(h.state().frame, at);
        assert!(!h.state().playing());
    }
    h.state_mut().viewer.clear_cache();
    settle(&mut h);
    std::thread::sleep(Duration::from_millis(850));
    steps(&mut h, 3);
    assert!(h.state().viewer.kept.is_empty(), "clear stays clear at the same frame");
    h.state_mut().viewer.cache_range();
    cached(&mut h);
    assert!(!h.state().viewer.kept.is_empty());
    h.state_mut().viewer.proxy = protostar_engine::Proxy::Half;
    steps(&mut h, 2);
    assert!(h.state().viewer.kept.is_empty(), "full-resolution frames cannot stand in for a proxy");
}

#[test]
fn disk_proxies_are_opt_in_local_and_reusable_after_reopening() {
    let dir = temp("proxy-controls");
    let root = dir.join("proxies");
    let layout = dir.join("layout.json");
    let comp = shot1(&dir);
    let original = std::fs::read(&comp).unwrap();
    let open = || {
        let mut h = app(
            Options {
                comp: Some(comp.clone()),
                layout: Some(layout.clone()),
                proxy_dir: Some(root.clone()),
                ..Options::default()
            },
            [1600., 960.],
        )?;
        let bg = node_id(&h, "Background");
        send(&mut h, json!({"cmd":"viewer.set_slot", "slot":"1", "node":bg}));
        h.state_mut().viewer.room.look_ahead = false;
        settle(&mut h);
        Some(h)
    };
    let menu = |h: &mut Win| {
        h.get_by_role_and_label(Role::Button, "Playback cache").click();
        steps(h, 4);
    };
    let wait = |h: &mut Win| {
        common::until(h, "disk proxy event", |h| {
            let s = h.state().viewer.room.disk.as_ref().unwrap().status();
            assert!(s.error.is_none(), "{s:?}");
            !s.busy && s.queued == 0
        })
    };
    let half = |h: &mut Win| {
        h.state_mut().viewer.update_now();
        h.state_mut().viewer.proxy = protostar_engine::Proxy::Half;
        steps(h, 3);
        settle(h);
        assert!(h.state().viewer.error.is_none());
        wait(h);
        h.state().viewer.read_back(0).unwrap().2
    };
    let Some(mut h) = open() else { return };
    assert_eq!(h.state().viewer.room.proxy_gb, 0);
    assert!(!root.exists());
    let edits = undos(&h);
    menu(&mut h);
    h.get_by_label("EXR disk cache").click();
    steps(&mut h, 5);
    wait(&mut h);
    assert_eq!(h.state().viewer.room.proxy_gb, 8);
    assert_eq!(protostar_app::layout::Layout::load(&layout).proxy_gb, 8);
    h.key_press(Key::Escape);
    steps(&mut h, 3);
    let first = half(&mut h);
    assert!(h.state().viewer.room.disk.as_ref().unwrap().status().writes > 0);
    assert_eq!(undos(&h), edits);
    drop(h);

    let mut h = open().unwrap();
    wait(&mut h);
    assert_eq!(h.state().viewer.room.proxy_gb, 8);
    assert!(first == half(&mut h));
    assert!(h.state().viewer.room.disk.as_ref().unwrap().status().hits > 0);
    menu(&mut h);
    shoot(&mut h, "proxy-cache");
    h.get_by_role_and_label(Role::Button, "Purge proxies").click();
    steps(&mut h, 5);
    wait(&mut h);
    assert_eq!(h.state().viewer.room.proxy_gb, 0);
    assert_eq!(protostar_app::layout::Layout::load(&layout).proxy_gb, 0);
    assert_eq!(h.state().viewer.room.disk.as_ref().unwrap().status().bytes, 0);
    assert_eq!(std::fs::read(&comp).unwrap(), original);
    assert_eq!(undos(&h), edits);
}

#[test]
fn play_when_ready_advances_in_order_wraps_and_reuses_the_range() {
    let comp = shot1(&temp("ready"));
    let Some(mut h) = app(Options { comp: Some(comp), ..Options::default() }, [1600., 960.]) else { return };
    let bg = node_id(&h, "Background");
    send(&mut h, json!({"cmd":"viewer.set_slot", "slot":"1", "node":bg}));
    h.state_mut().viewer.room.look_ahead = false;
    let [first, last] = h.state().range();
    h.state_mut().frame = (last - 3) as f64;
    settle(&mut h);
    let undo = undos(&h);
    let mut at = last - 3;
    let mut advances = 0;
    let start = std::time::Instant::now();
    h.key_press_modifiers(CTRL, Key::P);
    while advances <= last - first {
        h.step();
        assert!(h.state().viewer.error.is_none(), "{:?}", h.state().viewer.error);
        assert!(start.elapsed().as_secs() < 30, "stalled at {at} after {advances} frames");
        let shown = h.state().viewer.shown_frame().unwrap() as i64;
        if at != shown {
            assert_eq!(shown, if at == last { first } else { at + 1 });
            assert!(h.state().playing());
            at = shown;
            advances += 1;
        }
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
    h.key_press(Key::P);
    steps(&mut h, 3);
    assert!(!h.state().playing());
    assert_eq!(h.state().viewer.kept.len(), advances as usize);
    h.get_by_role_and_label(Role::Button, "Playback cache").click();
    steps(&mut h, 3);
    h.get_by_role_and_label(Role::Button, "Play when ready").click();
    steps(&mut h, 3);
    assert!(h.query_by_role_and_label(Role::Button, "Clear cache").is_none());
    assert!(h.state().playing(), "a warm range starts immediately");
    assert!(!h.state().viewer.preparing());
    h.key_press(Key::Escape);
    steps(&mut h, 3);
    assert!(!h.state().playing());
    assert_eq!(undos(&h), undo);
}

#[test]
fn play_when_ready_respects_cache_limits_and_disarms_on_changes() {
    let comp = shot1(&temp("ready-limits"));
    let Some(mut h) = app(Options { comp: Some(comp), ..Options::default() }, [1600., 960.]) else { return };
    let bg = node_id(&h, "Background");
    send(&mut h, json!({"cmd":"viewer.set_slot", "slot":"1", "node":bg}));
    h.state_mut().viewer.room.look_ahead = false;
    settle(&mut h);
    let range = h.state().range();
    let (at, undo) = (h.state().frame, undos(&h));
    // Deliberately too small for even one texture.
    h.state_mut().viewer.clear_cache();
    h.state_mut().viewer.room.gb = 0.00001;
    settle(&mut h);
    let arm = |h: &mut Win| {
        assert!(!h.state().viewer.preparing() && !h.state().playing());
        h.key_press_modifiers(CTRL, Key::P);
        steps(h, 3);
        let v = &h.state().viewer;
        assert!(v.preparing(), "frame {} budget {} {:?} {:?}", h.state().frame, v.room.gb, v.cached(range), v.error);
        assert!(!h.state().playing() && !h.state().viewer.caching());
        assert!(h.state().viewer.cached(range).bytes <= h.state().viewer.room.bytes());
    };
    arm(&mut h);
    shoot(&mut h, "limited");
    h.get_by_role_and_label(Role::Button, "Cancel").click();
    steps(&mut h, 3);
    assert_eq!((h.state().frame, undos(&h)), (at, undo));
    arm(&mut h);
    h.key_press(Key::Escape);
    steps(&mut h, 3);
    arm(&mut h);
    h.state_mut().frame = (range[0] + 2) as f64;
    settle(&mut h);
    arm(&mut h);
    h.key_press(Key::I);
    steps(&mut h, 3);
    arm(&mut h);
    h.key_press_modifiers(CTRL, Key::P);
    steps(&mut h, 3);
    assert!(!h.state().viewer.preparing());
    h.state_mut().frame = range[0] as f64;
    settle(&mut h);
    arm(&mut h);
    assert_eq!(h.state().frame, (range[0] + 2) as f64, "start at In when outside the range");
    h.state_mut().viewer.proxy = protostar_engine::Proxy::Half;
    settle(&mut h);
    arm(&mut h);
    h.state_mut().viewer.clear_cache();
    settle(&mut h);
    arm(&mut h);
    h.get_by_role_and_label(Role::Button, "Play now").click();
    steps(&mut h, 3);
    assert!(h.state().playing() && !h.state().viewer.preparing());
    h.key_press(Key::P);
    settle(&mut h);
    assert_eq!(undos(&h), undo);
    arm(&mut h);
    let plate = node_id(&h, "Plate");
    send(&mut h, json!({"cmd":"viewer.set_slot", "slot":"1", "node":plate}));
    settle(&mut h);
    arm(&mut h);
    // Raising the budget lets the pending request continue.
    h.state_mut().viewer.room.gb = 1.0;
    common::until(&mut h, "ready after raising the budget", |h| h.state().playing());
    assert!(!h.state().viewer.preparing());
}

#[test]
fn the_range_is_cached_without_playing_and_the_cache_says_how_full_it_is() {
    let dir = temp("cache");
    let layout = dir.join("layout.json");
    let options = Options { comp: Some(shot1(&dir)), layout: Some(layout.clone()), ..Options::default() };
    let Some(mut h) = app(options, [1600.0, 960.0]) else { return };
    settle(&mut h);
    let bg = node_id(&h, "Background");
    send(&mut h, json!({"cmd": "viewer.set_slot", "slot": "1", "node": bg}));
    settle(&mut h);
    let [first, last] = h.state().range();
    let of = (last - first + 1) as usize;
    let (frame, undo) = (h.state().frame, undos(&h));
    assert!(readout(&h).starts_with(&format!("0 of {of} frames, 0 of ")), "{}", readout(&h));

    // From the menu by the ruler.
    h.get_by_role_and_label(Role::Button, "Playback cache").click();
    steps(&mut h, 3);
    shoot(&mut h, "cache-menu");
    h.get_by_role_and_label(Role::Button, "Cache the range").click();
    steps(&mut h, 2);
    cached(&mut h);
    assert_eq!(h.state().viewer.kept.len(), of);
    assert_eq!((h.state().frame, h.state().playing(), undos(&h)), (frame, false, undo), "nothing played or changed");
    assert!(readout(&h).starts_with(&format!("{of} of {of} frames, ")), "{}", readout(&h));
    shoot(&mut h, "cache-full-range");

    // Cleared, and filled again round a gap.
    h.get_by_role_and_label(Role::Button, "Clear cache").click();
    steps(&mut h, 3);
    assert!(h.state().viewer.kept.is_empty());
    assert!(readout(&h).starts_with(&format!("0 of {of}")), "{}", readout(&h));

    // A change to the picture while it goes on ends it.
    h.key_press(Key::Escape);
    steps(&mut h, 3);
    h.state_mut().viewer.cache_range();
    h.step();
    h.state_mut().viewer.proxy = protostar_engine::Proxy::Half;
    steps(&mut h, 4);
    assert!(!h.state().viewer.caching());
    h.state_mut().viewer.proxy = protostar_engine::Proxy::Full;

    // Too small for them all: it stops, and says it is full.
    settle(&mut h);
    let one = {
        h.state_mut().viewer.cache_range();
        cached(&mut h);
        h.state().viewer.cached([first, last]).bytes / of
    };
    h.state_mut().viewer.clear_cache();
    h.state_mut().viewer.room.gb = (one * 5 + one / 2) as f64 / (1u64 << 30) as f64;
    steps(&mut h, 2);
    h.state_mut().viewer.cache_range();
    cached(&mut h);
    assert_eq!(h.state().viewer.kept.len(), 5);
    assert!(readout(&h).contains("full"), "{}", readout(&h));
    shoot(&mut h, "cache-no-room");

    // The size is this machine's, and comes back with the app.
    h.state_mut().viewer.room.gb = 3.5;
    steps(&mut h, 2);
    drop(h);
    let Some(h) = app(Options { layout: Some(layout), ..Options::default() }, [1600.0, 960.0]) else { return };
    assert_eq!(h.state().viewer.room.now(), 3.5);
}
