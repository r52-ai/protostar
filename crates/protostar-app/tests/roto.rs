// SPDX-License-Identifier: MIT OR Apache-2.0
//! Several shapes on one Roto, the Invert Alpha node, and cards that have
//! nothing to open to (design/specs/roto-and-invert-alpha.md, ADR 0067),
//! driven as the artist would.

mod common;

use common::{click_card, drag, node_id, over_viewer, settle, shoot, started, steps, temp};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use protostar_app::layout::Pane;
use protostar_app::roto::shapes_at;
use protostar_app::{App, Options};
use protostar_graph::shape::Shape;
use protostar_graph::{Id, ParamValue, Source};
use serde_json::{Value as Json, json};

type Win = Harness<'static, App>;

const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };
const W: u32 = 640;
const H: u32 = 360;
const LEFT: [[f64; 2]; 4] = [[80.0, 80.0], [240.0, 80.0], [240.0, 280.0], [80.0, 280.0]];
const RIGHT: [[f64; 2]; 4] = [[400.0, 80.0], [560.0, 80.0], [560.0, 280.0], [400.0, 280.0]];

fn ok(h: &mut Win, r: Json) -> Json {
    let v = h.state_mut().send(r.clone());
    let v = v.unwrap_or_else(|| panic!("{r}: {:?}", h.state().toasts));
    steps(h, 2);
    v
}

/// Orange (A) over blue (B) in Merge1, which is viewed, and an empty Roto1,
/// wired to nothing, selected.
fn shot(layout: &str, size: [f32; 2]) -> Option<(Win, Id)> {
    let mut h = started(Options::default(), size)?;
    ok(
        &mut h,
        json!({"cmd": "comp.set_settings", "frames": {"first": 1270, "last": 1290},
        "format": {"width": W, "height": H, "aspect": 1.0}}),
    );
    let flat = |c: [f64; 4]| json!({"start": [0, 0], "end": [0, H], "start_colour": c, "end_colour": c});
    let nodes = json!([
        {"name": "Orange", "type": "ramp", "pos": [0, 0], "params": flat([0.9, 0.3, 0.05, 1.0])},
        {"name": "Blue", "type": "ramp", "pos": [260, 0], "params": flat([0.05, 0.1, 0.6, 1.0])},
        {"name": "Roto1", "type": "roto", "pos": [520, 0]},
        {"name": "Merge1", "type": "merge", "pos": [260, 240], "inputs": {"a": "Orange", "b": "Blue"}}
    ]);
    ok(&mut h, json!({"cmd": "graph.build", "nodes": nodes}));
    let merge = node_id(&h, "Merge1");
    ok(&mut h, json!({"cmd": "viewer.set_slot", "slot": "1", "node": merge}));
    h.state_mut().use_layout(layout);
    h.state_mut().frame = 1278.0;
    let roto = node_id(&h, "Roto1");
    h.state_mut().selection = vec![roto];
    h.state_mut().graph.frame(Vec::new());
    settle(&mut h);
    steps(&mut h, 3);
    Some((h, roto))
}

fn screen(h: &Win, at: [f64; 2]) -> Pos2 {
    h.state().viewer.view_at.unwrap().to_screen(at)
}

fn click(h: &mut Win, at: [f64; 2]) {
    let p = screen(h, at);
    h.hover_at(p);
    h.step();
    h.drag_at(p);
    h.step();
    h.drop_at(p);
    h.step();
}

fn outline(h: &mut Win, points: &[[f64; 2]]) {
    for p in points {
        click(h, *p);
    }
    steps(h, 2);
}

fn press(h: &mut Win, label: &str) {
    h.get_by_role_and_label(Role::Button, label).click();
    steps(h, 3);
}

/// A card in the graph; the viewer names the node it edits as well.
fn card_at(h: &Win, name: &str) -> egui::Rect {
    let view = h.state().graph.rect.unwrap();
    let mut all = h.get_all_by_role_and_label(Role::Button, name).map(|n| n.rect());
    all.find(|r| view.contains(r.center())).unwrap()
}

fn double_click(h: &mut Win, at: Pos2) {
    // Each event is a quarter of a second here, longer than a double click.
    let delay = |h: &Win, s: f64| h.ctx.options_mut(|o| o.input_options.max_double_click_delay = s);
    h.hover_at(at);
    // Long enough after the last click not to be its third.
    steps(h, 12);
    delay(h, 0.8);
    for _ in 0..2 {
        // Not `drop_at`, which takes the pointer away between the two.
        for pressed in [true, false] {
            let (button, modifiers) = (egui::PointerButton::Primary, Modifiers::NONE);
            h.event(egui::Event::PointerButton { pos: at, button, pressed, modifiers });
        }
    }
    steps(h, 4);
    delay(h, 0.3);
}

fn has(h: &Win, role: Role, label: &str) -> bool {
    h.query_all_by_role_and_label(role, label).next().is_some()
}

fn value(h: &Win, id: Id) -> ParamValue {
    h.state().session().comp().node(id).unwrap().params["shapes"].clone()
}

fn shapes(h: &Win, id: Id) -> Vec<Shape> {
    shapes_at(&value(h, id), h.state().frame)
}

fn named(h: &Win, id: Id) -> Vec<String> {
    protostar_app::roto::names(&shapes(h, id))
}

fn undos(h: &Win) -> usize {
    h.state().session().log().0.len()
}

/// Both squares, drawn: the first closed by Enter, the second on its first
/// point.
fn two(h: &mut Win) {
    outline(h, &LEFT);
    h.key_press(Key::Enter);
    steps(h, 3);
    press(h, "Add shape");
    outline(h, &RIGHT);
    click(h, RIGHT[0]);
    steps(h, 3);
}

fn wire(h: &Win, id: Id, input: &str) -> Option<Source> {
    h.state().session().comp().node(id).unwrap().inputs.get(input).cloned().flatten()
}

fn matte(node: Id) -> Source {
    Source { node, port: "matte".into() }
}

/// The viewer's 8-bit colour at a format pixel.
fn seen(h: &mut Win, at: [f64; 2]) -> [u8; 4] {
    settle(h);
    assert!(h.state().viewer.error.is_none(), "{:?}", h.state().viewer.error);
    let v = h.state().viewer.view_at.unwrap();
    let p = (v.to_screen(at) - v.rect.min) * v.ppp;
    let (w, _, px) = h.state().viewer.read_back(0).unwrap();
    px[p.y as usize * w as usize + p.x as usize]
}

// ---- Shapes -----------------------------------------------------------------

/// Hold a modifier through the whole gesture, including the pointer move
/// that crosses egui's drag threshold.
fn pull(h: &mut Win, from: [f64; 2], to: [f64; 2], modifiers: Modifiers) {
    let (a, b) = (screen(h, from), screen(h, to));
    let button = egui::PointerButton::Primary;
    h.hover_at(a);
    h.event(egui::Event::ModifiersChanged(modifiers));
    h.event(egui::Event::PointerButton { pos: a, button, pressed: true, modifiers });
    h.hover_at(a.lerp(b, 0.4));
    h.hover_at(b);
    h.event(egui::Event::PointerButton { pos: b, button, pressed: false, modifiers });
    h.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    steps(h, 4);
}

#[test]
fn corner_handles_and_feather_edit_the_selected_shape_independently() {
    let Some((mut h, id)) = shot("Studio", [1700.0, 950.0]) else { return };
    two(&mut h);
    let original = shapes(&h, id);
    let p = original[1].points[0].at;
    click(&mut h, p);
    let before = undos(&h);
    press(&mut h, "Smooth");
    let curved = shapes(&h, id);
    let q = curved[1].points[0];
    assert_ne!(q.tangent_out, [0.0; 2]);
    assert_eq!(q.at, p);
    assert_eq!(undos(&h), before + 1);

    // A round end moves a tangent. Alt on that end breaks its link.
    let end = |t: [f64; 2]| [p[0] + t[0], p[1] + t[1]];
    pull(&mut h, end(q.tangent_out), end([54.0, -10.0]), Modifiers::NONE);
    let linked = shapes(&h, id)[1].points[0];
    assert_ne!(linked.tangent_in, q.tangent_in);
    assert!(linked.tangent_out[0] > 50.0);
    pull(&mut h, end(linked.tangent_out), end([60.0, 8.0]), Modifiers::ALT);
    let broken = shapes(&h, id)[1].points[0];
    assert_eq!(broken.tangent_in, linked.tangent_in);
    assert!(broken.tangent_out[1] > 5.0);

    common::type_into(&mut h, "Feather", "12");
    pull(&mut h, p, end([-30.0, -24.0]), CTRL);
    let soft = shapes(&h, id);
    assert_eq!(soft[0], original[0]);
    assert_eq!(soft[1].points[1..], original[1].points[1..]);
    assert_eq!(soft[1].points[0], broken);
    assert_eq!(soft[1].feather, 12.0);
    assert!(soft[1].feather_points[0].at[0] < -28.0);
    assert_eq!(soft[1].feather_points[1].at, [0.0; 2]);
    h.hover_at(screen(&h, [320.0, 330.0]));
    steps(&mut h, 2);
    shoot(&mut h, "roto-bezier-and-feather");

    press(&mut h, "Corner");
    let sharp = shapes(&h, id);
    assert_eq!(sharp[1].points[0].tangent_in, [0.0; 2]);
    assert_eq!(sharp[1].points[0].tangent_out, [0.0; 2]);
    assert_eq!(sharp[1].feather_points[0].at, soft[1].feather_points[0].at);
    h.key_press_modifiers(CTRL, Key::Z);
    steps(&mut h, 3);
    assert_eq!(shapes(&h, id), soft, "undo restores both handles and local feather");
}

#[test]
fn round_turns_a_corner_into_an_editable_arc_on_every_key() {
    let Some((mut h, id)) = shot("Flow", [1366.0, 768.0]) else { return };
    let merge = node_id(&h, "Merge1");
    ok(&mut h, json!({"cmd": "node.connect", "node": merge, "input": "mask", "source": id, "port": "matte"}));
    for (frame, x) in [(1270, 100), (1290, 150)] {
        let sh = json!({"name":"Panel", "points":[[x,80],[x+280,80],[x+280,280],[x,280]], "feather":12});
        ok(&mut h, json!({"cmd":"key.set","node":id,"param":"shapes","frame":frame,"value":[sh]}));
    }
    settle(&mut h);
    let old = value(&h, id);
    let before = undos(&h);
    click(&mut h, shapes_at(&old, 1278.0)[0].points[0].at);
    press(&mut h, "Round");
    let new = value(&h, id);
    assert_eq!(undos(&h), before + 1);
    assert_eq!(new.keys().len(), 2);
    for (frame, x) in [(1270.0, 100.0), (1278.0, 120.0), (1290.0, 150.0)] {
        let s = &shapes_at(&new, frame)[0];
        assert_eq!((s.points.len(), s.feather_points.len(), s.feather), (5, 5, 12.0));
        assert_eq!(s.points[0].at, [x, 130.0]);
        assert_eq!(s.points[1].at, [x + 50.0, 80.0]);
    }
    assert_eq!(h.state().viewer.roto.points.iter().copied().collect::<Vec<_>>(), [0, 1]);
    let corner = seen(&mut h, [120.0, 80.0]);
    let soft = seen(&mut h, [260.0, 74.0]);
    let centre = seen(&mut h, [260.0, 175.0]);
    assert!(corner[2] > corner[0] && centre[0] > centre[2], "the original corner now shows B");
    assert!(corner[0] < soft[0] && soft[0] < centre[0], "the band mixes A and B");
    shoot(&mut h, "roto-rounded-corner");
    h.key_press_modifiers(CTRL, Key::Z);
    steps(&mut h, 3);
    assert_eq!(value(&h, id), old);
}

#[test]
fn drag_to_draw_a_curve_and_pull_handles_from_an_existing_corner() {
    let Some((mut h, id)) = shot("Flow", [1366.0, 768.0]) else { return };
    pull(&mut h, LEFT[0], [125.0, 50.0], Modifiers::NONE);
    outline(&mut h, &LEFT[1..]);
    press(&mut h, "Finish shape");
    let original = shapes(&h, id);
    assert!(original[0].points[0].tangent_out[0] > 40.0);
    assert_eq!(original[0].points[1].tangent_in, [0.0; 2]);
    let before = undos(&h);
    h.state_mut().frame = 1285.0;
    steps(&mut h, 3);
    pull(&mut h, LEFT[1], [283.0, 119.0], Modifiers::ALT);
    let now = shapes(&h, id);
    let q = now[0].points[1];
    assert_eq!(q.at, original[0].points[1].at);
    assert!(q.tangent_out[0] > 40.0);
    assert_eq!(q.tangent_in, q.tangent_out.map(|x| -x));
    assert_eq!(now[0].feather_points[1].tangent_out, q.tangent_out);
    assert_eq!(shapes_at(&value(&h, id), 1278.0), original);
    assert_eq!(undos(&h), before + 1);
    h.key_press_modifiers(CTRL, Key::Z);
    steps(&mut h, 3);
    assert_eq!(shapes(&h, id), original);
}

#[test]
fn several_shapes_are_drawn_on_one_roto() {
    let Some((mut h, id)) = shot("Studio", [1700.0, 950.0]) else { return };
    assert!(h.state().viewer.roto.draw, "an empty Roto is ready to draw on");
    assert!(!has(&h, Role::Button, "Add shape"), "one is being drawn");
    let before = undos(&h);
    outline(&mut h, &LEFT);
    shoot(&mut h, "roto-draft");
    assert_eq!((shapes(&h, id).len(), undos(&h)), (0, before), "nothing is in the comp yet");
    h.key_press(Key::Enter);
    steps(&mut h, 3);
    assert_eq!((named(&h, id), undos(&h)), (vec!["Shape1".into()], before + 1));
    assert!(!h.state().viewer.roto.draw, "closed, it is edited");

    // A click on the empty image starts nothing.
    click(&mut h, [320.0, 330.0]);
    assert!(h.state().viewer.roto.draft.is_empty());

    press(&mut h, "Add shape");
    assert!(h.state().viewer.roto.draw);
    outline(&mut h, &RIGHT);
    click(&mut h, RIGHT[0]);
    steps(&mut h, 3);
    assert_eq!((named(&h, id), undos(&h)), (vec!["Shape1".into(), "Shape2".into()], before + 2));
    assert_eq!(h.state().viewer.roto.shape, Some(1), "the new one is the one edited");
    settle(&mut h);
    shoot(&mut h, "roto-two-shapes");

    // Picking in the list is the viewer's pick, and the other way about.
    press(&mut h, "Shape1");
    assert_eq!(h.state().viewer.roto.shape, Some(0));
    let edge = [480.0, 80.0];
    click(&mut h, edge);
    steps(&mut h, 2);
    assert_eq!(h.state().viewer.roto.shape, Some(1), "clicked by its outline");
    assert_eq!(undos(&h), before + 2, "picking isn't an edit");

    // Undo and redo take the shape and give it back, with it picked.
    h.key_press_modifiers(CTRL, Key::Z);
    steps(&mut h, 3);
    assert_eq!((named(&h, id).len(), h.state().viewer.roto.shape), (1, Some(0)));
    h.key_press_modifiers(CTRL.plus(Modifiers::SHIFT), Key::Z);
    steps(&mut h, 3);
    assert_eq!((named(&h, id).len(), h.state().viewer.roto.shape), (2, Some(1)));
}

#[test]
fn a_shape_begun_is_finished_dropped_or_kept_but_never_lost() {
    let Some((mut h, id)) = shot("Studio", [1700.0, 950.0]) else { return };
    outline(&mut h, &LEFT);
    h.key_press(Key::Enter);
    steps(&mut h, 2);
    press(&mut h, "Add shape");
    let before = undos(&h);
    over_viewer(&mut h);

    // Too few to close: Enter says so, and nothing else takes it.
    outline(&mut h, &RIGHT[..2]);
    h.key_press(Key::Enter);
    steps(&mut h, 2);
    assert!(h.query_all_by_label_contains("at least three points").count() >= 1);
    assert_eq!((h.state().viewer.roto.draft.len(), shapes(&h, id).len()), (2, 1));
    // Undo, Backspace and Delete take the last point, never the node.
    h.key_press(Key::Backspace);
    steps(&mut h, 2);
    assert_eq!(h.state().viewer.roto.draft.len(), 1);
    click(&mut h, RIGHT[1]);
    h.key_press_modifiers(CTRL, Key::Z);
    steps(&mut h, 2);
    assert_eq!(h.state().viewer.roto.draft.len(), 1);
    for _ in 0..3 {
        h.key_press(Key::Delete);
        steps(&mut h, 2);
    }
    assert!(h.state().viewer.roto.draft.is_empty());
    assert_eq!((shapes(&h, id).len(), undos(&h)), (1, before), "the node and its shape are there");

    // One Escape drops all of it.
    outline(&mut h, &RIGHT[..3]);
    h.key_press(Key::Escape);
    steps(&mut h, 2);
    assert!(!h.state().viewer.roto.draw && h.state().viewer.roto.draft.is_empty());
    assert_eq!((shapes(&h, id).len(), undos(&h)), (1, before));

    // Going elsewhere asks first: kept, then finished, and then it goes.
    press(&mut h, "Add shape");
    outline(&mut h, &RIGHT);
    click_card(&mut h, "Blue");
    assert!(h.query_by_label("Finish this shape first?").is_some());
    steps(&mut h, 2);
    shoot(&mut h, "roto-unfinished");
    press(&mut h, "Keep drawing");
    assert_eq!((h.state().selected(), h.state().viewer.roto.draft.len()), (Some(id), 4));
    click_card(&mut h, "Blue");
    h.get_all_by_role_and_label(Role::Button, "Finish shape").last().unwrap().click();
    steps(&mut h, 3);
    assert_eq!((shapes(&h, id).len(), undos(&h)), (2, before + 1));
    assert_eq!(h.state().selected(), Some(node_id(&h, "Blue")));

    // Dropped, for another frame.
    click_card(&mut h, "Roto1");
    press(&mut h, "Add shape");
    outline(&mut h, &[[300.0, 100.0], [340.0, 100.0]]);
    over_viewer(&mut h);
    h.key_press(Key::ArrowRight);
    steps(&mut h, 2);
    assert_eq!(h.state().frame, 1278.0);
    press(&mut h, "Discard it");
    assert_eq!((h.state().frame, shapes(&h, id).len(), undos(&h)), (1279.0, 2, before + 1));
}

#[test]
fn a_shape_added_between_keys_is_at_them_all_and_moves_nothing() {
    let Some((mut h, id)) = shot("Studio", [1700.0, 950.0]) else { return };
    let square =
        |x: f64| json!([{"name": "Subject", "points": [[x, 80], [x + 100.0, 80], [x + 100.0, 280], [x, 280]]}]);
    for (f, x) in [(1270, 40.0), (1290, 140.0)] {
        ok(&mut h, json!({"cmd": "key.set", "node": id, "param": "shapes", "frame": f, "value": square(x)}));
    }
    let at = |h: &Win, f: f64| shapes_at(&value(h, id), f);
    let (a, b, between) = (at(&h, 1270.0), at(&h, 1290.0), at(&h, 1278.0));
    press(&mut h, "Add shape");
    outline(&mut h, &RIGHT);
    h.key_press(Key::Enter);
    steps(&mut h, 3);
    assert_eq!(value(&h, id).keys().len(), 2, "no third key");
    assert_eq!((&at(&h, 1270.0)[0], &at(&h, 1290.0)[0], &at(&h, 1278.0)[0]), (&a[0], &b[0], &between[0]));
    assert_eq!(at(&h, 1270.0)[1], at(&h, 1290.0)[1], "it is the same at both");
    let name = at(&h, 1270.0)[1].name.clone().unwrap();

    // Turned inside out, off, renamed and deleted at every key.
    press(&mut h, "Subject");
    h.get_by_role_and_label(Role::CheckBox, "Invert shape").click();
    steps(&mut h, 2);
    assert!([1270.0, 1290.0].iter().all(|f| at(&h, *f)[0].invert && !at(&h, *f)[1].invert));
    h.get_by_role_and_label(Role::CheckBox, &format!("Enable {name}")).click();
    steps(&mut h, 2);
    assert!([1270.0, 1290.0].iter().all(|f| at(&h, *f)[0].enabled && !at(&h, *f)[1].enabled));
    press(&mut h, &name);
    let n = undos(&h);
    press(&mut h, &format!("Delete {name}"));
    assert_eq!((undos(&h), at(&h, 1270.0).len(), at(&h, 1290.0).len()), (n + 1, 1, 1));
    h.key_press_modifiers(CTRL, Key::Z);
    steps(&mut h, 3);
    assert_eq!((at(&h, 1290.0).len(), h.state().viewer.roto.shape), (2, Some(1)), "back, and the one edited");

    // A point moved here is a key here.
    press(&mut h, "Subject");
    let from = screen(&h, between[0].points[0].at);
    drag(&mut h, from, from + egui::vec2(-20.0, 0.0));
    assert_eq!(value(&h, id).keys().len(), 3);
    assert_eq!((&at(&h, 1270.0)[0].points, &at(&h, 1290.0)[0].points), (&a[0].points, &b[0].points));
}

#[test]
fn keys_that_hold_different_shapes_are_left_alone() {
    let Some((mut h, id)) = shot("Studio", [1700.0, 950.0]) else { return };
    let one = json!({"points": [[0, 0], [100, 0], [100, 100]]});
    ok(&mut h, json!({"cmd": "key.set", "node": id, "param": "shapes", "frame": 1270, "value": [one]}));
    let more = h
        .state_mut()
        .send(json!({"cmd": "key.set", "node": id, "param": "shapes", "frame": 1290, "value": [one, one]}));
    if more.is_none() {
        // The command layer refuses such keys itself.
        return;
    }
    steps(&mut h, 3);
    let (was, n) = (value(&h, id), undos(&h));
    press(&mut h, "Add shape");
    outline(&mut h, &RIGHT);
    h.key_press(Key::Enter);
    steps(&mut h, 3);
    assert_eq!((value(&h, id), undos(&h)), (was, n), "refused whole");
    assert_eq!(h.state().viewer.roto.draft.len(), 4, "and what was drawn is still there");
}

#[test]
fn a_shape_is_renamed_and_set_in_the_list() {
    let Some((mut h, id)) = shot("Studio", [1700.0, 950.0]) else { return };
    two(&mut h);
    let row = h.get_by_role_and_label(Role::Button, "Shape2").rect().center();
    double_click(&mut h, row);
    h.get_by_role_and_label(Role::TextInput, "Name of Shape2").type_text("Right hand");
    h.step();
    h.key_press(Key::Enter);
    steps(&mut h, 3);
    assert_eq!(named(&h, id), ["Shape1", "Right hand"]);
    common::type_into(&mut h, "Feather", "12");
    common::type_into(&mut h, "Opacity", "0.5");
    let s = shapes(&h, id);
    assert_eq!((s[0].feather, s[1].feather, s[0].opacity, s[1].opacity), (0.0, 12.0, 1.0, 0.5));
    let n = undos(&h);
    common::type_into(&mut h, "Opacity", "7");
    assert_eq!((undos(&h), shapes(&h, id)[1].opacity), (n, 0.5), "past its range");
    assert!(h.query_by_label_contains("Takes a number from 0 to 1").is_some());
    h.key_press(Key::Escape);
    steps(&mut h, 2);

    // The strip has the same settings, when Properties is away.
    h.state_mut().show_pane(Pane::History);
    steps(&mut h, 3);
    press(&mut h, "Shape settings");
    h.get_by_role_and_label(Role::CheckBox, "Invert shape").click();
    steps(&mut h, 2);
    assert_eq!(shapes(&h, id).iter().map(|s| s.invert).collect::<Vec<_>>(), [false, true]);
}

#[test]
fn a_long_list_shows_the_shape_just_drawn() {
    let Some((mut h, id)) = shot("Studio", [1700.0, 950.0]) else { return };
    for i in 0..8 {
        if i > 0 {
            press(&mut h, "Add shape");
        }
        let x = 20.0 + 75.0 * f64::from(i);
        outline(&mut h, &[[x, 100.0], [x + 50.0, 100.0], [x + 50.0, 250.0]]);
        h.key_press(Key::Enter);
        steps(&mut h, 4);
        assert_eq!((shapes(&h, id).len(), h.state().viewer.roto.shape), (i as usize + 1, Some(i as usize)));
    }
    steps(&mut h, 6);
    let row = h.get_by_role_and_label(Role::Button, "Shape8").rect();
    let under = h.get_by_role_and_label(Role::Button, "Delete Shape8").rect();
    assert!(row.bottom() < under.top(), "scrolled to: {row:?} {under:?}");
    shoot(&mut h, "roto-eight-shapes");
    // An earlier one moved leaves the rest.
    let was = shapes(&h, id);
    let row = h.get_by_role_and_label(Role::Button, "Shape7").rect().center();
    h.hover_at(row);
    h.step();
    press(&mut h, "Shape7");
    let from = screen(&h, was[6].points[0].at);
    drag(&mut h, from, from + egui::vec2(0.0, -20.0));
    let now = shapes(&h, id);
    assert!(now[6] != was[6] && now[7] == was[7] && now[..6] == was[..6]);
}

#[test]
fn a_pinned_list_never_edits_the_roto_that_is_selected() {
    let Some((mut h, id)) = shot("Studio", [1700.0, 950.0]) else { return };
    two(&mut h);
    ok(&mut h, json!({"cmd": "node.add", "type": "protostar.roto@1", "name": "Roto2", "pos": [780, 0]}));
    let other = node_id(&h, "Roto2");
    h.state_mut().props.pinned = Some(id);
    h.state_mut().selection = vec![other];
    steps(&mut h, 4);
    h.get_by_label_contains("Roto1's shapes aren't in the viewer");
    h.get_by_role_and_label(Role::CheckBox, "Enable Shape1").click();
    steps(&mut h, 3);
    assert_eq!((shapes(&h, id)[0].enabled, shapes(&h, other).len()), (false, 0));
    // What is drawn goes to the one selected.
    outline(&mut h, &LEFT);
    h.key_press(Key::Enter);
    steps(&mut h, 3);
    assert_eq!((shapes(&h, id).len(), shapes(&h, other).len()), (2, 1));
    press(&mut h, "Edit Roto1 in the viewer");
    assert_eq!(h.state().selected(), Some(id));
    assert!(has(&h, Role::Button, "Add shape"));
}

// ---- Invert Alpha -----------------------------------------------------------

#[test]
fn the_combined_matte_is_inverted_from_properties() {
    let Some((mut h, id)) = shot("Studio", [1700.0, 950.0]) else { return };
    two(&mut h);
    h.get_by_label("Matte is not connected");
    let (shapes_were, n) = (value(&h, id), undos(&h));
    press(&mut h, "Add Invert Alpha to the matte");
    let inv = node_id(&h, "InvertAlpha1");
    assert_eq!(wire(&h, inv, "in"), Some(matte(id)));
    assert_eq!((undos(&h), h.state().selected()), (n + 1, Some(id)), "the Roto is still being edited");
    let merge = node_id(&h, "Merge1");
    assert_eq!(h.state().session().comp().viewer.slots["1"], merge, "and the viewer is as it was");
    assert_eq!(wire(&h, merge, "mask"), None, "no mask is guessed");
    assert_eq!(value(&h, id), shapes_were);
    h.get_by_label("Connect InvertAlpha1.out to a mask input.");
    settle(&mut h);
    shoot(&mut h, "roto-invert-added");

    press(&mut h, "Show InvertAlpha1 in the viewer");
    let (hole, out) = (seen(&mut h, [160.0, 180.0]), seen(&mut h, [320.0, 180.0]));
    assert!(hole[0] < 5 && seen(&mut h, [480.0, 180.0])[0] < 5 && out[0] > 250, "{hole:?} {out:?}");
    shoot(&mut h, "roto-inverse-matte");

    // Wired into the Merge, the Blue is kept in both holes.
    ok(&mut h, json!({"cmd": "viewer.set_slot", "slot": "1", "node": merge}));
    let all = seen(&mut h, [160.0, 180.0]);
    assert!(all[0] > all[2], "orange everywhere: {all:?}");
    ok(&mut h, json!({"cmd": "node.connect", "node": merge, "input": "mask", "source": inv}));
    for x in [160.0, 480.0] {
        let c = seen(&mut h, [x, 180.0]);
        assert!(c[2] > c[0], "protected at {x}: {c:?}");
    }
    let out = seen(&mut h, [320.0, 180.0]);
    assert!(out[0] > out[2], "{out:?}");
    shoot(&mut h, "roto-merge-protected");
    ok(&mut h, json!({"cmd": "node.disconnect", "node": merge, "input": "mask"}));
    let again = seen(&mut h, [160.0, 180.0]);
    assert!(again[0] > again[2]);
}

#[test]
fn only_the_wire_that_is_chosen_takes_the_inverse() {
    let Some((mut h, id)) = shot("Studio", [1700.0, 950.0]) else { return };
    two(&mut h);
    let merge = node_id(&h, "Merge1");
    ok(&mut h, json!({"cmd": "node.add", "type": "protostar.grade@1", "name": "Warm", "pos": [780, 240]}));
    let warm = node_id(&h, "Warm");
    for to in [merge, warm] {
        ok(&mut h, json!({"cmd": "node.connect", "node": to, "input": "mask", "source": id, "port": "matte"}));
    }
    let graph = h.state().session().comp().graph.clone();
    // Closed with nothing picked, nothing changed.
    press(&mut h, "Add Invert Alpha to the matte");
    assert!(has(&h, Role::Button, "Into Warm.mask") && has(&h, Role::Button, "New branch"));
    shoot(&mut h, "roto-invert-where");
    h.key_press(Key::Escape);
    steps(&mut h, 2);
    assert_eq!(h.state().session().comp().graph, graph);

    press(&mut h, "Add Invert Alpha to the matte");
    press(&mut h, "Into Merge1.mask");
    let inv = node_id(&h, "InvertAlpha1");
    assert_eq!(wire(&h, merge, "mask"), Some(Source::out(inv)));
    assert_eq!((wire(&h, warm, "mask"), wire(&h, inv, "in")), (Some(matte(id)), Some(matte(id))));
    let y = |h: &Win, id: Id| h.state().session().comp().node(id).unwrap().pos[1];
    assert!(y(&h, inv) < y(&h, merge));
    h.key_press_modifiers(CTRL, Key::Z);
    steps(&mut h, 3);
    assert_eq!(h.state().session().comp().graph, graph, "one undo puts the wires and places back");

    press(&mut h, "Add Invert Alpha to the matte");
    press(&mut h, "New branch");
    assert_eq!((wire(&h, merge, "mask"), wire(&h, warm, "mask")), (Some(matte(id)), Some(matte(id))));
    ok(&mut h, json!({"cmd": "undo"}));

    // Through a Dot it is the Dot's wire that is offered, never what is past it.
    ok(&mut h, json!({"cmd": "node.disconnect", "node": warm, "input": "mask"}));
    ok(&mut h, json!({"cmd": "node.add", "type": "protostar.dot@1", "name": "Joint", "pos": [560, 180]}));
    let joint = node_id(&h, "Joint");
    ok(&mut h, json!({"cmd": "node.connect", "node": joint, "input": "in", "source": id, "port": "matte"}));
    ok(&mut h, json!({"cmd": "node.connect", "node": warm, "input": "mask", "source": joint}));
    h.get_by_label("It goes to Merge1.mask, Warm.mask.");
    press(&mut h, "Add Invert Alpha to the matte");
    assert!(!has(&h, Role::Button, "Into Warm.mask"));
    press(&mut h, "Into Joint.in");
    let inv = node_id(&h, "InvertAlpha1");
    assert_eq!((wire(&h, joint, "in"), wire(&h, merge, "mask")), (Some(Source::out(inv)), Some(matte(id))));
}

#[test]
fn it_stands_alone_and_is_told_apart_in_the_graph() {
    let Some((mut h, _)) = shot("Studio", [1700.0, 950.0]) else { return };
    let roto = node_id(&h, "Roto1");
    ok(&mut h, json!({"cmd": "node.remove", "nodes": [roto]}));
    h.state_mut().selection.clear();
    let search = |h: &mut Win| {
        let g = h.state().graph.rect.unwrap();
        h.hover_at(g.right_bottom() - egui::vec2(30.0, 30.0));
        h.step();
        h.key_press(Key::Tab);
        steps(h, 2);
        h.get_by_role_and_label(Role::TextInput, "Search").type_text("invert");
        h.step();
        h.key_press(Key::Enter);
        steps(h, 3);
    };
    search(&mut h);
    let inv = node_id(&h, "InvertAlpha1");
    assert_eq!((wire(&h, inv, "in"), h.state().selected()), (None, Some(inv)));
    h.get_by_label("Connect a matte to invert its alpha.");

    // A matte split: one Grade takes it, another its inverse.
    ok(&mut h, json!({"cmd": "node.remove", "nodes": [inv]}));
    let nodes = json!([
        {"name": "Keyer1", "type": "keyer", "pos": [520, 0], "inputs": {"in": "Orange"}},
        {"name": "OutsideSubject", "type": "invert-alpha", "pos": [640, 130], "inputs": {"in": "Keyer1:matte"}},
        {"name": "GradeSubject", "type": "grade", "pos": [420, 260], "inputs": {"in": "Blue", "mask": "Keyer1:matte"}},
        {"name": "GradeBackground", "type": "grade", "pos": [680, 260],
            "inputs": {"in": "Blue", "mask": "OutsideSubject"}}
    ]);
    ok(&mut h, json!({"cmd": "graph.build", "nodes": nodes}));
    h.state_mut().show_pane(Pane::History);
    h.state_mut().graph.frame(Vec::new());
    steps(&mut h, 4);
    let card = h.get_by_role_and_label(Role::Button, "OutsideSubject, Invert Alpha");
    assert_eq!(card.accesskit_node().value().as_deref(), Some("Invert Alpha"));
    shoot(&mut h, "invert-alpha-branch");
    let inv = node_id(&h, "OutsideSubject");
    ok(&mut h, json!({"cmd": "node.set_disabled", "nodes": [inv], "disabled": true}));
    assert!(has(&h, Role::Button, "OutsideSubject, Invert Alpha, off"));
    ok(&mut h, json!({"cmd": "node.set_disabled", "nodes": [inv], "disabled": false}));

    // Saved and opened, it is all there.
    let path = temp("roto-save").join("invert_v001.comp");
    ok(&mut h, json!({"cmd": "session.save_as", "path": common::slash(&path)}));
    let graph = h.state().session().comp().graph.clone();
    let Some(h) = started(Options { comp: Some(path), ..Options::default() }, [1700.0, 950.0]) else { return };
    assert_eq!(h.state().session().comp().graph, graph);
    assert!(h.state().session().comp().node(inv).unwrap().ty.is("protostar.invert-alpha"));

    // Added after a node with a matte, it takes that, on a branch.
    let mut h = h;
    let keyer = node_id(&h, "Keyer1");
    h.state_mut().selection = vec![keyer];
    steps(&mut h, 2);
    search(&mut h);
    let new = h.state().selected().unwrap();
    assert_eq!(wire(&h, new, "in"), Some(matte(keyer)));
    assert_eq!(wire(&h, node_id(&h, "GradeSubject"), "mask"), Some(matte(keyer)), "no other wire changed");
}

// ---- Cards ------------------------------------------------------------------

#[test]
fn a_card_opens_only_to_settings() {
    let Some((mut h, id)) = shot("Studio", [1700.0, 950.0]) else { return };
    ok(
        &mut h,
        json!({"cmd": "graph.build", "nodes": [
            {"name": "Warm", "type": "grade", "pos": [0, 240]},
            {"name": "InsideOut", "type": "invert-alpha", "pos": [520, 240]},
            {"name": "Glow1", "type": "glow", "pos": [780, 0]}]}),
    );
    h.state_mut().graph.frame(Vec::new());
    steps(&mut h, 4);
    for (name, opens) in [("Warm", true), ("Glow1", true), ("Roto1", false), ("InsideOut", false)] {
        let card = if name == "InsideOut" { "InsideOut, Invert Alpha" } else { name };
        let r = card_at(&h, card);
        // Where the arrow is, or was.
        h.hover_at(Pos2::new(r.right() - 12.0, r.top() + 18.0));
        steps(&mut h, 2);
        assert_eq!(h.query_by_label(&format!("Open {name}'s card")).is_some(), opens, "{name}");
    }
    shoot(&mut h, "roto-compact-card");
    // Kept open by an older session, it is shut.
    let inside = node_id(&h, "InsideOut");
    h.state_mut().graph.open.extend([id, inside]);
    let tall = |h: &Win| card_at(h, "Roto1").height();
    steps(&mut h, 3);
    let was = tall(&h);
    assert!(h.state().graph.open.is_empty());
    let at = card_at(&h, "Roto1").center();
    double_click(&mut h, at);
    assert!(h.state().graph.open.is_empty() && (tall(&h) - was).abs() < 0.5);
    assert_eq!(h.state().selected(), Some(id));
    // One with settings still opens so.
    let at = card_at(&h, "Warm").center();
    double_click(&mut h, at);
    let warm = node_id(&h, "Warm");
    assert!(h.state().graph.open.contains(&warm));
}

// ---- Workspaces -------------------------------------------------------------

#[test]
fn adding_a_shape_is_at_hand_in_every_workspace() {
    for layout in ["Flow", "Focus", "Motion"] {
        for (size, scale) in [([1366.0, 768.0], 1.0), ([1920.0, 1080.0], 1.0), ([1920.0, 1080.0], 2.0)] {
            let Some((mut h, id)) = shot(layout, size) else { return };
            h.set_pixels_per_point(scale);
            settle(&mut h);
            steps(&mut h, 3);
            let tag = format!("{layout}-{}{}", size[0], if scale > 1.0 { "-200" } else { "" }).to_lowercase();
            outline(&mut h, &LEFT);
            shoot(&mut h, &format!("roto-{tag}-draft"));
            press(&mut h, "Finish shape");
            press(&mut h, "Add shape");
            press(&mut h, "Cancel");
            press(&mut h, "Add shape");
            outline(&mut h, &RIGHT);
            h.key_press(Key::Enter);
            steps(&mut h, 3);
            assert_eq!(shapes(&h, id).len(), 2, "{tag}");
            settle(&mut h);
            shoot(&mut h, &format!("roto-{tag}"));
            let add = "Add Invert Alpha to the matte";
            let visible = |h: &Win| {
                let rect = h.get_by_role_and_label(Role::Button, add).rect();
                assert!(h.ctx.content_rect().contains_rect(rect), "{tag} {rect:?}");
            };
            visible(&h);
            let mut many = shapes(&h, id);
            many.resize(8, many[0].clone());
            for (i, shape) in many.iter_mut().enumerate() {
                shape.name = Some(format!("Test{i}"));
            }
            ok(
                &mut h,
                json!({"cmd":"param.set","node":id,"param":"shapes","frame":1278,"value":many.iter().map(Shape::to_plain).collect::<Vec<_>>()}),
            );
            steps(&mut h, 3);
            visible(&h);
            press(&mut h, add);
            assert!(
                h.state().session().comp().graph.nodes.values().any(|n| n.ty.is("protostar.invert-alpha")),
                "{tag}"
            );
        }
    }
}
