// SPDX-License-Identifier: MIT OR Apache-2.0
//! The model's edits: names, parameters, keys, removal, groups, backdrops
//! and the viewer, each refused with the command API's error code.

mod common;

use common::{registry, ty};
use protostar_graph::{
    Backdrop, Comp, ErrorCode, IdKind, Key, Knob, Level, ParamType, ParamValue, Plain, Source, Target,
};

#[test]
fn new_nodes_are_named_from_their_label_and_names_are_unique_per_level() {
    let reg = registry();
    let mut c = Comp::with_seed(10);
    let a = c.add_node(&reg, Level::Root, &ty("test.grade@1"), None).unwrap();
    let b = c.add_node(&reg, Level::Root, &ty("test.grade@1"), None).unwrap();
    let copy = c.add_node(&reg, Level::Root, &ty("test.copy-matte@1"), None).unwrap();
    assert_eq!(
        [&c.node(a).unwrap().name, &c.node(b).unwrap().name, &c.node(copy).unwrap().name],
        ["Grade1", "Grade2", "CopyMatte1"]
    );

    assert_eq!(
        c.add_node(&reg, Level::Root, &ty("test.grade@1"), Some("Grade1")).unwrap_err().code,
        ErrorCode::NameTaken
    );
    assert_eq!(c.rename(b, "Grade1").unwrap_err().code, ErrorCode::NameTaken);
    assert_eq!(c.rename(b, "2Grade").unwrap_err().code, ErrorCode::InvalidValue);
    c.rename(b, "Warm").unwrap();

    // Another level may reuse a name.
    let g = c.add_node(&reg, Level::Root, &ty("protostar.group@1"), None).unwrap();
    c.add_node(&reg, Level::In(g), &ty("test.grade@1"), Some("Grade1")).unwrap();
    assert_eq!(c.node(g).unwrap().name, "Group1");
}

#[test]
fn new_nodes_start_from_their_manifest() {
    let reg = registry();
    let mut c = Comp::with_seed(11);
    let grade = c.add_node(&reg, Level::Root, &ty("test.grade@1"), None).unwrap();
    let n = c.node(grade).unwrap();
    assert_eq!(n.params["gamma"], ParamValue::constant(1.0));
    assert_eq!(n.params["mix"], ParamValue::constant(1.0));
    assert_eq!(n.params["layer"], ParamValue::constant("rgba"));
    assert_eq!(n.inputs.keys().collect::<Vec<_>>(), ["in", "mask"]);
    assert!(n.inputs.values().all(Option::is_none));
    assert_eq!(c.add_node(&reg, Level::Root, &ty("test.grade@9"), None).unwrap_err().code, ErrorCode::UnknownType);
}

#[test]
fn parameters_are_checked_against_the_manifest() {
    let reg = registry();
    let mut c = Comp::with_seed(12);
    let grade = c.add_node(&reg, Level::Root, &ty("test.grade@1"), None).unwrap();
    let copy = c.add_node(&reg, Level::Root, &ty("test.copy-matte@1"), None).unwrap();
    let code = |c: &mut Comp, node, param: &str, v: ParamValue| c.set_param(&reg, node, param, v).unwrap_err().code;

    assert_eq!(code(&mut c, grade, "brightness", ParamValue::constant(1.0)), ErrorCode::UnknownParam);
    assert_eq!(code(&mut c, grade, "gamma", ParamValue::constant("bright")), ErrorCode::InvalidValue);
    assert_eq!(code(&mut c, grade, "gamma", ParamValue::constant(-1.0)), ErrorCode::InvalidValue, "below min");
    assert_eq!(
        code(&mut c, grade, "gain", ParamValue::constant(Plain::floats([1.0, 1.0, 1.0]))),
        ErrorCode::InvalidValue
    );
    assert_eq!(code(&mut c, grade, "mix", ParamValue::constant(1.5)), ErrorCode::InvalidValue);
    assert_eq!(
        code(&mut c, grade, "gamma", ParamValue::Split(vec![ParamValue::constant(1.0)])),
        ErrorCode::InvalidValue
    );
    let k = c.new_id(IdKind::Key);
    assert_eq!(
        code(&mut c, copy, "premultiply", ParamValue::Keys(vec![Key::new(k, 1.0, true)])),
        ErrorCode::NotAnimatable
    );
    assert_eq!(code(&mut c, copy, "premultiply", ParamValue::Expr("1".into())), ErrorCode::NotAnimatable);

    // Above the soft range is fine; an integer for a float becomes a float.
    c.set_param(&reg, grade, "gain", ParamValue::constant(Plain::floats([8.0, 8.0, 8.0, 1.0]))).unwrap();
    c.set_param(&reg, grade, "gamma", ParamValue::constant(Plain::Int(2))).unwrap();
    assert_eq!(c.node(grade).unwrap().params["gamma"], ParamValue::constant(2.0));
}

#[test]
fn keys_are_sorted_and_their_ids_are_their_own() {
    let reg = registry();
    let mut c = Comp::with_seed(13);
    let grade = c.add_node(&reg, Level::Root, &ty("test.grade@1"), None).unwrap();
    let (k1, k2) = (c.new_id(IdKind::Key), c.new_id(IdKind::Key));
    c.set_param(&reg, grade, "gamma", ParamValue::Keys(vec![Key::new(k2, 1040.0, 2.0), Key::new(k1, 1001.0, 1.0)]))
        .unwrap();
    let ParamValue::Keys(keys) = &c.node(grade).unwrap().params["gamma"] else { panic!("keys") };
    assert_eq!(keys.iter().map(|k| k.id).collect::<Vec<_>>(), [k1, k2], "in frame order");

    // The same parameter may be set again with its own keys.
    c.set_param(&reg, grade, "gamma", ParamValue::Keys(vec![Key::new(k1, 1001.0, 1.5)])).unwrap();
    // Another parameter may not take a key id that is in use.
    let e = c.set_param(&reg, grade, "mix", ParamValue::Keys(vec![Key::new(k1, 1001.0, 0.5)])).unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidValue);
    let node_id = c.new_id(IdKind::Node);
    assert!(c.set_param(&reg, grade, "mix", ParamValue::Keys(vec![Key::new(node_id, 1001.0, 0.5)])).is_err());
    let k3 = c.new_id(IdKind::Key);
    let two_on_one_frame = ParamValue::Keys(vec![Key::new(k2, 1001.0, 0.5), Key::new(k3, 1001.0, 0.6)]);
    assert!(c.set_param(&reg, grade, "mix", two_on_one_frame).is_err());
}

#[test]
fn removing_a_node_disconnects_it_everywhere() {
    let reg = registry();
    let mut c = Comp::with_seed(14);
    let read = c.add_node(&reg, Level::Root, &ty("test.read@1"), None).unwrap();
    let grade = c.add_node(&reg, Level::Root, &ty("test.grade@1"), None).unwrap();
    c.connect(&reg, grade, "in", Source::out(read)).unwrap();
    c.set_slot("1", Some(read)).unwrap();
    c.remove_node(read).unwrap();
    assert_eq!(c.node(grade).unwrap().inputs["in"], None);
    assert!(c.viewer.slots.is_empty());
    assert_eq!(c.remove_node(read).unwrap_err().code, ErrorCode::UnknownNode);

    // Inside a group: knob targets and the group's input go with the nodes.
    let g = c.add_node(&reg, Level::Root, &ty("protostar.group@1"), None).unwrap();
    let input = c.add_node(&reg, Level::In(g), &ty("protostar.input@1"), Some("plate")).unwrap();
    let inner = c.add_node(&reg, Level::In(g), &ty("test.grade@1"), None).unwrap();
    let knob = Knob {
        name: "gamma".into(),
        label: "Gamma".into(),
        ty: ParamType::Float,
        targets: vec![Target { node: inner, param: "gamma".into() }],
    };
    c.add_knob(&reg, g, knob).unwrap();
    assert!(c.node(g).unwrap().inputs.contains_key("plate"));
    c.remove_node(inner).unwrap();
    assert!(c.node(g).unwrap().knobs.is_empty(), "a knob with no targets left goes too");
    c.remove_node(input).unwrap();
    assert!(!c.node(g).unwrap().inputs.contains_key("plate"));
}

#[test]
fn renaming_a_groups_input_keeps_its_connection() {
    let reg = registry();
    let mut c = Comp::with_seed(15);
    let read = c.add_node(&reg, Level::Root, &ty("test.read@1"), None).unwrap();
    let g = c.add_node(&reg, Level::Root, &ty("protostar.group@1"), None).unwrap();
    let input = c.add_node(&reg, Level::In(g), &ty("protostar.input@1"), Some("plate")).unwrap();
    c.connect(&reg, g, "plate", Source::out(read)).unwrap();
    c.rename(input, "screen").unwrap();
    let inputs = &c.node(g).unwrap().inputs;
    assert_eq!(inputs.get("screen"), Some(&Some(Source::out(read))));
    assert!(!inputs.contains_key("plate"));
    assert_eq!(c.rename(input, "mask").unwrap_err().code, ErrorCode::InvalidValue);
}

#[test]
fn group_structure_is_enforced() {
    let reg = registry();
    let mut c = Comp::with_seed(16);
    assert_eq!(
        c.add_node(&reg, Level::Root, &ty("protostar.input@1"), None).unwrap_err().code,
        ErrorCode::InvalidValue
    );
    let g = c.add_node(&reg, Level::Root, &ty("protostar.group@1"), None).unwrap();
    assert_eq!(g.kind(), IdKind::Group);
    c.add_node(&reg, Level::In(g), &ty("protostar.output@1"), None).unwrap();
    // A second Output takes the next free port; two can't share one.
    let second = c.add_node(&reg, Level::In(g), &ty("protostar.output@1"), None).unwrap();
    let port = |c: &Comp, p: &str| c.ports(&reg, g).unwrap().output(p);
    assert!(port(&c, "out").is_some() && port(&c, "out2").is_some(), "one Output a port");
    c.set_param(&reg, second, "port", ParamValue::Const(Plain::Str("matte".into()))).unwrap();
    assert!(port(&c, "matte").is_some() && port(&c, "out2").is_none());
    let same = ParamValue::Const(Plain::Str("out".into()));
    assert_eq!(c.set_param(&reg, second, "port", same).unwrap_err().code, ErrorCode::InvalidValue);
    let bad = ParamValue::Const(Plain::Str("Not A Port".into()));
    assert_eq!(c.set_param(&reg, second, "port", bad).unwrap_err().code, ErrorCode::InvalidValue);
    let outside = c.add_node(&reg, Level::Root, &ty("test.grade@1"), None).unwrap();
    let knob = Knob {
        name: "gamma".into(),
        label: "Gamma".into(),
        ty: ParamType::Float,
        targets: vec![Target { node: outside, param: "gamma".into() }],
    };
    assert_eq!(c.add_knob(&reg, g, knob).unwrap_err().code, ErrorCode::UnknownNode);
    let inner = c.add_node(&reg, Level::In(g), &ty("test.grade@1"), None).unwrap();
    let wrong_type = Knob {
        name: "gain".into(),
        label: "Gain".into(),
        ty: ParamType::Bool,
        targets: vec![Target { node: inner, param: "gain".into() }],
    };
    assert_eq!(c.add_knob(&reg, g, wrong_type).unwrap_err().code, ErrorCode::InvalidValue);
    assert!(c.pointer(inner).starts_with(&format!("/graph/nodes/{g}/graph/nodes/")));
}

#[test]
fn backdrops_time_and_the_viewer_are_checked() {
    let reg = registry();
    let mut c = Comp::with_seed(17);
    let grade = c.add_node(&reg, Level::Root, &ty("test.grade@1"), None).unwrap();
    let ok = Backdrop { label: "Key".into(), rect: [0.0, 0.0, 100.0, 50.0], colour: "#2c5a48".into() };
    let b = c.add_backdrop(Level::Root, ok.clone()).unwrap();
    assert_eq!(b.kind(), IdKind::Backdrop);
    let bad_colour = Backdrop { colour: "green".into(), ..ok.clone() };
    assert_eq!(c.set_backdrop(b, bad_colour).unwrap_err().code, ErrorCode::InvalidValue);
    assert_eq!(c.remove_backdrop(b).unwrap(), ok);
    assert_eq!(c.remove_backdrop(b).unwrap_err().code, ErrorCode::UnknownId);

    let time = protostar_graph::TimeRange { first: 1100, last: 1030, offset: 0 };
    assert_eq!(c.set_time(grade, Some(time)).unwrap_err().code, ErrorCode::InvalidValue);
    assert_eq!(c.set_slot("10", Some(grade)).unwrap_err().code, ErrorCode::InvalidValue);
    let missing = c.new_id(IdKind::Node);
    assert_eq!(c.set_slot("3", Some(missing)).unwrap_err().code, ErrorCode::UnknownNode);
    assert_eq!(c.set_wipe("1", "2", true, 1.5).unwrap_err().code, ErrorCode::InvalidValue);
}
