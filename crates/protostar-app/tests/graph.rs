// SPDX-License-Identifier: MIT OR Apache-2.0
//! The graph view, Properties, History and change sets (ui-design.md),
//! driven off screen by clicks, drags, typing and keys.

mod common;

use common::{app, click_card, connect, drag, node_id, pane_tab, settle, shoot, shot1, steps, temp, type_into};
use egui::accesskit::Role;
use egui::{Key, Modifiers, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use protostar_app::layout::Pane;
use protostar_app::{App, Options};
use protostar_graph::{Id, Level, Plain, UpdateMode};
use serde_json::{Value as Json, json};

const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };

type Win = Harness<'static, App>;

/// Shot 1's comp with both panels open, nothing in the viewer.
fn on_shot1(name: &str) -> Option<Win> {
    let dir = temp(name);
    let mut h = app(Options { comp: Some(shot1(&dir)), ..Options::default() }, [2900.0, 1100.0])?;
    h.state_mut().show_pane(Pane::Properties);
    h.key_press_modifiers(Modifiers::SHIFT, Key::F);
    steps(&mut h, 3);
    h.key_press_modifiers(Modifiers::SHIFT, Key::F);
    steps(&mut h, 3);
    h.state_mut().sent.clear();
    Some(h)
}

fn undo_steps(h: &Win) -> usize {
    h.state().session().log().0.len()
}

fn document(h: &Win) -> Json {
    h.state().session().comp().document()
}

fn value(h: &Win, node: Id, param: &str) -> Plain {
    h.state().session().comp().node(node).unwrap().params[param].at(h.state().frame).unwrap()
}

fn centre(h: &Win, label: &str) -> egui::Pos2 {
    h.get_by_label(label).rect().center()
}

/// The commands sent since the last look, without their arguments.
fn sent(h: &mut Win) -> Vec<String> {
    h.state_mut().sent.drain(..).map(|c| c["cmd"].as_str().unwrap().to_owned()).collect()
}

#[test]
fn nukes_node_keys_work_over_the_graph() {
    let Some(mut h) = app(Options::default(), [1600.0, 900.0]) else { return };
    steps(&mut h, 2);
    let view = h.state().graph.rect.unwrap();
    let kinds = |h: &Win| {
        let comp = h.state().session().comp();
        let mut v: Vec<String> = comp.graph.nodes.values().map(|n| n.ty.id.clone()).collect();
        v.sort();
        v
    };
    // Over the graph, G adds a Grade, then M a Merge after it, into B.
    h.hover_at(view.center());
    steps(&mut h, 2);
    h.key_press(Key::G);
    settle(&mut h);
    h.key_press(Key::M);
    settle(&mut h);
    assert_eq!(kinds(&h), ["protostar.grade", "protostar.merge"]);
    let (grade, merge) = (node_id(&h, "Grade1"), node_id(&h, "Merge1"));
    let input = |h: &Win, i: &str| {
        h.state().session().comp().node(merge).unwrap().inputs.get(i).cloned().flatten().map(|s| s.node)
    };
    assert_eq!((input(&h, "b"), input(&h, "a")), (Some(grade), None));
    // Shift+X swaps A and B, as one undo step.
    let n = undo_steps(&h);
    h.key_press_modifiers(Modifiers::SHIFT, Key::X);
    steps(&mut h, 2);
    assert_eq!((input(&h, "b"), input(&h, "a")), (None, Some(grade)));
    assert_eq!(undo_steps(&h), n + 1);
    shoot(&mut h, "keys-swapped");
    // Over the viewer, B shows blue and adds nothing.
    h.hover_at(egui::pos2(view.center().x, 200.0));
    steps(&mut h, 2);
    h.key_press(Key::B);
    steps(&mut h, 2);
    assert_eq!(kinds(&h).len(), 2);
    // Back over the graph, R opens the footage picker for a new Read.
    h.hover_at(view.center());
    steps(&mut h, 2);
    h.key_press(Key::R);
    steps(&mut h, 3);
    assert!(h.state().picking.is_some(), "R asks for footage");
    h.key_press(Key::Escape);
    steps(&mut h, 3);
    // The Node menu shows the keys.
    h.get_by_role_and_label(Role::Button, "Node").click();
    steps(&mut h, 2);
    let filter =
        h.get_all_by_role_and_label(Role::Button, "Filter").min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()));
    filter.unwrap().hover();
    steps(&mut h, 3);
    shoot(&mut h, "keys-in-the-menu");
}

#[test]
fn wires_run_down_with_dots_for_joints_as_in_nuke() {
    let Some(mut h) = app(Options::default(), [1600.0, 1300.0]) else { return };
    steps(&mut h, 2);
    let view = h.state().graph.rect.unwrap();
    h.hover_at(view.center());
    steps(&mut h, 2);
    h.key_press(Key::G);
    settle(&mut h);
    h.key_press(Key::M);
    settle(&mut h);
    let (grade, merge) = (node_id(&h, "Grade1"), node_id(&h, "Merge1"));
    let pos = |h: &Win, id: Id| h.state().session().comp().node(id).unwrap().pos;
    let source = |h: &Win, id: Id, i: &str| {
        h.state().session().comp().node(id).unwrap().inputs.get(i).cloned().flatten().map(|s| s.node)
    };
    // The Merge goes below the Grade, B straight down from it.
    assert!(pos(&h, merge)[1] > pos(&h, grade)[1], "{:?} {:?}", pos(&h, merge), pos(&h, grade));
    let [a, b] = h.state().graph.wire(merge, "b").expect("the wire into B");
    assert!((a.x - b.x).abs() < 1.0 && b.y > a.y, "straight down: {a:?} to {b:?}");
    shoot(&mut h, "wires-down");

    // A node added after the Grade goes into its wire, as in Nuke: the
    // Merge moves down to make room, all in one undo step.
    let merge_y = pos(&h, merge)[1];
    let undo = undo_steps(&h);
    click_card(&mut h, "Grade1");
    h.hover_at(view.center());
    steps(&mut h, 2);
    h.key_press(Key::B);
    settle(&mut h);
    let blur = node_id(&h, "Blur1");
    assert_eq!((source(&h, merge, "b"), source(&h, blur, "in")), (Some(blur), Some(grade)), "into the wire");
    assert!(pos(&h, merge)[1] > merge_y, "the Merge made room");
    assert_eq!(undo_steps(&h), undo + 1);
    h.key_press_modifiers(CTRL, Key::Z);
    settle(&mut h);
    assert_eq!(source(&h, merge, "b"), Some(grade));
    assert_eq!(pos(&h, merge)[1], merge_y);

    // . puts a Dot after the Grade, between it and the Merge.
    click_card(&mut h, "Grade1");
    h.hover_at(view.center());
    steps(&mut h, 2);
    h.key_press(Key::Period);
    settle(&mut h);
    let dot = node_id(&h, "Dot1");
    assert_eq!((source(&h, merge, "b"), source(&h, dot, "in")), (Some(dot), Some(grade)));
    shoot(&mut h, "dot-after");
    // Delete takes it out and joins the wire up again.
    h.key_press(Key::Delete);
    settle(&mut h);
    assert_eq!(source(&h, merge, "b"), Some(grade));

    // Ctrl and a click on the wire puts a Dot there.
    let [a, b] = h.state().graph.wire(merge, "b").unwrap();
    let mid = a + (b - a) / 2.0;
    h.hover_at(mid);
    h.step();
    h.event(egui::Event::ModifiersChanged(CTRL));
    h.step();
    shoot(&mut h, "ctrl-diamonds");
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: mid,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: CTRL,
        });
        h.step();
    }
    h.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    settle(&mut h);
    let dot = node_id(&h, "Dot1");
    assert_eq!((source(&h, merge, "b"), source(&h, dot, "in")), (Some(dot), Some(grade)), "a Dot in the wire");
    let n = undo_steps(&h);
    assert!(n > 0);

    // A wire taken near its arrow and let go over nothing comes off.
    let [a, b] = h.state().graph.wire(merge, "b").unwrap();
    let near_arrow = b + (a - b).normalized() * 16.0;
    drag(&mut h, near_arrow, near_arrow + vec2(260.0, 0.0));
    assert_eq!(source(&h, merge, "b"), None, "taken off");
    h.key_press_modifiers(CTRL, Key::Z);
    settle(&mut h);
    assert_eq!(source(&h, merge, "b"), Some(dot), "Ctrl+Z puts it back");

    // A Merge dragged a little out of line snaps back under its Dot.
    let before = pos(&h, merge);
    let at = h.get_by_role_and_label(Role::Button, "Merge1").rect().center();
    drag(&mut h, at, at + vec2(5.0, 40.0));
    let after = pos(&h, merge);
    assert!((after[0] - before[0]).abs() < 0.5 && after[1] > before[1], "{before:?} to {after:?}");

    // A node with no wires dropped on a wire goes into it.
    h.key_press(Key::Escape);
    h.state_mut().selection.clear();
    h.hover_at(view.left_top() + vec2(120.0, 120.0));
    steps(&mut h, 2);
    h.key_press(Key::B);
    settle(&mut h);
    let blur = node_id(&h, "Blur1");
    assert_eq!(source(&h, blur, "in"), None);
    let [a, b] = h.state().graph.wire(merge, "b").unwrap();
    let at = h.get_by_role_and_label(Role::Button, "Blur1").rect().center();
    drag(&mut h, at, a + (b - a) / 2.0);
    assert_eq!((source(&h, merge, "b"), source(&h, blur, "in")), (Some(blur), Some(dot)), "put into the wire");
    shoot(&mut h, "dropped-into-a-wire");

    // Pictures off: the cards are smaller and none are kept or rendered.
    let tall = h.get_by_role_and_label(Role::Button, "Grade1").rect().height();
    h.get_by_label("Pictures").click();
    settle(&mut h);
    assert!(!h.state().layout.thumbnails);
    let short = h.get_by_role_and_label(Role::Button, "Grade1").rect().height();
    assert!(short < tall - 40.0, "{tall} to {short}");
    shoot(&mut h, "pictures-off");
    h.get_by_label("Pictures").click();
    settle(&mut h);
    assert!(h.state().layout.thumbnails);
}

#[test]
fn wires_connect_move_and_come_off() {
    let Some(mut h) = on_shot1("wires") else { return };
    let (garbage, bg) = (node_id(&h, "Garbage"), node_id(&h, "Background"));
    let input = |h: &Win| h.state().session().comp().node(garbage).unwrap().inputs.get("in").cloned().flatten();
    connect(&mut h, "Background.out", "Garbage.in");
    assert_eq!(input(&h).unwrap().node, bg, "an output to an input already connected takes its place");
    assert_eq!(sent(&mut h), ["node.connect"]);
    // Pulled off its input and let go over nothing.
    let from = centre(&h, "Garbage.in");
    drag(&mut h, from, from + vec2(-30.0, 260.0));
    assert!(input(&h).is_none(), "disconnected");
    assert_eq!(sent(&mut h), ["node.disconnect"]);
    // From the input back to an output, dropped on the card.
    let plate = h.get_by_role_and_label(Role::Button, "Plate").rect().center();
    let from = centre(&h, "Garbage.in");
    drag(&mut h, from, plate);
    assert_eq!(input(&h).unwrap().node, node_id(&h, "Plate"));
    // Moving a wire from one input to another is one undo step.
    let before = (undo_steps(&h), document(&h));
    connect(&mut h, "GreenScreenKey.plate", "GreenScreenKey.background");
    let group = node_id(&h, "GreenScreenKey");
    let n = h.state().session().comp().node(group).unwrap().clone();
    assert!(n.inputs["plate"].is_none() && n.inputs["background"].as_ref().unwrap().node == node_id(&h, "Plate"));
    assert_eq!(undo_steps(&h), before.0 + 1);
    h.key_press_modifiers(CTRL, Key::Z);
    h.step();
    assert_eq!(document(&h), before.1);
}

#[test]
fn a_refused_wire_says_why_where_it_was_dropped() {
    let Some(mut h) = on_shot1("refused-wire") else { return };
    let before = document(&h);
    // The garbage matte feeds the group: its result back in is a loop.
    connect(&mut h, "GreenScreenKey.out", "Garbage.in");
    assert_eq!(document(&h), before);
    assert_eq!(h.query_all_by_label_contains("loop").count(), 1, "the reason is on screen");
    assert!(h.state().toasts.is_empty(), "beside the wire, not under the header");
    shoot(&mut h, "refused-wire");
}

#[test]
fn a_move_is_one_command_and_renders_nothing() {
    let Some(mut h) = on_shot1("move") else { return };
    click_card(&mut h, "Plate");
    h.key_press(Key::Num1);
    settle(&mut h);
    h.state_mut().send(json!({"cmd": "viewer.set_update", "mode": "manual"}));
    assert_eq!(h.state().session().comp().viewer.update, UpdateMode::Manual);
    h.get_by_role_and_label(Role::Button, "Background").click_modifiers(Modifiers::SHIFT);
    steps(&mut h, 2);
    sent(&mut h);
    let ids = [node_id(&h, "Plate"), node_id(&h, "Background")];
    let at = |h: &Win| ids.map(|id| h.state().session().comp().node(id).unwrap().pos);
    let (before, from) = (at(&h), h.get_by_role_and_label(Role::Button, "Plate").rect().center());
    drag(&mut h, from, from + vec2(60.0, -35.0));
    assert_eq!(sent(&mut h), ["node.move"], "one command, when it ends");
    let after = at(&h);
    let z = f64::from(h.state().graph.zoom());
    for (a, b) in before.iter().zip(after) {
        assert!((b[0] - a[0] - 60.0 / z).abs() < 1.5 && (b[1] - a[1] + 35.0 / z).abs() < 1.5, "{a:?} to {b:?}");
    }
    assert!(!h.state().viewer.waiting(h.state().session().comp()), "a move leaves the picture as it was");
    // Esc during a drag puts it back.
    let from = h.get_by_role_and_label(Role::Button, "Plate").rect().center();
    h.hover_at(from);
    h.drag_at(from);
    h.step();
    h.hover_at(from + vec2(50.0, 50.0));
    h.step();
    assert!(h.state().graph.dragging());
    h.key_press(Key::Escape);
    h.step();
    h.drop_at(from + vec2(50.0, 50.0));
    h.step();
    assert_eq!(at(&h), after);
    assert!(sent(&mut h).is_empty());
}

#[test]
fn a_box_selects_and_delete_joins_the_wires() {
    let Some(mut h) = on_shot1("box") else { return };
    let view = h.state().graph.rect.unwrap();
    drag(&mut h, view.min + vec2(20.0, 60.0), view.max - vec2(20.0, 60.0));
    assert_eq!(h.state().selection.len(), 4, "every card");
    h.hover_at(view.min + vec2(20.0, 60.0));
    h.step();
    let empty = view.min + vec2(20.0, 60.0);
    h.drag_at(empty);
    h.step();
    h.drop_at(empty);
    steps(&mut h, 2);
    assert!(h.state().selection.is_empty(), "a click on nothing deselects");
    click_card(&mut h, "Garbage");
    h.key_press(Key::Delete);
    h.step();
    let comp = h.state().session().comp();
    assert!(comp.find_by_name(Level::Root, "Garbage").is_none());
    assert!(h.state().selection.is_empty(), "what is gone isn't selected");
}

#[test]
fn groups_open_with_their_stages_and_close() {
    let Some(mut h) = on_shot1("groups") else { return };
    let group = node_id(&h, "GreenScreenKey");
    click_card(&mut h, "GreenScreenKey");
    h.key_press(Key::Enter);
    steps(&mut h, 3);
    assert_eq!(h.state().graph.level(), Level::In(group));
    assert!(h.state().selection.is_empty());
    h.get_by_role_and_label(Role::Button, "LightWrap");
    shoot(&mut h, "stages");
    // Esc in a field only leaves the field.
    click_card(&mut h, "LightWrap");
    h.get_by_role_and_label(Role::Button, "Intensity").click();
    steps(&mut h, 3);
    h.key_press(Key::Escape);
    steps(&mut h, 2);
    assert_eq!(h.state().graph.level(), Level::In(group), "Esc was the field's");
    h.key_press(Key::Escape);
    steps(&mut h, 2);
    assert_eq!(h.state().graph.level(), Level::Root);
    assert_eq!(h.state().selected(), Some(group));
    // Undoing the recipe while inside its group comes back out.
    h.key_press(Key::Enter);
    steps(&mut h, 2);
    h.state_mut().send(json!({"cmd": "node.remove", "nodes": [group]}));
    steps(&mut h, 2);
    assert_eq!(h.state().graph.level(), Level::Root);
}

#[test]
fn group_navigation_returns_to_the_parent_an_ancestor_or_the_main_graph() {
    let Some(mut h) = app(Options::default(), [1650.0, 900.0]) else { return };
    h.state_mut().use_layout("Flow");
    h.state_mut().send(json!({"cmd":"graph.build","nodes":[{"name":"Title","type":"text"}]})).unwrap();
    for (node, group) in [("Title", "Sparks"), ("Sparks", "Weapons"), ("Weapons", "Fighters")] {
        h.state_mut().send(json!({"cmd":"group.create","nodes":[node],"name":group})).unwrap();
    }
    steps(&mut h, 3);
    let (fighters, weapons, sparks) = (node_id(&h, "Fighters"), node_id(&h, "Weapons"), node_id(&h, "Sparks"));
    let (before, history) = (document(&h), undo_steps(&h));
    let root_view = h.state().graph.rect.unwrap();
    h.state_mut().graph.zoom_to(0.75);
    let enter = |h: &mut Win, id| {
        h.state_mut().selection = vec![id];
        h.key_press(Key::Enter);
        steps(h, 3);
        assert_eq!(h.state().graph.level(), Level::In(id));
    };
    let click = |h: &mut Win, label: &str| {
        h.get_by_role_and_label(Role::Button, label).click();
        steps(h, 3);
    };
    assert!(h.query_by_role_and_label(Role::Button, "Up one level").is_none());
    enter(&mut h, fighters);
    enter(&mut h, weapons);
    enter(&mut h, sparks);
    let up = h.get_by_role_and_label(Role::Button, "Up one level").rect();
    assert!(up.bottom() <= h.state().graph.rect.unwrap().top());
    shoot(&mut h, "group-path");
    click(&mut h, "Up one level");
    assert_eq!(h.state().graph.level(), Level::In(weapons));
    assert_eq!(h.state().selected(), Some(sparks));
    enter(&mut h, sparks);
    click(&mut h, "Fighters");
    assert_eq!(h.state().graph.level(), Level::In(fighters));
    assert_eq!(h.state().selected(), Some(weapons));
    enter(&mut h, weapons);
    click(&mut h, "Main graph");
    assert_eq!(h.state().graph.level(), Level::Root);
    assert_eq!(h.state().selected(), Some(fighters));
    assert_eq!(h.state().graph.rect.unwrap(), root_view);
    assert_eq!(h.state().graph.zoom(), 0.75);
    assert!(h.query_by_role_and_label(Role::Button, "Main graph").is_none());

    // The same ancestors remain reachable when the panel shrinks.
    enter(&mut h, fighters);
    enter(&mut h, weapons);
    enter(&mut h, sparks);
    h.set_size(vec2(870.0, 700.0));
    steps(&mut h, 4);
    shoot(&mut h, "group-path-narrow");
    click(&mut h, "Graph levels");
    click(&mut h, "Fighters");
    assert_eq!(h.state().graph.level(), Level::In(fighters));
    click(&mut h, "Up one level");
    assert_eq!(h.state().graph.level(), Level::Root);
    enter(&mut h, fighters);
    h.state_mut().use_layout("Motion");
    steps(&mut h, 4);
    shoot(&mut h, "group-path-compact");
    click(&mut h, "Graph levels");
    click(&mut h, "Main graph");
    assert_eq!(h.state().graph.level(), Level::Root);
    assert_eq!(document(&h), before);
    assert_eq!(undo_steps(&h), history);
}

#[test]
fn edit_a_backdrops_colour_and_label_in_one_menu() {
    let Some(mut h) = on_shot1("backdrop-edit") else { return };
    click_card(&mut h, "Plate");
    h.get_by_role_and_label(Role::Button, "Background").click_modifiers(Modifiers::SHIFT);
    steps(&mut h, 2);
    let before = document(&h);
    h.get_by_role_and_label(Role::Button, "Plate").click_secondary();
    steps(&mut h, 3);
    h.get_by_label_contains("Add a backdrop").click();
    steps(&mut h, 3);
    let b = h.state().session().comp().graph.backdrops.values().next().unwrap();
    let [x, y, w, height] = b.rect;
    for name in ["Plate", "Background"] {
        let [left, top] = h.state().session().comp().node(node_id(&h, name)).unwrap().pos;
        assert!(x < left && left < x + w && y < top && top < y + height);
    }
    h.get_by_label("Backdrop Backdrop").click_secondary();
    steps(&mut h, 3);
    h.get_by_role_and_label(Role::Button, "Purple").click();
    steps(&mut h, 3);
    h.get_by_label("Backdrop label").click();
    steps(&mut h, 3);
    h.key_press_modifiers(CTRL, Key::A);
    steps(&mut h, 2);
    h.get_by_label("Backdrop label").type_text("Sources");
    steps(&mut h, 2);
    h.key_press(Key::Enter);
    steps(&mut h, 3);
    let b = h.state().session().comp().graph.backdrops.values().next().unwrap();
    assert_eq!((&*b.label, &*b.colour), ("Sources", "#665791"));
    assert!(h.query_by_label("Backdrop label").is_none());
    h.get_by_label("Backdrop Sources").click_secondary();
    steps(&mut h, 3);
    h.get_by_label("Remove the backdrop").click();
    steps(&mut h, 3);
    assert_eq!(document(&h), before, "removing the box leaves the nodes and wiring intact");
}

#[test]
fn a_backdrop_carries_its_nodes() {
    let Some(mut h) = on_shot1("backdrop") else { return };
    click_card(&mut h, "Plate");
    h.state_mut().send(json!({"cmd": "comp.set_settings", "fps": 24.0}));
    let ctx = h.ctx.clone();
    h.state_mut().act(protostar_app::keys::Action::AddBackdrop, &ctx);
    steps(&mut h, 2);
    let plate = node_id(&h, "Plate");
    let at = |h: &Win| h.state().session().comp().node(plate).unwrap().pos;
    let (before, n) = (at(&h), undo_steps(&h));
    let title = centre(&h, "Backdrop Backdrop");
    drag(&mut h, title, title + vec2(-40.0, 30.0));
    let after = at(&h);
    let z = f64::from(h.state().graph.zoom());
    let by = [after[0] - before[0], after[1] - before[1]];
    assert!((by[0] + 40.0 / z).abs() < 1.5 && (by[1] - 30.0 / z).abs() < 1.5, "{by:?}");
    assert_eq!(undo_steps(&h), n + 1, "the backdrop and its nodes undo as one");
    shoot(&mut h, "backdrop");
}

#[test]
fn a_typed_value_is_one_command_and_a_refused_one_stays() {
    let Some(mut h) = on_shot1("typed") else { return };
    let group = node_id(&h, "GreenScreenKey");
    let light_wrap = node_id(&h, "LightWrap");
    click_card(&mut h, "GreenScreenKey");
    shoot(&mut h, "properties");
    sent(&mut h);
    type_into(&mut h, "Light wrap", "0.35");
    assert_eq!(sent(&mut h), ["param.set"], "typing sends nothing until it ends");
    assert_eq!(value(&h, light_wrap, "amount"), Plain::Float(0.35), "a knob sets its target");
    // Esc puts the old value back.
    h.get_by_role_and_label(Role::Button, "Light wrap").click();
    steps(&mut h, 3);
    h.get_by_role_and_label(Role::TextInput, "Light wrap").type_text("9");
    h.step();
    h.key_press(Key::Escape);
    steps(&mut h, 2);
    assert!(sent(&mut h).is_empty());
    // Not a number: it stays with the reason under it.
    type_into(&mut h, "Light wrap", "lots");
    assert!(sent(&mut h).is_empty());
    h.get_by_label("Takes a number.");
    shoot(&mut h, "refused-value");
    assert_eq!(h.get_by_role_and_label(Role::TextInput, "Light wrap").value().as_deref(), Some("lots"));
    // The command layer's refusal shows the same way.
    h.state_mut().selection = vec![group];
    h.step();
    type_into(&mut h, "Name", "Background");
    assert_eq!(h.state().session().comp().node(group).unwrap().name, "GreenScreenKey");
    assert!(h.state().toasts.is_empty(), "under its field");
    assert!(h.state().fields.error(&format!("name.{group}")).is_some());
}

#[test]
fn a_dragged_or_stepped_number_undoes_as_one() {
    let Some(mut h) = on_shot1("dragged") else { return };
    let amount = node_id(&h, "LightWrap");
    click_card(&mut h, "GreenScreenKey");
    let (n, was) = (undo_steps(&h), value(&h, amount, "amount"));
    let from = h.get_by_role_and_label(Role::Button, "Light wrap").rect().center();
    drag(&mut h, from, from + vec2(40.0, 0.0));
    steps(&mut h, 2);
    let dragged = value(&h, amount, "amount");
    assert!(dragged.as_f64() > was.as_f64(), "{was:?} to {dragged:?}");
    assert_eq!(undo_steps(&h), n + 1, "many values, one step");
    assert!(!h.state().session().in_transaction());
    // The arrow keys: a run is one step, ended by what comes next.
    h.get_by_role_and_label(Role::Button, "Light wrap").click();
    steps(&mut h, 3);
    for _ in 0..3 {
        h.key_press(Key::ArrowUp);
        h.step();
    }
    assert!(h.state().session().in_transaction());
    assert!(value(&h, amount, "amount").as_f64() > dragged.as_f64());
    h.key_press(Key::Escape);
    steps(&mut h, 2);
    h.key_press_modifiers(CTRL, Key::Z);
    h.step();
    assert_eq!(value(&h, amount, "amount"), dragged, "the run undone whole");
    h.key_press_modifiers(CTRL, Key::Z);
    h.step();
    assert_eq!(value(&h, amount, "amount"), was);
}

#[test]
fn every_kind_of_parameter_has_its_control() {
    let Some(mut h) = on_shot1("kinds") else { return };
    click_card(&mut h, "GreenScreenKey");
    h.key_press(Key::Enter);
    steps(&mut h, 3);
    let despill = node_id(&h, "Despill");
    click_card(&mut h, "Despill");
    // A menu.
    h.get_by_role_and_label(Role::ComboBox, "Spill limit").click();
    steps(&mut h, 2);
    h.get_by_label("The stronger of the other two").click();
    steps(&mut h, 2);
    assert_eq!(value(&h, despill, "limit"), Plain::Str("stronger".into()));
    // A checkbox.
    h.get_by_role_and_label(Role::CheckBox, "Luminance restore").click();
    steps(&mut h, 2);
    assert_eq!(value(&h, despill, "keep_brightness"), Plain::Bool(false));
    // The dot puts the default back.
    h.get_by_label("Reset Luminance restore").click();
    steps(&mut h, 2);
    assert_eq!(value(&h, despill, "keep_brightness"), Plain::Bool(true));
    // The picker: a drag over its plane is one undo step.
    let (n, was) = (undo_steps(&h), value(&h, despill, "screen_colour"));
    h.get_by_label("Screen colour swatch").click();
    steps(&mut h, 3);
    shoot(&mut h, "picker");
    let p = centre(&h, "Saturation and lightness");
    drag(&mut h, p, p + vec2(40.0, 20.0));
    steps(&mut h, 2);
    let now = value(&h, despill, "screen_colour");
    assert_ne!(now, was);
    assert_eq!(undo_steps(&h), n + 1);
    assert_eq!(now.numbers().unwrap()[3], was.numbers().unwrap()[3], "the alpha stays");
}

#[test]
fn the_diamond_and_k_set_keys() {
    let Some(mut h) = on_shot1("keys") else { return };
    let wrap = node_id(&h, "LightWrap");
    let keys = |h: &Win| h.state().session().comp().node(wrap).unwrap().params["amount"].keys().len();
    click_card(&mut h, "GreenScreenKey");
    h.get_by_label("Key Light wrap").click();
    steps(&mut h, 2);
    assert_eq!(keys(&h), 1, "through the knob, on its target");
    h.state_mut().frame = 1011.0;
    steps(&mut h, 2);
    type_into(&mut h, "Light wrap", "0.6");
    assert_eq!(keys(&h), 2, "an animated value typed at another frame is a key there");
    assert_eq!(value(&h, wrap, "amount"), Plain::Float(0.6));
    h.get_by_label("Previous key of Light wrap").click();
    steps(&mut h, 2);
    assert_eq!(h.state().frame, 1001.0);
    h.state_mut().frame = 1006.0;
    h.step();
    h.key_press(Key::K);
    steps(&mut h, 2);
    assert_eq!(keys(&h), 3, "K keys the parameter last edited");
    h.key_press(Key::K);
    steps(&mut h, 2);
    assert_eq!(keys(&h), 2, "and takes the key away");
    shoot(&mut h, "keys");
}

#[test]
fn looks_set_the_knobs_and_an_open_card_has_the_controls() {
    let Some(mut h) = on_shot1("looks") else { return };
    click_card(&mut h, "GreenScreenKey");
    let n = undo_steps(&h);
    let before = document(&h);
    h.get_by_label("Hard edge").click();
    steps(&mut h, 2);
    assert_eq!(undo_steps(&h), n + 1, "a look is one step");
    assert_ne!(document(&h), before);
    // The card opened shows the same rows; the inspector is closed so each
    // label is there once.
    h.state_mut().show_pane(Pane::History);
    steps(&mut h, 2);
    h.get_by_label("Open GreenScreenKey's card").click();
    steps(&mut h, 4);
    let key = node_id(&h, "Key");
    type_into(&mut h, "Clip black", "0.2");
    assert_eq!(value(&h, key, "clip_black"), Plain::Float(0.2));
    assert!(h.query_by_label("Grain match").is_none(), "the common settings only; the rest are in Properties");
    shoot(&mut h, "open-card");
}

#[test]
fn history_lists_the_steps_and_goes_back_to_one() {
    let Some(mut h) = on_shot1("history") else { return };
    click_card(&mut h, "Plate");
    let start = undo_steps(&h);
    let first = document(&h);
    let plate = node_id(&h, "Plate");
    for x in [10.0, 20.0, 30.0] {
        h.state_mut().send(json!({"cmd": "node.move", "nodes": [plate], "delta": [x, 0.0]}));
    }
    h.state_mut().send(json!({"cmd": "node.rename", "node": plate, "name": "Screen"}));
    h.get_by_label("History").click();
    steps(&mut h, 2);
    shoot(&mut h, "history");
    // The oldest of the three moves.
    let moves: Vec<_> = h.query_all_by_label("Move Plate").collect();
    assert_eq!(moves.len(), 3);
    moves[2].click();
    steps(&mut h, 2);
    h.get_by_label("Undo to here").click();
    steps(&mut h, 2);
    assert_eq!(undo_steps(&h), start);
    assert_eq!(document(&h), first);
    assert_eq!(h.query_all_by_label("undone").count(), 4, "what was undone stays, to redo");
    h.get_by_label("Redo").click();
    steps(&mut h, 2);
    assert_eq!(undo_steps(&h), start + 1);
}

#[test]
fn a_change_set_waits_previews_and_is_accepted_as_one_step() {
    let Some(mut h) = on_shot1("changes") else { return };
    click_card(&mut h, "GreenScreenKey");
    h.key_press(Key::Num1);
    settle(&mut h);
    let (before, n) = (document(&h), undo_steps(&h));
    // An agent adds a Grade after the key and turns the light wrap up.
    let (group, wrap) = (node_id(&h, "GreenScreenKey"), node_id(&h, "LightWrap"));
    let ask = |h: &mut Win, r: Json| {
        let v = h.state_mut().receive(r.clone(), "mcp:claude");
        assert_eq!(v["ok"], json!(true), "{r} gave {v}");
        v
    };
    let cs = ask(&mut h, json!({"cmd": "changeset.begin", "label": "Warm the star"}))["result"]["changeset"].clone();
    let g = ask(
        &mut h,
        json!({"cmd": "node.add", "type": "protostar.grade@1", "name": "Warm", "pos": [900.0, 0.0],
        "inputs": {"in": {"node": group, "port": "out"}}, "changeset": cs}),
    )["result"]["id"]
        .clone();
    ask(&mut h, json!({"cmd": "param.set", "node": wrap, "param": "amount", "value": 1.0, "changeset": cs}));
    steps(&mut h, 2);
    assert_eq!(document(&h), before, "staged edits wait");
    assert!(h.query_by_role_and_label(Role::Button, "Warm").is_none(), "a ghost is not a card");

    h.get_by_label("1 to review").click();
    steps(&mut h, 2);
    h.get_by_label("Warm the star");
    h.get_by_label("claude");
    let a = h.state().viewer.read_back(0).unwrap();
    h.get_by_role_and_label(Role::Button, "Compare").click();
    h.step();
    h.get_by_label("Frame all").click();
    settle(&mut h);
    shoot(&mut h, "change-set");
    assert_eq!(document(&h), before, "nor does looking at them change the comp");
    let (pa, pb) = (h.state().viewer.read_back(0).unwrap(), h.state().viewer.read_back(1).unwrap());
    assert!(pa == a, "A is the comp");
    assert!(pb != a, "B is the comp with the change");
    // The wipe's line moves without a command.
    sent(&mut h);
    let r = h.state().viewer.image_rect.unwrap();
    drag(&mut h, r.center(), r.center() + vec2(100.0, 0.0));
    assert!(h.state().viewer.preview_at > 0.55, "{}", h.state().viewer.preview_at);
    assert!(sent(&mut h).is_empty());

    h.get_by_role_and_label(Role::Button, "Apply").click();
    h.step();
    settle(&mut h);
    assert_eq!(undo_steps(&h), n + 1, "accepted as one undo step");
    let comp = h.state().session().comp();
    assert!(comp.node(serde_json::from_value(g).unwrap()).is_some());
    assert_eq!(value(&h, wrap, "amount"), Plain::Float(1.0));
    assert!(h.query_by_label("1 to review").is_none());
    assert!(h.state().session().previewed().is_none());
    h.key_press_modifiers(CTRL, Key::Z);
    h.step();
    assert_eq!(document(&h), before);
}

#[test]
fn a_recipe_dragged_into_the_graph_goes_there() {
    let Some(mut h) = on_shot1("recipe-drag") else { return };
    pane_tab(&mut h, "Recipes");
    steps(&mut h, 2);
    let view = h.state().graph.rect.unwrap();
    let to = view.center_bottom() - vec2(0.0, 160.0);
    let from = centre(&h, "Use Green or blue screen key");
    drag(&mut h, from, to);
    let pos = h.state().form.as_ref().expect("the slot form").pos.expect("where it was dropped");
    h.get_by_label("Set it up from the footage").click();
    h.step();
    h.get_by_label("Apply").click();
    steps(&mut h, 3);
    let g = h.state().selected().unwrap();
    let n = h.state().session().comp().node(g).unwrap();
    assert!(n.is_group() && n.pos == pos, "{:?} at {pos:?}", n.pos);
}

#[test]
fn a_new_node_lands_in_the_group_shown() {
    let Some(mut h) = on_shot1("in-group") else { return };
    click_card(&mut h, "GreenScreenKey");
    h.key_press(Key::Enter);
    steps(&mut h, 3);
    click_card(&mut h, "GrainMatch");
    h.key_press(Key::Tab);
    steps(&mut h, 2);
    h.get_by_role_and_label(Role::TextInput, "Search").type_text("grade");
    h.step();
    h.key_press(Key::Enter);
    steps(&mut h, 2);
    let grade = h.state().selected().unwrap();
    let comp = h.state().session().comp();
    assert_eq!(comp.level_of(grade), Some(Level::In(node_id(&h, "GreenScreenKey"))));
    assert_eq!(comp.node(grade).unwrap().inputs["in"].as_ref().unwrap().node, node_id(&h, "GrainMatch"));
}

#[derive(Debug)]
struct Dropped(std::path::PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &std::path::Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

#[test]
fn dropped_frames_make_one_read_of_their_sequence() {
    let Some(mut h) = app(Options::default(), [1600.0, 900.0]) else { return };
    let at = h.state().graph.rect.unwrap().center();
    h.hover_at(at);
    h.step();
    for f in ["plate/sh_ex.1001.exr", "plate/sh_ex.1002.exr", "background/bg_ex.exr"] {
        let file = std::sync::Arc::new(Dropped(common::media().join(f)));
        h.input_mut().dropped_files.push(file);
    }
    steps(&mut h, 3);
    let comp = h.state().session().comp();
    let paths: Vec<String> =
        comp.graph.nodes.values().map(|n| n.params["path"].at(1001.0).unwrap().as_str().unwrap().to_owned()).collect();
    assert_eq!(paths.len(), 2, "{paths:?}");
    assert!(paths.iter().any(|p| p.ends_with("plate/sh_ex.####.exr")), "{paths:?}");
    assert!(paths.iter().any(|p| p.ends_with("background/bg_ex.exr")), "{paths:?}");
}

/// Frames of the plate numbered `frames`, as `name.####.exr` in `dir`.
fn numbered(dir: &std::path::Path, name: &str, frames: &[i64]) -> Vec<std::path::PathBuf> {
    let copy = |f: &i64| {
        let to = dir.join(format!("{name}.{f:04}.exr"));
        std::fs::copy(common::media().join("plate/sh_ex.1001.exr"), &to).unwrap();
        to
    };
    frames.iter().map(copy).collect()
}

fn drop_file(h: &mut Harness<'static, App>, path: &std::path::Path) {
    let at = h.state().graph.rect.unwrap().center();
    h.hover_at(at);
    h.step();
    h.input_mut().dropped_files.push(std::sync::Arc::new(Dropped(path.to_owned())));
    steps(h, 3);
}

fn comp_frames(h: &Harness<'static, App>) -> [i64; 2] {
    let f = h.state().session().comp().settings.frames;
    [f.first, f.last]
}

#[test]
fn an_animated_shot_keeps_its_timing_when_the_first_clip_is_placed() {
    let Some(mut h) = app(Options::default(), [1600.0, 900.0]) else { return };
    h.state_mut().show_pane(Pane::Properties);
    h.state_mut().send(json!({"cmd":"graph.build","nodes":[{"name":"LowerThird","type":"text"}]})).unwrap();
    let title = node_id(&h, "LowerThird");
    for f in [1001, 1050] {
        h.state_mut()
            .send(json!({"cmd":"key.set","node":title,"param":"position","frame":f,"value":[f-1001,0]}))
            .unwrap();
    }
    h.state_mut().frame = 1030.0;
    steps(&mut h, 3);
    let saved = h.state().session().comp().node(title).unwrap().params.clone();
    let files = numbered(&temp("place-animation"), "flash", &[1, 2, 3, 4, 5, 6]);
    drop_file(&mut h, &files[0]);
    assert_eq!(comp_frames(&h), [1001, 1100]);
    assert_eq!(h.state().frame, 1030.0);
    let read = h.state().selected().unwrap();
    h.get_by_label("Keys outside the proposed range · 2");
    shoot(&mut h, "read-preserves-keys");
    h.get_by_label("Place at playhead").click();
    steps(&mut h, 3);
    let comp = h.state().session().comp();
    let time = comp.node(read).unwrap().time.unwrap();
    assert_eq!((time.first, time.last, time.offset), (1030, 1035, 1029));
    h.get_by_label("Offset +1029f · Active 1030–1035");
    h.get_by_label("Comp 1030 → Source 1");
    assert_eq!(comp.node(title).unwrap().params, saved);
    assert_eq!(comp_frames(&h), [1001, 1100]);
    h.key_press_modifiers(CTRL, Key::Z);
    steps(&mut h, 3);
    assert!(h.state().session().comp().node(read).unwrap().time.is_none());
    h.get_by_label("Place at shot start").click();
    steps(&mut h, 3);
    let time = h.state().session().comp().node(read).unwrap().time.unwrap();
    assert_eq!((time.first, time.last, time.offset), (1001, 1006, 1000));
    h.get_by_label("Comp 1030 → Transparent");
    h.state_mut().frame = 1006.0;
    steps(&mut h, 3);
    h.get_by_label("Comp 1006 → Source 6");
    shoot(&mut h, "read-placement");
    h.get_by_label("Reset placement").click();
    steps(&mut h, 3);
    assert!(h.state().session().comp().node(read).unwrap().time.is_none());
    assert!(h.query_by_label("Reset placement").is_none());
    h.key_press_modifiers(CTRL, Key::Z);
    steps(&mut h, 3);
    assert_eq!(h.state().session().comp().node(read).unwrap().time, Some(time));
}

#[test]
fn time_offset_maps_the_playhead_and_warns_about_stacked_placement() {
    let Some(mut h) = app(Options::default(), [1600.0, 900.0]) else { return };
    h.state_mut()
        .send(json!({"cmd":"graph.build","nodes":[
            {"type":"read","name":"Plate","pos":[0,0]},
            {"type":"time-offset","name":"Delay","pos":[0,200],"inputs":{"in":"Plate"}}
        ]}))
        .unwrap();
    let read = node_id(&h, "Plate");
    let shift = node_id(&h, "Delay");
    h.state_mut().selection = vec![shift];
    h.state_mut().frame = 1001.0;
    h.state_mut().show_pane(Pane::Properties);
    steps(&mut h, 4);
    type_into(&mut h, "Time offset", "1000");
    h.get_by_label("Comp 1001 → Input 1");
    h.state_mut().frame = 1060.0;
    steps(&mut h, 3);
    h.get_by_label("Comp 1060 → Input 60");
    assert!(h.query_by_label_contains("already has a placement").is_none());
    h.state_mut().send(json!({"cmd":"node.set_time","node":read,"in":1001,"out":1120,"offset":1000})).unwrap();
    steps(&mut h, 3);
    h.get_by_label_contains("Input 60 falls outside 1001–1120 and is transparent");
    shoot(&mut h, "time-offset-warning");
    // The Read has no file. Its stored placement must still be removable.
    h.state_mut().selection = vec![read];
    steps(&mut h, 3);
    h.get_by_label("Offset +1000f · Active 1001–1120");
    h.get_by_label("Reset placement").click();
    steps(&mut h, 3);
    assert!(h.state().session().comp().node(read).unwrap().time.is_none());
    h.state_mut().selection = vec![shift];
    steps(&mut h, 3);
    assert!(h.query_by_label_contains("already has a placement").is_none());
    type_into(&mut h, "Time offset", "-12");
    h.get_by_label("Comp 1060 → Input 1072");
}

#[test]
fn time_offset_explains_endpoint_holds_and_routes_its_output_on_request() {
    let Some(mut h) = app(Options::default(), [1600.0, 960.0]) else { return };
    let dir = temp("time-offset-viewer");
    numbered(&dir, "plate", &[1, 3]);
    let path = dir.join("plate.####.exr").to_string_lossy().replace('\\', "/");
    h.state_mut()
        .send(json!({"cmd":"graph.build","nodes":[
            {"type":"read","name":"Plate","params":{"path":path}},
            {"type":"time-offset","name":"Delay","inputs":{"in":"Plate"}},
            {"type":"grade","name":"After","inputs":{"in":"Delay"}}
        ]}))
        .unwrap();
    let shift = node_id(&h, "Delay");
    h.state_mut().send(json!({"cmd":"viewer.set_slot","slot":"1","node":"Plate"})).unwrap();
    h.state_mut().selection = vec![shift];
    h.state_mut().frame = 1001.0;
    h.state_mut().show_pane(Pane::Properties);
    steps(&mut h, 5);
    h.get_by_label("Viewer shows Plate without this offset.");
    h.get_by_label("Requested 1001");
    h.get_by_label("Holding frame 3");
    h.get_by_role_and_label(Role::Button, "Align to shot  +1000f");
    type_into(&mut h, "Time offset", "-1000");
    h.get_by_label("Requested 2001");
    h.get_by_label("Holding frame 3");
    type_into(&mut h, "Time offset", "1000");
    h.get_by_label("Comp 1001 → Input 1");
    assert!(h.query_by_label_contains("Holding frame").is_none());
    // A hole inside the range is neither a valid mapping nor an endpoint hold.
    h.state_mut().frame = 1002.0;
    steps(&mut h, 3);
    h.get_by_label("Requested 2");
    h.get_by_label("Missing source frame");
    assert!(h.query_by_label("Comp 1002 → Input 2").is_none());
    h.state_mut().frame = 1001.0;
    steps(&mut h, 3);
    let slot1 = |h: &Win| h.state().session().comp().viewer.slots["1"];
    assert_eq!(slot1(&h), node_id(&h, "Plate"));
    h.get_by_label("View output").click();
    steps(&mut h, 3);
    assert_eq!(slot1(&h), shift);
    assert!(h.query_by_label("View output").is_none());
    // Looking at a downstream result already shows the timing.
    h.state_mut().send(json!({"cmd":"viewer.set_slot","slot":"1","node":"After"})).unwrap();
    steps(&mut h, 3);
    assert!(h.query_by_label("View output").is_none());
    // Switch to an existing tab without overwriting the original comparison.
    h.state_mut().send(json!({"cmd":"viewer.set_slot","slot":"1","node":"Plate"})).unwrap();
    h.state_mut().send(json!({"cmd":"viewer.set_slot","slot":"2","node":"Delay"})).unwrap();
    steps(&mut h, 3);
    h.get_by_label("View output").click();
    steps(&mut h, 3);
    assert_eq!(h.state().viewer.shown, 2);
    assert_eq!(slot1(&h), node_id(&h, "Plate"));
    assert!(h.query_by_label("View output").is_none());
}

#[test]
fn time_offset_aligns_once_and_scrubs_on_the_comp_axis() {
    let Some(mut h) = app(Options::default(), [1720.0, 960.0]) else { return };
    let dir = temp("time-offset-map");
    // Reuse the same EXR for each number. The timing test only needs a real frame range.
    let file = numbered(&dir, "plate", &[1]).remove(0);
    for i in 2..=120 {
        let path = dir.join(format!("plate.{i:04}.exr"));
        if std::fs::hard_link(&file, &path).is_err() {
            std::fs::copy(&file, &path).unwrap();
        }
    }
    let path = common::slash(&dir.join("plate.####.exr"));
    h.state_mut().send(json!({"cmd":"comp.set_settings","frames":{"first":1001,"last":1120}})).unwrap();
    h.state_mut()
        .send(json!({"cmd":"graph.build","nodes":[
            {"type":"read","name":"Source","params":{"path":path}},
            {"type":"time-offset","name":"Zero","inputs":{"in":"Source"}}
        ]}))
        .unwrap();
    let shift = node_id(&h, "Zero");
    let read = node_id(&h, "Source");
    h.state_mut().selection = vec![shift];
    h.state_mut().frame = 1001.0;
    h.state_mut().show_pane(Pane::Properties);
    steps(&mut h, 5);
    shoot(&mut h, "timing-held");
    h.get_by_label("Requested 1001");
    h.get_by_label("Holding frame 120");
    assert!(h.query_by_label("Filter the parameters").is_none());
    h.get_by_label("Toggle parameter search").click();
    steps(&mut h, 3);
    h.get_by_label("Filter the parameters");
    h.get_by_label("Toggle parameter search").click();
    steps(&mut h, 3);
    assert!(h.query_by_label("Filter the parameters").is_none());
    assert!(h.query_by_label("Comp 1001 → Input 120").is_none());
    let original = document(&h);
    let before = undo_steps(&h);
    h.get_by_role_and_label(Role::Button, "Align to shot  +1000f").click();
    steps(&mut h, 4);
    assert_eq!(value(&h, shift, "frames"), Plain::Int(1000));
    assert_eq!(undo_steps(&h), before + 1);
    assert_eq!(comp_frames(&h), [1001, 1120]);
    assert!(h.state().session().comp().node(read).unwrap().time.is_none());
    h.get_by_label("Comp 1001 → Input 1");
    h.get_by_label("Aligned to shot");
    shoot(&mut h, "timing-aligned");
    let track = h.get_by_label("Scrub comp frame").rect();
    drag(&mut h, track.center(), track.right_center() - vec2(2.0, 0.0));
    assert_eq!(h.state().frame, 1120.0);
    h.get_by_label("Comp 1120 → Input 120");
    type_into(&mut h, "Comp frame", "1060");
    h.get_by_label("Comp 1060 → Input 60");
    assert_eq!(undo_steps(&h), before + 1);
    h.key_press_modifiers(CTRL, Key::Z);
    steps(&mut h, 3);
    assert_eq!(document(&h), original);
    h.get_by_label("Holding frame 120");
    type_into(&mut h, "Time offset", "1040");
    type_into(&mut h, "Comp frame", "1040");
    h.get_by_label("Requested 0");
    h.get_by_label("Holding frame 1");
    type_into(&mut h, "Comp frame", "1041");
    h.get_by_label("Comp 1041 → Input 1");
    shoot(&mut h, "timing-partial");
    h.get_by_label("Frame calculation").click();
    steps(&mut h, 3);
    h.get_by_label_contains("1041 − 1040 = 1");
    h.state_mut().send(json!({"cmd":"param.set","node":read,"param":"after","value":"black"})).unwrap();
    h.state_mut().send(json!({"cmd":"node.set_disabled","nodes":[shift],"disabled":true})).unwrap();
    steps(&mut h, 3);
    h.get_by_label("Bypassed");
    h.get_by_label("Returning black");
    assert!(h.query_by_role_and_label(Role::Button, "Align to shot  +1000f").is_none());
    h.state_mut().send(json!({"cmd":"node.set_disabled","nodes":[shift],"disabled":false})).unwrap();
    h.state_mut().send(json!({"cmd":"key.set","node":shift,"param":"frames","frame":1001,"value":0})).unwrap();
    steps(&mut h, 3);
    h.get_by_label_contains("Set at playhead").click();
    steps(&mut h, 3);
    h.get_by_label("Aligned here");
    h.get_by_label("Comp 1041 → Input 41");
    let keys = &h.state().session().comp().node(shift).unwrap().params["frames"];
    assert_eq!(keys.keys().len(), 2);
    assert_eq!(keys.at(1001.), Some(Plain::Int(0)));
    assert_eq!(keys.at(1041.), Some(Plain::Int(1000)));
}

#[test]
fn a_new_comp_runs_its_first_sequence() {
    let Some(mut h) = app(Options::default(), [1600.0, 900.0]) else { return };
    h.state_mut().show_pane(Pane::Properties);
    steps(&mut h, 2);
    let dir = common::temp("fit");
    let a = numbered(&dir, "a", &[1075, 1076, 1078]);
    let b = numbered(&dir, "b", &[20, 21]);
    let graph = |h: &Win| [document(h)["graph"].clone(), document(h)["settings"].clone()];
    let empty = graph(&h);

    // The comp and the playhead go where the files are, in one undo step.
    drop_file(&mut h, &a[1]);
    assert_eq!(comp_frames(&h), [1075, 1078]);
    assert_eq!(h.state().frame, 1075.0);
    assert!(h.query_by_label("3 frames, 1075 to 1078, 1 missing").is_some());
    assert!(h.query_by_label("Change shot range to 1075–1078").is_none());
    h.key_press_modifiers(CTRL, Key::Z);
    steps(&mut h, 2);
    assert_eq!(graph(&h), empty);
    assert_eq!(h.state().frame, 1075.0);

    // A second sequence leaves the comp alone, and says what it would show.
    drop_file(&mut h, &a[0]);
    drop_file(&mut h, &b[0]);
    assert_eq!(comp_frames(&h), [1075, 1078]);
    shoot(&mut h, "footage-note");
    assert!(h.query_by_label("The playhead is after it, so this shows its last frame, held.").is_some());
    h.get_by_label("Change shot range to 20–21").click();
    steps(&mut h, 2);
    assert_eq!(comp_frames(&h), [20, 21]);
    assert_eq!(h.state().frame, 21.0);
}

/// Frames of `width` × `height` at `fps`, as `name.####.exr` in `dir`.
fn sized(dir: &std::path::Path, name: &str, [w, h]: [u32; 2], fps: Option<[u32; 2]>) -> std::path::PathBuf {
    use protostar_io::write::{ExrOptions, LayerData, compression_named, write_exr};
    let (px, channels) = (vec![[0.2; 4]; (w * h) as usize], ["r", "g", "b"].map(String::from));
    let layer = LayerData { name: "rgba", channels: &channels, px: &px, half: true };
    let opts = ExrOptions { compression: compression_named("zip").unwrap(), text: Vec::new(), fps };
    let window = protostar_io::exr::Window { x_min: 0, y_min: 0, x_max: w as i32 - 1, y_max: h as i32 - 1 };
    let path = |f: i64| dir.join(format!("{name}.{f:04}.exr"));
    for f in 1001..=1003 {
        write_exr(&path(f), w, h, window, &[layer], &opts).unwrap();
    }
    path(1001)
}

#[test]
fn a_new_comp_takes_its_first_footages_size_and_rate() {
    let Some(mut h) = app(Options::default(), [1600.0, 900.0]) else { return };
    h.state_mut().show_pane(Pane::Properties);
    steps(&mut h, 2);
    let dir = common::temp("size");
    let a = sized(&dir, "a", [512, 270], Some([2997, 125]));
    let b = sized(&dir, "b", [320, 180], Some([25, 1]));
    let now = |h: &Win| {
        let s = h.state().session().comp().settings.clone();
        (s.fps, [s.format.width, s.format.height])
    };

    drop_file(&mut h, &a);
    assert_eq!(now(&h), ([24000, 1001], [512, 270]), "23.976 however the file writes it");
    assert_eq!(comp_frames(&h), [1001, 1003]);
    h.key_press_modifiers(CTRL, Key::Z);
    steps(&mut h, 2);
    assert_eq!(now(&h), ([24, 1], [1920, 1080]), "one undo step with the Read");

    // The next footage leaves them alone, and offers its own.
    drop_file(&mut h, &a);
    drop_file(&mut h, &b);
    assert_eq!(now(&h), ([24000, 1001], [512, 270]));
    assert!(h.query_by_label("It is 320 × 180; the comp is 512 × 270.").is_some());
    shoot(&mut h, "footage-size");
    h.get_by_label("Use this size").click();
    steps(&mut h, 2);
    h.get_by_label("Use this rate").click();
    steps(&mut h, 2);
    assert_eq!(now(&h), ([25, 1], [320, 180]));
}

#[test]
fn one_frame_of_a_sequence_offers_the_rest() {
    let Some(mut h) = app(Options::default(), [1600.0, 900.0]) else { return };
    h.state_mut().show_pane(Pane::Properties);
    steps(&mut h, 2);
    let files = numbered(&common::temp("one"), "a", &[1200, 1201]);
    let path = common::slash(&files[0]);
    let r = h.state_mut().send(json!({"cmd": "node.add", "type": "protostar.read@1", "params": {"path": path}}));
    let id: protostar_graph::Id = serde_json::from_value(r.unwrap()["id"].clone()).unwrap();
    h.state_mut().selection = vec![id];
    steps(&mut h, 2);
    h.get_by_label("Read the whole sequence").click();
    steps(&mut h, 2);
    let path = h.state().session().comp().node(id).unwrap().params["path"].at(0.0).unwrap();
    assert!(path.as_str().unwrap().ends_with("/a.####.exr"), "{path:?}");
    assert_eq!(comp_frames(&h), [1200, 1201]);
}

#[test]
fn the_comp_is_set_up_with_nothing_selected() {
    let Some(mut h) = app(Options::default(), [1600.0, 900.0]) else { return };
    h.state_mut().show_pane(Pane::Properties);
    steps(&mut h, 2);
    type_into(&mut h, "Comp last frame", "1300");
    type_into(&mut h, "Comp first frame", "1075");
    type_into(&mut h, "Comp width", "2048");
    let s = h.state().session().comp().settings.clone();
    assert_eq!((s.frames.first, s.frames.last, s.format.width, s.format.height), (1075, 1300, 2048, 1080));
    assert_eq!(h.state().frame, 1075.0);
    shoot(&mut h, "comp-settings");
}
