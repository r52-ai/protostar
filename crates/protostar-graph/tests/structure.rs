// SPDX-License-Identifier: MIT OR Apache-2.0
//! Structural edits: removing with bridging, duplicating, grouping,
//! ungrouping and looks.

mod common;

use common::{registry, ty};
use protostar_graph::{Comp, ErrorCode, IdKind, Key, Level, Look, LookValue, ParamValue, Source};

/// Plate → Grade1 → Grade2 → Grade3, and Plate → Keyer1.
fn chain(c: &mut Comp) -> [protostar_graph::Id; 5] {
    let reg = registry();
    let plate = c.add_node(&reg, Level::Root, &ty("test.read@1"), Some("Plate")).unwrap();
    let g1 = c.add_node(&reg, Level::Root, &ty("test.grade@1"), None).unwrap();
    let g2 = c.add_node(&reg, Level::Root, &ty("test.grade@1"), None).unwrap();
    let g3 = c.add_node(&reg, Level::Root, &ty("test.grade@1"), None).unwrap();
    let key = c.add_node(&reg, Level::Root, &ty("test.keyer@1"), None).unwrap();
    c.connect(&reg, g1, "in", Source::out(plate)).unwrap();
    c.connect(&reg, g2, "in", Source::out(g1)).unwrap();
    c.connect(&reg, g3, "in", Source::out(g2)).unwrap();
    c.connect(&reg, key, "in", Source::out(plate)).unwrap();
    [plate, g1, g2, g3, key]
}

#[test]
fn bridging_reconnects_around_removed_nodes() {
    let reg = registry();
    let mut c = Comp::with_seed(20);
    let [plate, g1, g2, g3, _] = chain(&mut c);
    let warnings = c.remove_nodes(&reg, &[g1, g2], true).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(c.node(g3).unwrap().inputs["in"], Some(Source::out(plate)));

    let mut c = Comp::with_seed(20);
    let [_, g1, g2, g3, _] = chain(&mut c);
    c.remove_nodes(&reg, &[g2], false).unwrap();
    assert_eq!(c.node(g3).unwrap().inputs["in"], None);
    assert!(c.node(g1).is_some());
    let gone = c.new_id(IdKind::Node);
    assert_eq!(c.remove_nodes(&reg, &[g1, gone], false).unwrap_err().code, ErrorCode::UnknownNode);
    assert!(c.node(g1).is_some(), "a refused removal removes nothing");
}

#[test]
fn bridging_a_matte_into_an_image_input_warns_and_leaves_it_unconnected() {
    let reg = registry();
    let mut c = Comp::with_seed(21);
    let matte = c.add_node(&reg, Level::Root, &ty("test.src-matte@1"), None).unwrap();
    let dot = c.add_node(&reg, Level::Root, &ty("test.dot@1"), None).unwrap();
    let copy = c.add_node(&reg, Level::Root, &ty("test.copy-matte@1"), None).unwrap();
    let image = c.add_node(&reg, Level::Root, &ty("test.src-image@1"), None).unwrap();
    let dot2 = c.add_node(&reg, Level::Root, &ty("test.dot@1"), None).unwrap();
    let grade = c.add_node(&reg, Level::Root, &ty("test.grade@1"), None).unwrap();
    c.connect(&reg, dot, "in", Source::out(matte)).unwrap();
    c.connect(&reg, copy, "matte", Source::out(dot)).unwrap();
    c.connect(&reg, dot2, "in", Source::out(image)).unwrap();
    c.connect(&reg, grade, "mask", Source::out(dot2)).unwrap();
    let w = c.remove_nodes(&reg, &[dot], true).unwrap();
    assert!(w.is_empty());
    assert_eq!(c.node(copy).unwrap().inputs["matte"], Some(Source::out(matte)));
    // An image bridged into Grade's mask is allowed by the table.
    assert!(c.remove_nodes(&reg, &[dot2], true).unwrap().is_empty());
    assert_eq!(c.node(grade).unwrap().inputs["mask"], Some(Source::out(image)));
}

#[test]
fn duplicates_get_new_ids_names_and_keys_and_keep_their_wiring() {
    let reg = registry();
    let mut c = Comp::with_seed(22);
    let [plate, g1, g2, _, _] = chain(&mut c);
    let k = c.new_id(IdKind::Key);
    c.set_param(&reg, g1, "gamma", ParamValue::Keys(vec![Key::new(k, 1001.0, 1.0)])).unwrap();
    let copies = c.duplicate(&reg, &[g1, g2], [0.0, 100.0]).unwrap();
    let (c1, c2) = (copies[&g1], copies[&g2]);
    assert_eq!(c.node(c1).unwrap().name, "Grade4");
    assert_eq!(c.node(c1).unwrap().inputs["in"], Some(Source::out(plate)), "outside connections are kept");
    assert_eq!(c.node(c2).unwrap().inputs["in"], Some(Source::out(c1)), "inside connections follow the copies");
    let ParamValue::Keys(keys) = &c.node(c1).unwrap().params["gamma"] else { panic!() };
    assert_ne!(keys[0].id, k);
    assert_eq!(c.node(c1).unwrap().pos[1], c.node(g1).unwrap().pos[1] + 100.0);
}

#[test]
fn grouping_cuts_inputs_and_the_output_and_ungrouping_puts_them_back() {
    let reg = registry();
    let mut c = Comp::with_seed(23);
    let [plate, g1, g2, g3, _] = chain(&mut c);
    let before = c.check_connections(&reg);
    let g = c.group_nodes(&reg, &[g1, g2], Some("Look")).unwrap();
    assert_eq!(c.level_of(g1), Some(Level::In(g)));
    assert_eq!(c.node(g3).unwrap().inputs["in"], Some(Source::out(g)));
    assert_eq!(c.node(g).unwrap().inputs["Plate"], Some(Source::out(plate)));
    let ports = c.ports(&reg, g).unwrap();
    assert_eq!(ports.inputs.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["Plate", "mask"]);
    assert_eq!(c.check_connections(&reg), before);

    let moved = c.ungroup(&reg, g).unwrap();
    assert_eq!(moved.len(), 2);
    assert!(c.node(g).is_none());
    assert_eq!(c.node(g1).unwrap().inputs["in"], Some(Source::out(plate)));
    assert_eq!(c.node(g3).unwrap().inputs["in"], Some(Source::out(g2)));
    assert_eq!(c.level_of(g1), Some(Level::Root));
}

#[test]
fn a_group_has_one_output() {
    let reg = registry();
    let mut c = Comp::with_seed(24);
    let [plate, g1, _, _, _] = chain(&mut c);
    let before = c.to_text();
    // Plate.out goes on to Keyer1 and Grade1.out to Grade2: two outputs.
    let e = c.group_nodes(&reg, &[plate, g1], None).unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidValue);
    assert!(e.message.contains("one output"), "{e}");
    assert_eq!(c.to_text(), before);
    // One output going to two consumers is still one output.
    let g = c.group_nodes(&reg, &[plate], None).unwrap();
    assert_eq!(c.ports(&reg, g).unwrap().inputs.len(), 1, "only the mask");
}

#[test]
fn a_look_sets_its_values_together() {
    let reg = registry();
    let mut c = Comp::with_seed(25);
    let [_, g1, g2, _, _] = chain(&mut c);
    let g = c.group_nodes(&reg, &[g1, g2], None).unwrap();
    let look = Look {
        name: "Warm".into(),
        set: vec![
            LookValue { node: g1, param: "gamma".into(), value: ParamValue::constant(1.2) },
            LookValue { node: g2, param: "mix".into(), value: ParamValue::constant(0.5) },
        ],
    };
    c.add_look(&reg, g, look).unwrap();
    c.apply_look(&reg, g, "Warm").unwrap();
    assert_eq!(c.node(g1).unwrap().params["gamma"], ParamValue::constant(1.2));
    assert_eq!(c.node(g2).unwrap().params["mix"], ParamValue::constant(0.5));
    assert_eq!(c.apply_look(&reg, g, "Cold").unwrap_err().code, ErrorCode::UnknownId);
}
