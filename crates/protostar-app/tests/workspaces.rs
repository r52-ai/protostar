// SPDX-License-Identifier: MIT OR Apache-2.0
//! The workspaces (ui-design.md, Layout; ADR 0064): Flow, Focus and Motion
//! over one comp, and what each shows of it. The comp is made here, so it
//! needs no footage.

mod common;

use common::{node_id, settle, shoot, started, steps, temp, type_into};
use egui::accesskit::Role;
use egui::{Key, Rect};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use protostar_app::layout::{Focus, Layout, Pane};
use protostar_app::{App, Options};
use serde_json::{Value as Json, json};

type App_ = Harness<'static, App>;

fn ok(h: &mut App_, r: Json) -> Json {
    let v = h.state_mut().send(r.clone());
    v.unwrap_or_else(|| panic!("{r}: {:?}", h.state().toasts))
}

/// The mockups' comp in shapes: a plate, a glow joined to it, embers joined
/// to that, and a Grade on it all, with keys from 1075 to 1300.
fn shot(h: &mut App_) {
    ok(
        h,
        json!({"cmd": "comp.set_settings", "frames": {"first": 1075, "last": 1300},
        "format": {"width": 960, "height": 540, "aspect": 1.0}}),
    );
    let nodes = json!([
        {"name": "Aura", "type": "shape", "pos": [0, 0], "params": {"shape": "ellipse", "position": [180, -60],
            "size": [150, 260], "softness": 20, "colour": [0.55, 0.2, 0.9, 0.8]}},
        {"name": "BasePlate", "type": "ramp", "pos": [270, 0], "params": {"start": [0, 0], "end": [0, 540],
            "start_colour": [0.01, 0.02, 0.06, 1], "end_colour": [0.25, 0.45, 0.6, 1]}},
        {"name": "AuraGlow", "type": "glow", "pos": [0, 190], "inputs": {"in": "Aura"}},
        {"name": "AddAura", "type": "merge", "pos": [290, 232], "inputs": {"b": "BasePlate", "a": "AuraGlow"},
            "params": {"operation": "plus"}},
        {"name": "Embers", "type": "shape", "pos": [0, 380], "params": {"position": [-220, 90], "size": [60, 60],
            "softness": 6, "colour": [2.5, 0.9, 0.2, 1]}},
        {"name": "AddEmbers", "type": "merge", "pos": [280, 422], "inputs": {"b": "AddAura", "a": "Embers"},
            "params": {"operation": "plus"}},
        {"name": "FinalLook", "type": "grade", "pos": [270, 570], "inputs": {"in": "AddEmbers"}}
    ]);
    ok(h, json!({"cmd": "graph.build", "nodes": nodes}));
    for (node, param, keys) in
        [("FinalLook", "gain", vec![(1075, 0.9), (1147, 1.1), (1192, 1.28), (1255, 1.0), (1300, 1.15)])]
    {
        for (f, v) in keys {
            if f == 1075 {
                ok(h, json!({"cmd": "param.animate", "node": node, "param": param, "frame": 1075}));
            }
            ok(h, json!({"cmd": "param.set", "node": node, "param": param, "value": [v, v, v, 1.0], "frame": f}));
        }
    }
    for (node, keys) in [("AddEmbers", [(1075, 0.4), (1228, 1.0)]), ("AddAura", [(1120, 0.0), (1203, 1.0)])] {
        ok(h, json!({"cmd": "param.animate", "node": node, "param": "mix", "frame": keys[0].0}));
        for (f, v) in keys {
            ok(h, json!({"cmd": "param.set", "node": node, "param": "mix", "value": v, "frame": f}));
        }
    }
    let look = node_id(h, "FinalLook");
    ok(h, json!({"cmd": "viewer.set_slot", "slot": "1", "node": look}));
    h.state_mut().selection = vec![look];
    h.state_mut().frame = 1192.0;
    h.state_mut().graph.frame(Vec::new());
    settle(h);
    pictures(h);
}

/// Waits for the nodes' pictures, which come while the viewer is idle.
fn pictures(h: &mut App_) {
    for _ in 0..60 {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(8));
    }
}

fn open(size: [f32; 2]) -> Option<App_> {
    let mut h = started(Options::default(), size)?;
    shot(&mut h);
    Some(h)
}

fn switch(h: &mut App_, name: &str) {
    h.get_by_role_and_label(Role::Button, &format!("{name} workspace")).click();
    steps(h, 2);
    settle(h);
    pictures(h);
}

fn share(part: f32, of: f32) -> f32 {
    part / of
}

fn viewer(h: &App_) -> Rect {
    h.state().viewer.image_rect.unwrap()
}

fn graph(h: &App_) -> Rect {
    h.state().graph.rect.unwrap()
}

#[test]
fn the_three_workspaces_are_the_mockups_arrangements() {
    let Some(mut h) = open([1600.0, 960.0]) else { return };
    assert_eq!(h.state().layout.current, "Flow", "a first run starts in Flow");
    let (v, g) = (viewer(&h), graph(&h));
    assert!((share(g.width(), 1600.0) - 0.34).abs() < 0.02, "{g:?}");
    assert!(g.max.y > 940.0 && v.min.x > g.max.x && v.max.y < 660.0, "{g:?} {v:?}");
    shoot(&mut h, "flow");

    switch(&mut h, "Focus");
    let (v, g) = (viewer(&h), graph(&h));
    assert!(v.min.x < 20.0 && (share(v.width(), 1600.0) - 0.765).abs() < 0.02, "{v:?}");
    assert!(g.min.y > v.max.y && g.max.y > 940.0, "{g:?}");
    shoot(&mut h, "focus");

    switch(&mut h, "Motion");
    let (v, g) = (viewer(&h), graph(&h));
    assert!((share(g.width(), 1600.0) - 0.23).abs() < 0.02 && (share(v.width(), 1600.0) - 0.56).abs() < 0.02);
    assert!(h.state().layout.shows(Pane::Graph) && h.state().layout.shows(Pane::Layers));
    assert!(g.max.y < 680.0, "the timeline is under it: {g:?}");
    shoot(&mut h, "motion");
}

#[test]
fn a_switch_changes_the_arrangement_and_nothing_else() {
    let dir = temp("switch");
    let path = dir.join("layout.json");
    let Some(mut h) = started(Options { layout: Some(path.clone()), ..Options::default() }, [1600.0, 960.0]) else {
        return;
    };
    shot(&mut h);
    h.state_mut().viewer.shown = 1;
    let staged = h.state_mut().send(json!({"cmd": "changeset.begin", "label": "Darker"})).unwrap();
    let state = |h: &App_| {
        let a = h.state();
        let s = a.session();
        (
            (s.rev(), s.unsaved(), s.comp().document(), s.log().0.len(), s.changesets().count()),
            (a.selection.clone(), a.frame, a.range(), a.viewer.shown, a.graph.level(), a.viewer.display.clone()),
        )
    };
    let before = state(&h);
    let sent = h.state().sent.len();
    for name in ["Focus", "Motion", "Flow", "Motion", "Focus"] {
        switch(&mut h, name);
        assert_eq!(h.state().layout.current, name);
        assert!(!h.state().layout.changed(), "{name}");
        assert_eq!(state(&h), before, "{name}");
    }
    assert_eq!(h.state().sent.len(), sent, "no command was sent");
    assert!(staged["changeset"].is_string());
    // It is kept for the next start.
    assert_eq!(Layout::load(&path).current, "Focus");
    // The command bar has them too, for the keyboard.
    h.key_press(Key::Tab);
    steps(&mut h, 2);
    h.get_by_role_and_label(Role::TextInput, "Search").type_text("flow workspace");
    h.step();
    h.key_press(Key::Enter);
    steps(&mut h, 2);
    assert_eq!(h.state().layout.current, "Flow");
}

#[test]
fn space_fills_the_window_from_every_workspace() {
    let Some(mut h) = open([1366.0, 768.0]) else { return };
    for name in ["Flow", "Focus", "Motion"] {
        if name != "Flow" {
            switch(&mut h, name);
        }
        shoot(&mut h, &format!("{}-1366", name.to_lowercase()));
        h.key_press(Key::Space);
        settle(&mut h);
        assert_eq!(h.state().focus, Focus::Viewer);
        assert!(viewer(&h).width() > 1300.0, "{name}");
        h.key_press(Key::Space);
        settle(&mut h);
        h.key_press_modifiers(egui::Modifiers::SHIFT, Key::Space);
        steps(&mut h, 3);
        assert!(graph(&h).width() > 1300.0, "{name}");
        h.key_press_modifiers(egui::Modifiers::SHIFT, Key::Space);
        steps(&mut h, 3);
        assert!(!h.state().layout.changed());
    }
}

#[test]
fn the_switch_and_the_comps_state_stay_in_a_narrow_window() {
    let Some(mut h) = open([1024.0, 720.0]) else { return };
    h.state_mut().send(json!({"cmd": "changeset.begin", "label": "Darker"})).unwrap();
    settle(&mut h);
    for name in ["Flow", "Focus", "Motion"] {
        if name != "Flow" {
            switch(&mut h, name);
        }
        shoot(&mut h, &format!("{}-1024", name.to_lowercase()));
        let at: Vec<Rect> =
            ["Flow workspace", "Focus workspace", "Motion workspace", "Help", "1 to review", "Lessons", "•"]
                .iter()
                .map(|l| h.get_by_label(l).rect())
                .collect();
        for (i, a) in at.iter().enumerate() {
            assert!(a.min.x >= 0.0 && a.max.x <= 1024.0, "{a:?}");
            assert!(at[..i].iter().all(|b| !a.shrink(1.0).intersects(*b)), "{i}: {at:?}");
        }
    }
}

#[test]
fn a_workspace_whose_panes_were_moved_stays_so_until_it_is_reset() {
    let Some(mut h) = open([1600.0, 960.0]) else { return };
    h.state_mut().layout.hide(Pane::Layers);
    steps(&mut h, 2);
    assert!(h.state().layout.changed());
    shoot(&mut h, "flow-moved");
    for name in ["Flow", "Focus", "Flow"] {
        switch(&mut h, name);
    }
    assert!(h.state().layout.changed() && !h.state().layout.has(Pane::Layers), "a click puts nothing back");
    h.get_by_role_and_label(Role::Button, "Layout").click();
    steps(&mut h, 3);
    shoot(&mut h, "flow-layout-menu");
    h.get_by_label("Reset layout Flow").click();
    steps(&mut h, 3);
    assert!(!h.state().layout.changed() && h.state().layout.has(Pane::Layers));
}

#[test]
fn agents_edits_are_reviewed_until_the_artist_says_otherwise() {
    let Some(mut h) = open([1366.0, 768.0]) else { return };
    let auto = |h: &App_| h.state().session().just_do_it;
    assert!(!auto(&h), "reviewing is how it starts");
    h.get_by_role_and_label(Role::ComboBox, "AI edits").click();
    steps(&mut h, 3);
    shoot(&mut h, "ai-edits-menu");
    h.key_press(Key::Escape);
    steps(&mut h, 3);
    assert!(!auto(&h) && h.query_by_role_and_label(Role::RadioButton, "Apply automatically").is_none());
    // Nor do lessons, or a setting explained, change it.
    h.get_by_role_and_label(Role::Button, "Lessons").click();
    settle(&mut h);
    assert!(h.state().learn.on && !auto(&h));
    h.key_press(Key::L);
    settle(&mut h);
    assert!(!h.state().learn.on, "L still opens and closes them");
    for (name, on) in [("Apply automatically", true), ("Review changes", false)] {
        h.get_by_role_and_label(Role::ComboBox, "AI edits").click();
        steps(&mut h, 3);
        h.get_by_role_and_label(Role::RadioButton, name).click();
        steps(&mut h, 3);
        assert_eq!(auto(&h), on);
        assert_eq!(h.get_by_role_and_label(Role::ComboBox, "AI edits").value().as_deref(), Some(name));
    }
}

#[test]
fn every_tab_is_whole_or_in_the_menu() {
    for size in [[1024.0, 720.0], [1366.0, 768.0], [1920.0, 1080.0]] {
        for learn in [false, true] {
            let Some(mut h) = open(size) else { return };
            if learn {
                h.get_by_role_and_label(Role::Button, "Lessons").click();
                settle(&mut h);
            }
            switch(&mut h, "Focus");
            shoot(&mut h, &format!("tabs-{}{}", size[0], if learn { "-learn" } else { "" }));
            let edge = h.ctx.content_rect().max.x;
            let menu = h.query_by_role_and_label(Role::Button, "More tabs").map(|n| n.rect());
            let mut away = Vec::new();
            for p in [Pane::Properties, Pane::Assistant, Pane::Recipes, Pane::History] {
                match h.query_all_by_role_and_label(Role::Button, p.label()).next().map(|n| n.rect()) {
                    Some(r) => assert!(r.max.x <= menu.map_or(edge, |m| m.min.x) + 0.5, "{size:?} {p:?} {r:?}"),
                    None => away.push(p),
                }
            }
            assert_eq!(menu.is_some(), !away.is_empty(), "{size:?} {away:?}");
            // One from the menu comes to the front, and is seen there.
            if let Some(p) = away.last().copied() {
                h.get_by_role_and_label(Role::Button, "More tabs").click();
                steps(&mut h, 3);
                h.get_by_role_and_label(Role::Button, p.label()).click();
                steps(&mut h, 3);
                assert!(h.state().layout.shows(p), "{p:?}");
                assert!(h.query_all_by_role_and_label(Role::Button, p.label()).next().is_some());
            }
        }
    }
}

/// The value of `node.param` at the playhead.
fn value(h: &App_, node: &str, param: &str) -> Vec<f64> {
    let s = h.state().session();
    let id = node_id(h, node);
    let v = s.comp().value_at(s.registry(), id, param, h.state().frame).unwrap();
    v.numbers().unwrap()
}

fn drag(h: &mut App_, from: egui::Pos2, by: &[egui::Vec2]) {
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    let mut at = from;
    for d in by {
        at += *d;
        h.hover_at(at);
        h.step();
    }
    h.drop_at(at);
    steps(h, 3);
}

#[test]
fn a_wheel_turns_the_balance_in_one_undo_step_and_keeps_level_and_alpha() {
    let Some(mut h) = open([1600.0, 960.0]) else { return };
    let gamma = [1.0, 1.0, 1.0, 0.5];
    ok(&mut h, json!({"cmd": "param.set", "node": "FinalLook", "param": "gamma", "value": gamma}));
    settle(&mut h);
    let undos = h.state().session().log().0.len();
    let wheel = h.get_by_label("Gamma wheel").rect();
    // Up, towards red, in three moves.
    drag(&mut h, wheel.center(), &[egui::vec2(0.0, -6.0), egui::vec2(0.0, -6.0), egui::vec2(0.0, -8.0)]);
    let v = value(&h, "FinalLook", "gamma");
    assert!(v[0] > 1.05 && v[1] < 1.0 && (v[1] - v[2]).abs() < 1e-3, "{v:?}");
    assert!(((v[0] + v[1] + v[2]) / 3.0 - 1.0).abs() < 1e-3, "the level stays: {v:?}");
    assert_eq!(v[3], 0.5, "and so does the alpha");
    assert_eq!(h.state().session().log().0.len(), undos + 1, "one gesture, one undo step");
    shoot(&mut h, "flow-wheel");
    // The exact number beside it takes an HDR value.
    let level = |h: &mut App_, text: &str| {
        h.get_by_label("Gain level").click();
        steps(h, 2);
        h.get_by_label("Gain level").type_text(text);
        h.step();
        h.key_press(Key::Enter);
        steps(h, 3);
    };
    level(&mut h, "12");
    let v = value(&h, "FinalLook", "gain");
    assert!(v[..3].iter().all(|x| (x - 12.0).abs() < 1e-3) && v[3] == 1.0, "{v:?}");
    // Reset puts the default back, and takes one undo to have it again.
    h.get_by_role_and_label(Role::Button, "Reset Gamma").click();
    steps(&mut h, 3);
    assert_eq!(value(&h, "FinalLook", "gamma"), [1.0; 4]);
    ok(&mut h, json!({"cmd": "undo"}));
    steps(&mut h, 2);
    assert_eq!(value(&h, "FinalLook", "gamma")[3], 0.5);
}

#[test]
fn every_setting_of_a_grade_is_there_with_its_wheels() {
    for (size, name) in [([1600.0, 960.0], "Flow"), ([1600.0, 1400.0], "Focus")] {
        let Some(mut h) = open(size) else { return };
        if name != "Flow" {
            switch(&mut h, name);
        }
        let params: Vec<String> = {
            let s = h.state().session();
            let m = s.registry().latest("protostar.grade").unwrap();
            m.params.iter().map(|(n, p)| p.label.clone().unwrap_or_else(|| n.clone())).collect()
        };
        assert!(params.len() > 14, "{params:?}");
        // What every effect shares is folded, and says what it is set to.
        let fold = h.get_by_role_and_label(Role::Button, "Channels & mask");
        assert_eq!(fold.value().as_deref(), Some("rgba · Colour · Mix 1"));
        fold.click_accesskit();
        steps(&mut h, 2);
        for p in params {
            let p = p.to_lowercase();
            let found = h.query_all_by(|n| {
                n.label().is_some_and(|l| l.to_lowercase().replace('_', " ").starts_with(&p.replace('_', " ")))
            });
            assert!(found.count() > 0, "{name}: {p}");
        }
    }
}

#[test]
fn pinned_properties_stay_through_a_selection_and_go_with_the_node() {
    let Some(mut h) = open([1600.0, 960.0]) else { return };
    h.get_by_role_and_label(Role::Button, "Pin Properties").click();
    steps(&mut h, 2);
    let (look, embers) = (node_id(&h, "FinalLook"), node_id(&h, "Embers"));
    h.state_mut().selection = vec![embers];
    steps(&mut h, 2);
    assert_eq!(h.state().inspected(), Some(look));
    assert!(h.query_by_label("Gain wheel").is_some());
    switch(&mut h, "Focus");
    assert!(h.query_by_label("Gain wheel").is_some(), "it is pinned in every workspace");
    ok(&mut h, json!({"cmd": "node.rename", "node": look, "name": "Look2"}));
    steps(&mut h, 2);
    assert_eq!(h.state().inspected(), Some(look), "by the node, not its name");
    ok(&mut h, json!({"cmd": "node.remove", "nodes": [look]}));
    steps(&mut h, 2);
    assert_eq!(h.state().inspected(), Some(embers), "the node is gone");
    h.get_by_role_and_label(Role::Button, "Pin Properties").click();
    steps(&mut h, 2);
    h.get_by_role_and_label(Role::Button, "Unpin Properties").click();
    steps(&mut h, 2);
    h.state_mut().selection.clear();
    steps(&mut h, 2);
    assert_eq!(h.state().inspected(), None);
    assert!(h.query_by_label("Pin Properties").is_none(), "the comp's settings show instead");
}

#[test]
fn the_first_lessons_wire_is_drawn_with_the_pointer() {
    for name in ["Flow", "Focus", "Motion"] {
        let Some(mut h) = started(Options::default(), [1366.0, 768.0]) else { return };
        h.state_mut().use_layout(name);
        h.state_mut().open_lesson("what-compositing-is");
        settle(&mut h);
        let task = h.state().lesson.as_ref().unwrap().pages.iter().position(|p| p.task).unwrap();
        for _ in 0..task {
            h.get_by_role_and_label(Role::Button, "Next").click();
            steps(&mut h, 2);
        }
        settle(&mut h);
        pictures(&mut h);
        // Both ends are in view, and large enough to take hold of.
        let (from, to) = (h.get_by_label("Balloon.out").rect(), h.get_by_label("Comp.a").rect());
        let view = graph(&h);
        assert!(view.contains_rect(from) && view.contains_rect(to), "{name}: {from:?} {to:?} in {view:?}");
        assert!(from.width() >= 10.0 && to.height() >= 10.0, "{name}: {from:?} {to:?}");
        shoot(&mut h, &format!("lesson-{}", name.to_lowercase()));
        common::drag(&mut h, from.center(), to.center());
        settle(&mut h);
        let comp = h.state().session().comp();
        let (balloon, join) = (node_id(&h, "Balloon"), node_id(&h, "Comp"));
        let wired = comp.node(join).unwrap().inputs["a"].as_ref().unwrap();
        assert_eq!(wired.node, balloon, "{name}");
        h.get_by_role_and_label(Role::Button, "Check result").click();
        steps(&mut h, 3);
        assert!(h.query_all_by_label_contains("Done: ").count() > 0, "{name}");
        // A change after it: the answer is no longer about this comp.
        ok(&mut h, json!({"cmd": "node.disconnect", "node": "Comp", "input": "a"}));
        steps(&mut h, 2);
        assert!(h.query_all_by_label_contains("Done: ").count() == 0, "{name}");
        assert!(h.query_by_label_contains("has changed since").is_some(), "{name}");
    }
}

fn click(h: &mut App_, name: &str) {
    h.get_by_role_and_label(Role::Button, name).click();
    steps(h, 3);
    settle(h);
}

/// A grey an eye can tell from another, from the viewer's target.
fn mean(h: &App_, side: usize) -> f64 {
    let (_, _, px) = h.state().viewer.read_back(side).unwrap();
    let sum: f64 = px.iter().map(|p| f64::from(p[0]) + f64::from(p[1]) + f64::from(p[2])).sum();
    sum / px.len() as f64
}

#[test]
fn a_change_is_tried_compared_and_applied_in_one_step_with_no_key() {
    let Some(mut h) = open([1366.0, 768.0]) else { return };
    h.state_mut().use_layout("Focus");
    settle(&mut h);
    let before = h.state().session().comp().document();
    let undos = h.state().session().log().0.len();
    let slots = h.state().session().comp().viewer.clone();
    shoot(&mut h, "teach-hint");
    click(&mut h, "Try a change");
    assert_eq!(h.state().session().comp().document(), before, "nothing has changed yet");
    assert!(h.state().session().previewed().is_some());
    for text in ["Changes to review", "FinalLook · Gain", "1.28", "0.64", "What to look for"] {
        assert!(h.query_all_by_label_contains(text).count() > 0, "{text}");
    }
    pictures(&mut h);
    shoot(&mut h, "teach-me");
    assert!(mean(&h, 0) > mean(&h, 1) * 1.1, "the proposal is darker: {} {}", mean(&h, 0), mean(&h, 1));
    // The comparison lasts through a switch, and Esc ends it alone.
    for name in ["Motion", "Flow", "Focus"] {
        switch(&mut h, name);
        assert!(h.state().session().previewed().is_some(), "{name}");
        assert!(h.query_by_role_and_label(Role::Button, "Apply").is_some(), "{name}");
        shoot(&mut h, &format!("teach-{}", name.to_lowercase()));
    }
    h.key_press(Key::Escape);
    steps(&mut h, 3);
    assert!(h.state().session().previewed().is_none());
    assert_eq!(h.state().session().changesets().count(), 1, "it still waits");
    assert_eq!(h.state().session().comp().viewer, slots, "the viewer is as it was");
    click(&mut h, "Discard");
    assert_eq!(h.state().session().changesets().count(), 0);
    assert_eq!(h.state().session().comp().document(), before);
    assert_eq!(h.state().session().log().0.len(), undos);
    // Again, and this time it goes in, as one step.
    click(&mut h, "Try a change");
    click(&mut h, "Apply");
    assert_eq!(value(&h, "FinalLook", "gain"), [0.64, 0.64, 0.64, 1.0]);
    assert_eq!(h.state().session().log().0.len(), undos + 1);
    ok(&mut h, json!({"cmd": "undo"}));
    assert_eq!(h.state().session().comp().document(), before);
}

/// A change set by another client, with one command.
fn propose(h: &mut App_, label: &str, mut r: Json) -> String {
    let b = h.state_mut().receive(json!({"cmd": "changeset.begin", "label": label}), "mcp:test");
    let id = b["result"]["changeset"].as_str().unwrap().to_owned();
    r["changeset"] = json!(id);
    let out = h.state_mut().receive(r, "mcp:test");
    assert_eq!(out["ok"], json!(true), "{out}");
    steps(h, 2);
    id
}

#[test]
fn two_proposals_are_gone_through_and_only_the_one_shown_is_applied() {
    let Some(mut h) = open([1600.0, 960.0]) else { return };
    let set = |p: &str, v: f64| json!({"cmd": "param.set", "node": "AddEmbers", "param": p, "value": v, "frame": 1192});
    let one = propose(&mut h, "Softer embers", set("mix", 0.3));
    let two = propose(
        &mut h,
        "Lift the darks",
        json!({"cmd": "param.set", "node": "FinalLook", "param": "lift", "value": [0.1, 0.1, 0.1, 0.0]}),
    );
    assert!(h.query_by_label("1 of 2").is_some());
    assert!(h.query_all_by_label_contains("Softer embers").count() > 0);
    click(&mut h, "Compare");
    assert_eq!(h.state().session().previewed().unwrap().id, one);
    click(&mut h, "›");
    assert!(h.query_by_label("2 of 2").is_some());
    assert_eq!(h.state().session().previewed().unwrap().id, two, "the viewer goes with the panel");
    shoot(&mut h, "two-proposals");
    click(&mut h, "Apply");
    assert_eq!(value(&h, "FinalLook", "lift")[0], 0.1);
    let left: Vec<String> = h.state().session().changesets().map(|c| c.id.to_owned()).collect();
    assert_eq!(left, [one], "the other still waits");
    // The artist changes what it would: it says so, and isn't applied over.
    ok(&mut h, set("mix", 0.9));
    steps(&mut h, 2);
    assert!(h.query_by_label_contains("You have changed this since").is_some());
    let before = h.state().session().comp().document();
    click(&mut h, "Apply");
    assert_eq!(h.state().session().comp().document(), before);
    assert!(h.state().toasts.iter().any(|t| t.text.contains("overwrite")), "{:?}", h.state().toasts);
    click(&mut h, "Discard");
    assert_eq!(h.state().session().changesets().count(), 0);
}

#[test]
fn a_proposal_compares_with_an_empty_viewer_and_says_when_it_isnt_seen() {
    let Some(mut h) = open([1600.0, 960.0]) else { return };
    ok(&mut h, json!({"cmd": "viewer.set_slot", "slot": "1", "node": null}));
    propose(&mut h, "Bigger aura", json!({"cmd": "param.set", "node": "AuraGlow", "param": "mix", "value": 0.2}));
    let before = h.state().session().comp().document();
    click(&mut h, "Compare");
    pictures(&mut h);
    assert!(h.state().viewer.has_image(0) && h.state().viewer.has_image(1), "the end of the comp, both ways");
    assert_eq!(h.state().session().comp().document(), before, "its slot is still empty");
    // The viewer on a node it doesn't reach.
    ok(&mut h, json!({"cmd": "viewer.set_slot", "slot": "1", "node": "Embers"}));
    settle(&mut h);
    assert!(h.query_by_label_contains("which this doesn't change").is_some());
}

#[test]
fn a_lessons_answer_is_staged_and_a_nodes_guide_opens_beside_the_comp() {
    let Some(mut h) = started(Options::default(), [1600.0, 960.0]) else { return };
    h.state_mut().open_lesson("what-compositing-is");
    settle(&mut h);
    let task = h.state().lesson.as_ref().unwrap().pages.iter().position(|p| p.task).unwrap();
    h.state_mut().lesson.as_mut().unwrap().page = task;
    steps(&mut h, 2);
    assert!(h.query_by_role_and_label(Role::Button, "Show me").is_none(), "not before a try");
    click(&mut h, "Hint");
    click(&mut h, "Show me");
    let join = node_id(&h, "Comp");
    assert!(h.state().session().comp().node(join).unwrap().inputs.get("a").is_none_or(Option::is_none));
    shoot(&mut h, "lesson-answer");
    click(&mut h, "Apply");
    click(&mut h, "Check result");
    assert_eq!(h.state().lesson.as_ref().unwrap().checked.as_ref().unwrap()["done"], json!(true));

    let Some(mut h) = open([1600.0, 960.0]) else { return };
    switch(&mut h, "Focus");
    let before = h.state().session().comp().document();
    click(&mut h, "About this node");
    assert!(h.query_by_label("Node guide").is_some() && h.state().learn.on);
    shoot(&mut h, "node-guide");
    assert_eq!(h.state().session().comp().document(), before, "the comp stays open");
    click(&mut h, "Close");
    assert!(!h.state().learn.on);
}

fn keys_of(h: &App_, node: &str, param: &str) -> Vec<f64> {
    let id = node_id(h, node);
    let comp = h.state().session().comp();
    let mut f: Vec<f64> = comp.node(id).unwrap().params[param].keys().iter().map(|k| k.frame).collect();
    f.sort_by(f64::total_cmp);
    f
}

#[test]
fn motion_keys_the_track_picked_at_the_comps_own_frames() {
    let Some(mut h) = open([1600.0, 960.0]) else { return };
    switch(&mut h, "Motion");
    let gain = [1075.0, 1147.0, 1192.0, 1255.0, 1300.0];
    assert_eq!(keys_of(&h, "FinalLook", "gain"), gain);
    // With nothing touched, the selected node's animated value is the one.
    assert!(h.query_by_label("Key FinalLook.gain").is_some());
    let button = |h: &mut App_, name: &str| {
        h.get_by_role_and_label(Role::Button, name).click();
        steps(h, 2);
    };
    // From key to key.
    for (way, at) in [("Next", 1255.0), ("Next", 1300.0), ("Previous", 1255.0), ("Previous", 1192.0)] {
        button(&mut h, &format!("{way} key of FinalLook.gain"));
        assert_eq!(h.state().frame, at, "{way}");
    }
    // Another track: its node is selected, and its own keys are the ones.
    button(&mut h, "AddAura.mix track");
    assert_eq!(h.state().selection, [node_id(&h, "AddAura")]);
    settle(&mut h);
    shoot(&mut h, "motion-between");
    // 1192 is between its keys: one goes in with the value it had.
    let was = value(&h, "AddAura", "mix");
    button(&mut h, "Key AddAura.mix");
    assert_eq!(keys_of(&h, "AddAura", "mix"), [1120.0, 1192.0, 1203.0]);
    assert_eq!(value(&h, "AddAura", "mix"), was);
    // A number typed at a frame with no key makes one there.
    h.state_mut().frame = 1150.0;
    steps(&mut h, 2);
    type_into(&mut h, "Mix", "0.75");
    settle(&mut h);
    assert_eq!(keys_of(&h, "AddAura", "mix"), [1120.0, 1150.0, 1192.0, 1203.0]);
    assert_eq!(value(&h, "AddAura", "mix"), [0.75]);
    // The key there comes off again, and undo goes back over all three.
    button(&mut h, "Key AddAura.mix track");
    assert_eq!(keys_of(&h, "AddAura", "mix"), [1120.0, 1192.0, 1203.0]);
    for keys in [4, 3, 2] {
        ok(&mut h, json!({"cmd": "undo"}));
        steps(&mut h, 2);
        assert_eq!(keys_of(&h, "AddAura", "mix").len(), keys);
    }
    assert_eq!(h.state().frame, 1150.0, "undo leaves the frame");
    // The same node, value and frame in the other workspaces.
    for name in ["Focus", "Flow", "Motion"] {
        switch(&mut h, name);
        assert_eq!(h.state().selection, [node_id(&h, "AddAura")], "{name}");
        assert_eq!(h.state().frame, 1150.0, "{name}");
        assert_eq!(h.state().active(), Some((node_id(&h, "AddAura"), "mix".into())), "{name}");
    }
}

#[test]
fn the_small_curve_and_the_rulers_move_one_frame() {
    let Some(mut h) = open([1600.0, 960.0]) else { return };
    switch(&mut h, "Motion");
    shoot(&mut h, "motion-keys");
    let curve = h.get_by_label("Animation curve").rect();
    common::drag(&mut h, curve.center(), curve.right_center() - egui::vec2(6.0, 0.0));
    settle(&mut h);
    assert_eq!(h.state().frame, 1300.0);
    let ruler = h.get_by_label("Timeline ruler").rect();
    common::drag(&mut h, ruler.center(), ruler.left_center() + egui::vec2(3.0, 0.0));
    settle(&mut h);
    assert_eq!(h.state().frame, 1075.0);
    let g = value(&h, "FinalLook", "gain");
    assert!((g[0] - 0.9).abs() < 1e-6, "{g:?}");
    // Curves has the same value picked, and picks others.
    h.get_by_role_and_label(Role::Button, "Curves").click();
    steps(&mut h, 3);
    shoot(&mut h, "motion-curves");
    h.get_by_role_and_label(Role::Button, "FinalLook.gain.x curve").click();
    steps(&mut h, 2);
    assert_eq!(h.state().active(), Some((node_id(&h, "FinalLook"), "gain".into())));
}

#[test]
fn motion_has_one_ruler_and_it_comes_back_to_the_viewer() {
    let Some(mut h) = open([1600.0, 960.0]) else { return };
    let rulers = |h: &App_| {
        let has = |n: &str| h.query_by_role_and_label(Role::Slider, n).is_some();
        (has("Ruler"), has("Timeline ruler"))
    };
    assert_eq!(rulers(&h), (true, false));
    switch(&mut h, "Motion");
    steps(&mut h, 2);
    assert_eq!(rulers(&h), (false, true));
    for name in ["Play", "First frame", "Last frame"] {
        assert!(h.query_by_role_and_label(Role::Button, name).is_some(), "{name} stays with the picture");
    }
    for name in ["Frame", "In", "Out"] {
        assert!(h.query_by_label(name).is_some(), "{name} stays with the picture");
    }
    shoot(&mut h, "motion-one-ruler");
    h.state_mut().layout.hide(Pane::Layers);
    steps(&mut h, 3);
    assert_eq!(rulers(&h), (true, false));
}

#[test]
fn the_viewer_says_when_another_node_is_being_edited() {
    let Some(mut h) = open([1600.0, 960.0]) else { return };
    assert!(h.query_by_label("Editing").is_none(), "what is seen is what is edited");
    let embers = node_id(&h, "AddEmbers");
    h.state_mut().selection = vec![embers];
    steps(&mut h, 3);
    assert!(h.query_by_label("Editing").is_some());
    shoot(&mut h, "flow-editing-another");
    let bar = viewer(&h).min.y;
    let name = h.query_all_by_role_and_label(Role::Button, "AddEmbers").find(|n| n.rect().max.y <= bar);
    name.unwrap().click();
    steps(&mut h, 3);
    settle(&mut h);
    assert_eq!(h.state().session().comp().viewer.slots["1"], embers);
    assert!(h.query_by_label("Editing").is_none());
}

/// Each workspace with its picture taken, its panes there once each, and
/// its graph, viewer and properties wide enough to work in.
fn holds_up(h: &mut App_, case: &str, size: [f32; 2]) {
    for name in ["Focus", "Motion", "Flow"] {
        switch(h, name);
        shoot(h, &format!("{}-{case}", name.to_lowercase()));
        let window = Rect::from_min_size(egui::Pos2::ZERO, size.into());
        let (g, v) = (graph(h), viewer(h));
        assert!(window.contains_rect(g) && window.contains_rect(v), "{case} {name}: {g:?} {v:?}");
        assert!(g.width() > 180.0 && g.height() > 90.0, "{case} {name}: {g:?}");
        assert!(v.width() > 260.0, "{case} {name}: {v:?}");
        let panes = serde_json::to_string(&h.state().layout.place()).unwrap();
        for pane in ["graph", "viewer", "properties", "layers"] {
            assert_eq!(panes.matches(&format!("\"{pane}\"")).count(), 1, "{case} {name}: {pane} in {panes}");
        }
        let at = h.get_by_role_and_label(Role::Button, &format!("{name} workspace")).rect();
        assert!(window.contains_rect(at), "{case} {name}: {at:?}");
    }
}

#[test]
fn the_workspaces_hold_up_large_and_scaled() {
    if let Some(mut h) = open([1920.0, 1080.0]) {
        holds_up(&mut h, "1920", [1920.0, 1080.0]);
    }
    // At 150% there are fewer points in it, each bigger.
    let Some(mut h) = started(Options::default(), [1600.0, 960.0]) else { return };
    h.set_pixels_per_point(1.5);
    shot(&mut h);
    let size = [1600.0 / 1.5, 960.0 / 1.5];
    holds_up(&mut h, "150", size);
}

#[test]
fn the_workspaces_hold_up_with_long_names_a_group_and_no_pictures() {
    let Some(mut h) = open([1366.0, 768.0]) else { return };
    for (old, new) in [
        ("AuraGlow", "AuraGlow_wide_soft_halo_around_the_hero_v014"),
        ("FinalLook", "FinalLook_approved_by_the_supervisor_with_warm_highlights"),
    ] {
        ok(&mut h, json!({"cmd": "node.rename", "node": old, "name": new}));
    }
    ok(&mut h, json!({"cmd": "group.create", "nodes": ["Embers", "AddEmbers"], "name": "EmbersGroup"}));
    h.state_mut().layout.thumbnails = false;
    h.state_mut().graph.frame(Vec::new());
    settle(&mut h);
    holds_up(&mut h, "names", [1366.0, 768.0]);
}

#[test]
fn the_workspaces_hold_up_beside_a_lesson() {
    let Some(mut h) = open([1366.0, 768.0]) else { return };
    h.get_by_role_and_label(Role::Button, "Lessons").click();
    steps(&mut h, 2);
    settle(&mut h);
    assert!(h.state().learn.on);
    holds_up(&mut h, "learn", [1366.0, 768.0]);
}

#[test]
fn the_workspaces_work_from_the_keyboard() {
    let Some(mut h) = open([1366.0, 768.0]) else { return };
    let run = |h: &mut App_, text: &str| {
        h.key_press(Key::Tab);
        steps(h, 2);
        h.get_by_role_and_label(Role::TextInput, "Search").type_text(text);
        h.step();
        h.key_press(Key::Enter);
        steps(h, 3);
        settle(h);
    };
    run(&mut h, "motion workspace");
    assert_eq!(h.state().layout.current, "Motion");
    // K is for the selected node's animated value, with nothing touched.
    h.state_mut().frame = 1100.0;
    steps(&mut h, 2);
    h.key_press(Key::K);
    steps(&mut h, 2);
    assert!(keys_of(&h, "FinalLook", "gain").contains(&1100.0));
    h.key_press_modifiers(egui::Modifiers::CTRL | egui::Modifiers::COMMAND, Key::Z);
    steps(&mut h, 2);
    assert!(!keys_of(&h, "FinalLook", "gain").contains(&1100.0));
    run(&mut h, "focus workspace");
    assert_eq!(h.state().layout.current, "Focus");
    assert_eq!(h.state().selection, [node_id(&h, "FinalLook")]);
}

#[test]
fn an_agents_proposal_previews_from_the_assistant_in_every_workspace() {
    let Some(mut h) = open([1600.0, 960.0]) else { return };
    propose(&mut h, "Dimmer look", json!({"cmd": "param.set", "node": "FinalLook", "param": "mix", "value": 0.2}));
    for name in ["Focus", "Motion", "Flow"] {
        switch(&mut h, name);
        h.get_by_label("1 to review").click();
        steps(&mut h, 2);
        settle(&mut h);
        h.get_by_role_and_label(Role::Button, "Compare").click();
        steps(&mut h, 3);
        settle(&mut h);
        pictures(&mut h);
        assert!(h.state().viewer.has_image(1), "{name}");
        assert!(h.state().session().changesets().count() == 1);
        h.key_press(Key::Escape);
        steps(&mut h, 3);
        settle(&mut h);
    }
}

/// Every name in the graph is in view, over no card and over no other name.
fn names_are_clear(h: &App_, case: &str) -> Vec<String> {
    let tags = &h.state().graph.tags;
    let comp = h.state().session().comp();
    let cards: Vec<(String, Rect)> = comp
        .graph
        .nodes
        .values()
        .map(|n| (n.name.clone(), h.get_by_role_and_label(Role::Button, &n.name).rect()))
        .collect();
    for (i, (t, r)) in tags.iter().enumerate() {
        let r = r.shrink(0.5);
        assert!(graph(h).contains_rect(r), "{case}: {t} leaves the pane");
        for (n, c) in &cards {
            assert!(!c.intersects(r), "{case}: {t} {r:?} is over {n} {c:?}");
        }
        for (o, q) in &tags[i + 1..] {
            assert!(!q.shrink(0.5).intersects(r), "{case}: {t} is over {o}");
        }
    }
    tags.iter().map(|(t, _)| t.clone()).collect()
}

#[test]
fn the_names_of_wires_and_ports_cover_nothing_at_any_zoom() {
    let Some(mut h) = open([1600.0, 960.0]) else { return };
    // A branch beside a third card, and a mask from across the graph.
    let more = json!([
        {"name": "Third", "type": "blur", "pos": [170, 330], "inputs": {"in": "AuraGlow"}},
        {"name": "Held", "type": "grade", "pos": [470, 420], "inputs": {"in": "AddAura", "mask": "Embers"}},
        {"name": "Last", "type": "merge", "pos": [420, 690], "inputs": {"b": "FinalLook", "a": "Held", "mask": "Third"}}
    ]);
    ok(&mut h, json!({"cmd": "graph.build", "nodes": more}));
    let places = |h: &App_| h.state().session().comp().graph.nodes.values().map(|n| n.pos).collect::<Vec<_>>();
    let before = places(&h);
    h.hover_at(egui::pos2(900.0, 300.0));
    for pictures in [true, false] {
        if !pictures {
            h.state_mut().graph.pictures_switched = true;
        }
        h.state_mut().graph.frame(Vec::new());
        steps(&mut h, 4);
        for zoom in [0.5, 0.82, 1.0, 1.5] {
            h.state_mut().graph.zoom_to(zoom);
            steps(&mut h, 3);
            let case = format!("graph-names-{}{}", (zoom * 100.0) as u32, if pictures { "" } else { "-plain" });
            let names = names_are_clear(&h, &case);
            if zoom < 0.9 {
                assert!(names.iter().filter(|n| *n == "B").count() >= 2, "{case}: {names:?}");
            }
            shoot(&mut h, &case);
        }
    }
    assert_eq!(places(&h), before, "the nodes stay where they are");
}

#[test]
fn a_wire_under_the_pointer_is_named_and_shown_to_both_its_ends() {
    let Some(mut h) = open([1600.0, 960.0]) else { return };
    let (a, b) = ("Aura", "AuraGlow");
    let id = node_id(&h, b);
    let [from, to] = h.state().graph.wire(id, "in").unwrap();
    assert!(h.state().graph.tags.iter().all(|(t, _)| t != "in"), "a lone `in` says nothing");
    h.hover_at(from + (to - from) * 0.5);
    steps(&mut h, 3);
    assert!(h.state().graph.tags.iter().any(|(t, _)| t == "in"), "{a} to {b}");
    shoot(&mut h, "graph-wire-hover");
}

#[test]
fn the_shelf_cuts_no_button_off() {
    for size in [[1024.0, 720.0], [1366.0, 768.0], [1920.0, 1080.0]] {
        let Some(mut h) = open(size) else { return };
        for name in ["Flow", "Focus", "Motion"] {
            if name != "Flow" {
                switch(&mut h, name);
            }
            let pane = graph(&h);
            let shown: Vec<Rect> = h
                .query_all_by(|n| {
                    let mine = |l: String| l.starts_with("Add ") || l == "All nodes" || l == "Display";
                    n.role() == Role::Button && n.label().is_some_and(mine)
                })
                .map(|n| n.rect())
                .filter(|r| r.max.y <= pane.min.y && r.min.y > pane.min.y - 66.0)
                .collect();
            assert!(shown.len() > 1, "{name} {size:?} {pane:?} {shown:?}");
            for r in shown {
                assert!(r.min.x >= pane.min.x && r.max.x <= pane.max.x + 0.5, "{name} {size:?}: {r:?} {pane:?}");
            }
        }
        // What isn't on the row is in the menu.
        if h.query_by_label("All nodes").is_some() {
            h.get_by_label("All nodes").click();
            steps(&mut h, 3);
            h.get_by_label("Add Text").click();
            steps(&mut h, 3);
            assert!(h.state().session().comp().graph.nodes.values().any(|n| n.ty.is("protostar.text")));
        }
    }
}

#[test]
fn both_ends_of_a_lessons_wire_are_shown_and_the_view_comes_back() {
    for size in [[1024.0, 720.0], [1366.0, 768.0]] {
        let Some(mut h) = started(Options::default(), size) else { return };
        h.state_mut().open_lesson("what-compositing-is");
        settle(&mut h);
        let l = h.state_mut().lesson.as_mut().unwrap();
        l.page = l.pages.iter().position(|p| p.task).unwrap();
        steps(&mut h, 2);
        assert!(h.query_by_label("Step 4 of 5").is_some());
        // Looking elsewhere.
        let other = node_id(&h, "Sky");
        h.state_mut().graph.frame(vec![other]);
        settle(&mut h);
        let (zoom, sky) = (h.state().graph.zoom(), h.get_by_role_and_label(Role::Button, "Sky").rect());
        let before = h.state().session().comp().document();
        click(&mut h, "Show both nodes");
        let (from, to) = (h.get_by_label("Balloon.out").rect(), h.get_by_label("Comp.a").rect());
        let view = graph(&h);
        assert!(view.contains_rect(from) && view.contains_rect(to), "{size:?}: {from:?} {to:?} in {view:?}");
        assert!(h.state().graph.tags.iter().any(|(t, _)| t == "A"), "{size:?}: {:?}", h.state().graph.tags);
        assert_eq!(h.state().session().comp().document(), before, "the wire is the learner's to make");
        shoot(&mut h, &format!("lesson-both-{}", size[0]));
        click(&mut h, "Back to my view");
        assert!((h.state().graph.zoom() - zoom).abs() < 1e-3);
        let now = h.get_by_role_and_label(Role::Button, "Sky").rect();
        assert!((now.center() - sky.center()).length() < 1.0, "{sky:?} {now:?}");
        // Made, there is nothing left to show.
        ok(&mut h, json!({"cmd": "node.connect", "node": "Comp", "input": "a", "source": "Balloon"}));
        steps(&mut h, 2);
        assert!(h.query_by_label("Show both nodes").is_none());
    }
}

#[test]
fn asking_why_and_opening_a_lesson_leave_the_ai_policy_alone() {
    for direct in [false, true] {
        let Some(mut h) = open([1366.0, 768.0]) else { return };
        switch(&mut h, "Focus");
        let on = h.state().session().just_do_it;
        if on != direct {
            let to = if direct { "Apply automatically" } else { "Review changes" };
            h.get_by_label("AI edits").click();
            steps(&mut h, 3);
            h.get_by_label_contains(to).click();
            steps(&mut h, 3);
        }
        assert_eq!(h.state().session().just_do_it, direct);
        // What a control does is told in either, and folds away.
        assert!(h.query_by_label_contains("where the white point ends up").is_some(), "{direct}");
        click(&mut h, "Explain this control");
        assert!(h.query_by_label_contains("where the white point ends up").is_none());
        click(&mut h, "Explain this control");
        // Even with automatic edits, a change to try waits to be applied.
        let before = h.state().session().comp().document();
        click(&mut h, "Try a change");
        assert_eq!(h.state().session().comp().document(), before);
        let (card, value) = (
            h.get_by_role_and_label(Role::Button, "Apply").rect(),
            h.get_all_by_label("Reset Gain").next().unwrap().rect(),
        );
        assert!(card.max.y < value.min.y && value.max.y < 768.0, "the question and its setting: {card:?} {value:?}");
        click(&mut h, "Discard");
        h.get_by_label("AI edits").click();
        steps(&mut h, 3);
        h.key_press(Key::Escape);
        steps(&mut h, 3);
        assert_eq!(h.state().session().just_do_it, direct, "Esc from the menu");
        h.state_mut().open_lesson("what-compositing-is");
        settle(&mut h);
        assert_eq!(h.state().session().just_do_it, direct, "a lesson");
    }
}
