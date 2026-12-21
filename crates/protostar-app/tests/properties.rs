// SPDX-License-Identifier: MIT OR Apache-2.0
//! The rows of Properties (parameter-controls.md): where each part of a
//! row is at every width, and what the pointer and the keyboard do to it.

mod common;

use common::{settle, shoot, started, steps};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Pos2, Rect, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use protostar_app::{App, Options};
use serde_json::{Value as Json, json};

type App_ = Harness<'static, App>;

fn ok(h: &mut App_, r: Json) -> Json {
    let v = h.state_mut().send(r.clone());
    v.unwrap_or_else(|| panic!("{r}: {:?}", h.state().toasts))
}

/// One node in a window where Properties is `width` points wide inside.
fn with(node: Json, width: f32) -> Option<App_> {
    let mut h = started(Options::default(), [width + 900.0, 900.0])?;
    ok(&mut h, json!({"cmd": "graph.build", "nodes": [node]}));
    let id = h.state().session().comp().graph.nodes.keys().next().copied().unwrap();
    h.state_mut().selection = vec![id];
    settle(&mut h);
    to_width(&mut h, width);
    Some(h)
}

/// Sizes the window until a Properties row is `width` wide: the pane keeps
/// its share of it.
fn to_width(h: &mut App_, width: f32) {
    for _ in 0..6 {
        let now = pane(h).width();
        let size = h.ctx.content_rect().size();
        if (now - width).abs() < 0.5 {
            break;
        }
        h.set_size(vec2((size.x * width / now).round(), size.y));
        steps(h, 3);
    }
}

fn pane(h: &App_) -> Rect {
    h.state().props.rect.unwrap()
}

fn rect(h: &App_, role: Role, name: &str) -> Rect {
    h.get_by_role_and_label(role, name).rect()
}

fn value(h: &App_, param: &str) -> Json {
    let s = h.state().session();
    let node = s.comp().graph.nodes.values().next().unwrap();
    node.params.get(param).map_or(Json::Null, |v| {
        let v = serde_json::to_value(v).unwrap();
        v.get("const").cloned().unwrap_or(v)
    })
}

fn undos(h: &App_) -> usize {
    h.state().session().log().0.len()
}

fn drag(h: &mut App_, from: Pos2, by: &[Vec2], held: Modifiers) {
    h.event(egui::Event::ModifiersChanged(held));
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
    steps(h, 2);
    h.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    h.step();
}

#[test]
fn blue_screen_switches_only_the_starter_swatch() {
    let Some(mut h) = with(json!({"name":"Key","type":"keyer"}), 420.0) else { return };
    let choose = |h: &mut App_, label: &str| {
        h.get_by_role_and_label(Role::ComboBox, "Screen type").click();
        steps(h, 3);
        h.get_by_label(label).click();
        steps(h, 3);
    };
    let before = undos(&h);
    choose(&mut h, "Blue");
    assert_eq!(value(&h, "screen"), "blue");
    assert_eq!(value(&h, "screen_colour"), json!([0.1, 0.15, 0.6, 1.0]));
    assert_eq!(undos(&h), before + 1);
    choose(&mut h, "Green");
    assert_eq!(value(&h, "screen_colour"), json!([0.1, 0.6, 0.15, 1.0]));
    let sample = json!([0.02, 0.8, 0.08, 1.0]);
    let node = h.state().selected().unwrap();
    ok(&mut h, json!({"cmd":"param.set","node":node,"param":"screen_colour","value":sample}));
    steps(&mut h, 3);
    choose(&mut h, "Blue");
    assert_eq!(value(&h, "screen_colour"), sample);
    assert!(h.query_by_label_contains("Blue cannot key this sample").is_some());
}

#[test]
fn a_title_keeps_its_lines_and_spacing() {
    let Some(mut h) = with(json!({"name":"LowerThird","type":"text"}), 410.0) else { return };
    let ctrl = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
    let open = |h: &mut App_| {
        h.get_by_role_and_label(Role::Button, "Text").click();
        steps(h, 3);
    };
    let before = undos(&h);
    open(&mut h);
    h.event(egui::Event::Paste("  Ada Example\r\nHost ".into()));
    steps(&mut h, 2);
    h.key_press(Key::Enter);
    steps(&mut h, 2);
    h.event(egui::Event::Paste("Season 1".into()));
    steps(&mut h, 2);
    shoot(&mut h, "title-lines");
    h.key_press_modifiers(ctrl, Key::Enter);
    steps(&mut h, 3);
    let text = "  Ada Example\nHost \nSeason 1";
    assert_eq!(value(&h, "text"), text);
    assert_eq!(undos(&h), before + 1);
    open(&mut h);
    h.event(egui::Event::Paste("discard".into()));
    steps(&mut h, 2);
    h.key_press(Key::Escape);
    steps(&mut h, 3);
    assert_eq!(value(&h, "text"), text);
    open(&mut h);
    h.event(egui::Event::Paste("First\nSecond".into()));
    steps(&mut h, 2);
    h.get_by_label("Apply").click();
    steps(&mut h, 3);
    assert_eq!(value(&h, "text"), "First\nSecond");
    h.key_press_modifiers(ctrl, Key::Z);
    steps(&mut h, 3);
    assert_eq!(value(&h, "text"), text);
}

fn glow() -> Json {
    json!({"name": "AuraGlow", "type": "glow"})
}

#[test]
fn a_rows_parts_line_up_at_every_width() {
    for width in [280.0, 380.0, 556.0, 760.0] {
        let Some(mut h) = with(glow(), width) else { return };
        shoot(&mut h, &format!("glow-{width}"));
        let threshold = rect(&h, Role::Button, "Threshold");
        let size = rect(&h, Role::Button, "Size");
        for r in [threshold, size] {
            assert_eq!(r.size(), vec2(72.0, 26.0), "{width}: {r:?}");
        }
        assert_eq!(threshold.min.x, size.min.x, "{width}");
        let rail = h.query_by_role_and_label(Role::Slider, "Size slider").map(|n| n.rect());
        assert_eq!(rail.is_some(), width > 360.0, "{width}");
        if let Some(r) = rail {
            assert_eq!(r.min.x, size.max.x + 10.0);
            assert_eq!(r.height(), 26.0);
        }
        // Row under row, with nothing between.
        assert_eq!((size.min.y - threshold.min.y).abs() % 26.0, 0.0);
    }
}

#[test]
fn a_press_types_a_drag_scrubs_and_shift_is_fine() {
    let Some(mut h) = with(glow(), 556.0) else { return };
    let field = rect(&h, Role::Button, "Threshold");
    let start = value(&h, "threshold").as_f64().unwrap_or(0.0);
    let had = undos(&h);
    let right = [vec2(10.0, 0.0), vec2(20.0, 0.0), vec2(20.0, 0.0)];
    drag(&mut h, field.center(), &right, Modifiers::NONE);
    let far = value(&h, "threshold").as_f64().unwrap();
    assert_eq!(undos(&h), had + 1, "one drag, one undo step");
    ok(&mut h, json!({"cmd": "undo"}));
    steps(&mut h, 2);
    drag(&mut h, field.center(), &right, Modifiers::SHIFT);
    let fine = value(&h, "threshold").as_f64().unwrap();
    assert!((fine - start).abs() > 0.0 && (fine - start).abs() < (far - start).abs() / 4.0, "{fine} {far}");

    // A press selects the whole value; Escape leaves it as it was.
    let kept = value(&h, "threshold");
    h.get_by_role_and_label(Role::Button, "Threshold").click();
    steps(&mut h, 2);
    h.get_by_role_and_label(Role::TextInput, "Threshold").type_text("3");
    h.step();
    h.key_press(Key::Escape);
    steps(&mut h, 2);
    assert_eq!(value(&h, "threshold"), kept);
    // Return sends it.
    h.get_by_role_and_label(Role::Button, "Threshold").click();
    steps(&mut h, 2);
    h.get_by_role_and_label(Role::TextInput, "Threshold").type_text("0.5");
    h.step();
    h.key_press(Key::Enter);
    steps(&mut h, 2);
    assert_eq!(value(&h, "threshold"), json!(0.5));
}

#[test]
fn a_rail_reaches_both_ends_exactly_and_steps_from_the_keyboard() {
    let Some(mut h) = with(glow(), 556.0) else { return };
    let rail = rect(&h, Role::Slider, "Size slider");
    let range = {
        let s = h.state().session();
        s.registry().latest("protostar.glow").unwrap().param("size").unwrap().range.unwrap()
    };
    let had = undos(&h);
    drag(&mut h, rail.center(), &[vec2(rail.width(), 0.0)], Modifiers::NONE);
    assert_eq!(value(&h, "size").as_f64(), Some(range[1]));
    assert_eq!(undos(&h), had + 1);
    let rail = rect(&h, Role::Slider, "Size slider");
    drag(&mut h, rail.center(), &[vec2(-rail.width(), 0.0)], Modifiers::NONE);
    assert_eq!(value(&h, "size").as_f64(), Some(range[0]));
    h.get_by_role_and_label(Role::Slider, "Size slider").focus();
    steps(&mut h, 2);
    h.key_press(Key::ArrowRight);
    steps(&mut h, 2);
    let one = value(&h, "size").as_f64().unwrap();
    assert!((one - range[0] - (range[1] - range[0]) / 100.0).abs() < 1e-6, "{one}");
    assert!(h.get_by_role_and_label(Role::Slider, "Size slider").is_focused());
}

#[test]
fn a_value_past_the_rail_is_kept_and_one_past_the_limit_is_refused() {
    let Some(mut h) = with(glow(), 556.0) else { return };
    let typed = |h: &mut App_, text: &str| {
        h.get_by_role_and_label(Role::Button, "Size").click();
        steps(h, 2);
        h.get_by_role_and_label(Role::TextInput, "Size").type_text(text);
        h.step();
        h.key_press(Key::Enter);
        steps(h, 2);
    };
    typed(&mut h, "250");
    assert_eq!(value(&h, "size"), json!(250.0));
    to_width(&mut h, 380.0);
    to_width(&mut h, 700.0);
    assert_eq!(value(&h, "size"), json!(250.0), "a new width changes no value");
    shoot(&mut h, "glow-past-the-rail");
    let rev = h.state().session().rev();
    typed(&mut h, "1001");
    assert_eq!((value(&h, "size"), h.state().session().rev()), (json!(250.0), rev));
    assert!(h.query_by_role_and_label(Role::TextInput, "Size").is_some(), "what was typed is still there");
    shoot(&mut h, "glow-refused");
}

#[test]
fn a_colour_keeps_four_numbers_and_its_swatch_at_every_width() {
    for width in [280.0, 380.0, 556.0] {
        let ramp = json!({"name": "Sky", "type": "ramp"});
        let Some(mut h) = with(ramp, width) else { return };
        shoot(&mut h, &format!("ramp-{width}"));
        let names = ["Start colour R", "Start colour G", "Start colour B", "Start colour A"];
        let at = names.map(|n| rect(&h, Role::Button, n));
        let pane = pane(&h);
        for r in at {
            assert_eq!(r.size(), vec2(72.0, 26.0), "{width}");
            assert!(pane.contains_rect(r), "{width}: {r:?} in {pane:?}");
        }
        let lines = if at[3].min.y > at[0].min.y { 2 } else { 1 };
        assert_eq!(lines, if width < 500.0 { 2 } else { 1 }, "{width}");
    }
}

#[test]
fn the_shared_settings_say_what_they_are_while_they_are_closed() {
    let Some(mut h) = with(glow(), 380.0) else { return };
    let told = |h: &App_| h.get_by_role_and_label(Role::Button, "Channels & mask").value().unwrap();
    assert!(told(&h).contains("Mix 1"), "{}", told(&h));
    assert!(h.query_by_role_and_label(Role::Button, "Mix").is_none());
    ok(&mut h, json!({"cmd": "param.set", "node": "AuraGlow", "param": "mix", "value": 0.35}));
    steps(&mut h, 2);
    assert!(told(&h).contains("Mix 0.35"), "{}", told(&h));
    // The filter finds them without opening anything.
    h.get_by_role_and_label(Role::TextInput, "Filter the parameters").click();
    steps(&mut h, 2);
    h.get_by_role_and_label(Role::TextInput, "Filter the parameters").type_text("mix");
    steps(&mut h, 3);
    assert!(h.query_by_role_and_label(Role::Button, "Mix").is_some());
    // The dot puts one value back, in one step.
    let had = undos(&h);
    h.get_by_role_and_label(Role::Button, "Reset Mix").click();
    steps(&mut h, 2);
    assert_eq!((value(&h, "mix"), undos(&h)), (json!(1.0), had + 1));
}
