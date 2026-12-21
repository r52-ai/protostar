// SPDX-License-Identifier: MIT OR Apache-2.0
//! Expressions in Properties (ui-design.md): typed with =, linked from one
//! parameter's label to another's, shown with what they give, refused with
//! the reason under the field, and made values again.

mod common;

use common::{app, node_id, shoot, steps, temp, type_into};
use egui::Key;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use protostar_app::layout::Pane;
use protostar_app::{App, Options};
use protostar_graph::{Id, ParamValue, Plain};
use serde_json::json;

type Win = Harness<'static, App>;

/// A Grade and a Transform, the Transform selected.
fn two(name: &str) -> Option<(Win, Id, Id)> {
    let journal = temp(name);
    std::fs::remove_dir_all(journal).unwrap();
    let mut h = app(Options::default(), [1900.0, 1100.0])?;
    h.state_mut().show_pane(Pane::Properties);
    for (i, (ty, name)) in [("grade", "Warm"), ("transform", "Shift")].into_iter().enumerate() {
        let pos = [240.0 * i as f64, 0.0];
        h.state_mut().send(json!({"cmd": "node.add", "type": format!("protostar.{ty}@1"), "name": name, "pos": pos}));
    }
    let (grade, shift) = (node_id(&h, "Warm"), node_id(&h, "Shift"));
    h.state_mut().selection = vec![shift];
    steps(&mut h, 3);
    Some((h, grade, shift))
}

fn stored(h: &Win, node: Id, param: &str) -> ParamValue {
    h.state().session().comp().node(node).unwrap().params[param].clone()
}

fn at(h: &Win, node: Id, param: &str) -> Plain {
    let app = h.state();
    app.session().comp().value_at(app.session().registry(), node, param, app.frame).unwrap()
}

fn expr(text: &str) -> ParamValue {
    ParamValue::Expr(text.into())
}

/// Picks `item` from the menu on the label `of`.
fn menu(h: &mut Win, of: &str, item: &str) {
    h.get_by_role_and_label(Role::Label, of).click_secondary();
    steps(h, 3);
    h.get_by_label_contains(item).click();
    steps(h, 3);
}

#[test]
fn typing_an_equals_sign_makes_an_expression() {
    let Some((mut h, grade, shift)) = two("typed") else { return };
    type_into(&mut h, "Rotate", "= 2 * 45");
    assert_eq!(stored(&h, shift, "rotate"), expr("2 * 45"));
    assert_eq!(at(&h, shift, "rotate"), Plain::Float(90.0));
    assert_eq!(h.query_all_by_label("90").count(), 1, "what it gives is under it");

    // A refused one stays, with the reason, and the comp as it was.
    type_into(&mut h, "Rotate expression", "= Nobody.mix");
    assert_eq!(stored(&h, shift, "rotate"), expr("2 * 45"));
    assert_eq!(h.query_all_by_label_contains("no node called Nobody").count(), 1);
    shoot(&mut h, "expression_refused");
    // Typed again where it stands.
    h.get_by_role_and_label(Role::TextInput, "Rotate expression").click();
    steps(&mut h, 2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.step();
    h.get_by_role_and_label(Role::TextInput, "Rotate expression").type_text("= Warm.mix * 10");
    h.step();
    h.key_press(Key::Enter);
    steps(&mut h, 3);
    assert_eq!(at(&h, shift, "rotate"), Plain::Float(10.0));

    // Renaming the node it reads changes the text here.
    h.state_mut().send(json!({"cmd": "node.rename", "node": grade, "name": "Look"}));
    steps(&mut h, 2);
    assert_eq!(stored(&h, shift, "rotate"), expr("Look.mix * 10"));
    shoot(&mut h, "expression");

    // A number is a value again; undo brings the expression back.
    type_into(&mut h, "Rotate expression", "12");
    assert_eq!(stored(&h, shift, "rotate"), ParamValue::constant(12.0));
    h.state_mut().send(json!({"cmd": "undo"}));
    steps(&mut h, 2);
    menu(&mut h, "Rotate", "Remove the expression");
    assert_eq!(stored(&h, shift, "rotate"), ParamValue::constant(10.0));
}

#[test]
fn one_dimension_takes_an_expression_and_keeps_it() {
    let Some((mut h, _, shift)) = two("dimension") else { return };
    type_into(&mut h, "Translate Y", "= frame - frame + 7");
    type_into(&mut h, "Translate X", "3");
    let want = ParamValue::Split(vec![ParamValue::constant(3.0), expr("frame - frame + 7")]);
    assert_eq!(stored(&h, shift, "translate"), want);
    assert_eq!(at(&h, shift, "translate"), Plain::floats([3.0, 7.0]));
    shoot(&mut h, "expression_dimension");
    // Typed over with the number it gives, it is that number.
    type_into(&mut h, "Translate Y", "7");
    let want = ParamValue::Split(vec![ParamValue::constant(3.0), ParamValue::constant(7.0)]);
    assert_eq!(stored(&h, shift, "translate"), want);
}

#[test]
fn a_label_links_to_another() {
    let Some((mut h, grade, shift)) = two("link") else { return };
    menu(&mut h, "Scale", "Copy as a link");
    h.state_mut().selection = vec![grade];
    steps(&mut h, 3);
    // One number takes a vector's first.
    h.get_by_role_and_label(Role::Button, "Channels & mask").click();
    steps(&mut h, 3);
    menu(&mut h, "Mix", "Link to Shift.scale.x");
    assert_eq!(stored(&h, grade, "mix"), expr("Shift.scale.x"));
    assert_eq!(at(&h, grade, "mix"), Plain::Float(1.0));

    // From the menu, the field opens with the value in it; Esc leaves it.
    menu(&mut h, "Offset", "Set an expression");
    h.key_press(Key::Escape);
    steps(&mut h, 3);
    assert!(matches!(stored(&h, grade, "offset"), ParamValue::Const(_)));

    // A choice can't change over time, so it isn't offered one.
    menu(&mut h, "Channels", "Set an expression");
    assert!(h.query_by_label("Channels expression").is_none());
    h.key_press(Key::Escape);
    steps(&mut h, 2);

    // What it read is removed: the row says why it has no value.
    h.state_mut().send(json!({"cmd": "node.remove", "nodes": [shift]}));
    steps(&mut h, 2);
    assert!(h.query_all_by_label_contains("no node called Shift").count() >= 1);
    shoot(&mut h, "expression_lost");
}
