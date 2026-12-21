// SPDX-License-Identifier: MIT OR Apache-2.0
//! M1's exit, part 2: the graph refuses every connection the data model's
//! port table refuses, and refuses cycles, and a refused edit leaves the
//! comp as it was.

mod common;

use common::{registry, ty};
use protostar_graph::{Comp, ErrorCode, Level, PortType, Source};

#[test]
fn every_connection_follows_the_port_table() {
    let reg = registry();
    let mut comp = Comp::with_seed(1);
    for to in PortType::ALL {
        for from in PortType::ALL {
            let src = comp.add_node(&reg, Level::Root, &ty(&format!("test.src-{from}@1")), None).unwrap();
            let sink = comp.add_node(&reg, Level::Root, &ty(&format!("test.sink-{to}@1")), None).unwrap();
            let before = comp.to_text();
            let result = comp.connect(&reg, sink, "in", Source::out(src));
            if to.accepts(from) {
                assert!(result.is_ok(), "{from} into {to}: {result:?}");
            } else {
                let e = result.unwrap_err();
                assert_eq!(e.code, ErrorCode::PortTypeMismatch, "{from} into {to}");
                assert_eq!(comp.to_text(), before, "a refused connection changes nothing");
            }
        }
    }
}

#[test]
fn a_refusal_names_both_ports_and_their_types() {
    let reg = registry();
    let mut comp = Comp::with_seed(2);
    let plate = comp.add_node(&reg, Level::Root, &ty("test.read@1"), Some("Plate")).unwrap();
    let grade = comp.add_node(&reg, Level::Root, &ty("test.grade@1"), None).unwrap();
    let copy = comp.add_node(&reg, Level::Root, &ty("test.copy-matte@1"), None).unwrap();
    comp.connect(&reg, grade, "in", Source::out(plate)).unwrap();
    let e = comp.connect(&reg, copy, "matte", Source::out(grade)).unwrap_err();
    assert_eq!(e.code, ErrorCode::PortTypeMismatch);
    assert_eq!(e.message, "CopyMatte1.matte takes a mask or a matte; Grade1.out is an image.");
    assert_eq!(e.path.as_deref(), Some(format!("/graph/nodes/{copy}/inputs/matte").as_str()));
}

#[test]
fn a_keyers_matte_goes_where_mattes_and_masks_go() {
    let reg = registry();
    let mut comp = Comp::with_seed(3);
    let plate = comp.add_node(&reg, Level::Root, &ty("test.read@1"), None).unwrap();
    let key = comp.add_node(&reg, Level::Root, &ty("test.keyer@1"), None).unwrap();
    let copy = comp.add_node(&reg, Level::Root, &ty("test.copy-matte@1"), None).unwrap();
    let grade = comp.add_node(&reg, Level::Root, &ty("test.grade@1"), None).unwrap();
    comp.connect(&reg, key, "in", Source::out(plate)).unwrap();
    comp.connect(&reg, copy, "in", Source::out(plate)).unwrap();
    let matte = Source { node: key, port: "matte".into() };
    comp.connect(&reg, copy, "matte", matte.clone()).unwrap();
    comp.connect(&reg, grade, "mask", matte.clone()).unwrap();
    assert_eq!(comp.connect(&reg, grade, "in", matte).unwrap_err().code, ErrorCode::PortTypeMismatch);
}

#[test]
fn ports_that_dont_exist_are_refused() {
    let reg = registry();
    let mut comp = Comp::with_seed(4);
    let plate = comp.add_node(&reg, Level::Root, &ty("test.read@1"), None).unwrap();
    let grade = comp.add_node(&reg, Level::Root, &ty("test.grade@1"), None).unwrap();
    let e = comp.connect(&reg, grade, "source", Source::out(plate)).unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidValue);
    assert_eq!(e.hint.as_deref(), Some("Its inputs are in, mask."));
    let e = comp.connect(&reg, grade, "in", Source { node: plate, port: "matte".into() }).unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidValue);
    let missing = comp.new_id(protostar_graph::IdKind::Node);
    assert_eq!(comp.connect(&reg, grade, "in", Source::out(missing)).unwrap_err().code, ErrorCode::UnknownNode);
}

#[test]
fn cycles_are_refused() {
    let reg = registry();
    let mut comp = Comp::with_seed(5);
    let a = comp.add_node(&reg, Level::Root, &ty("test.grade@1"), None).unwrap();
    let b = comp.add_node(&reg, Level::Root, &ty("test.grade@1"), None).unwrap();
    let c = comp.add_node(&reg, Level::Root, &ty("test.grade@1"), None).unwrap();
    comp.connect(&reg, b, "in", Source::out(a)).unwrap();
    comp.connect(&reg, c, "in", Source::out(b)).unwrap();
    let before = comp.to_text();
    let e = comp.connect(&reg, a, "in", Source::out(c)).unwrap_err();
    assert_eq!(e.code, ErrorCode::Cycle);
    assert_eq!(comp.connect(&reg, a, "in", Source::out(a)).unwrap_err().code, ErrorCode::Cycle);
    assert_eq!(comp.to_text(), before);
}

#[test]
fn pass_through_outputs_take_the_type_of_what_comes_in() {
    let reg = registry();
    let mut comp = Comp::with_seed(6);
    let image = comp.add_node(&reg, Level::Root, &ty("test.src-image@1"), None).unwrap();
    let matte = comp.add_node(&reg, Level::Root, &ty("test.src-matte@1"), None).unwrap();
    let dot = comp.add_node(&reg, Level::Root, &ty("test.dot@1"), None).unwrap();
    let copy = comp.add_node(&reg, Level::Root, &ty("test.copy-matte@1"), None).unwrap();

    // Unconnected, the Dot's output is its input's own type, a mask.
    assert_eq!(comp.ports(&reg, dot).unwrap().output("out"), Some(PortType::Mask));
    comp.connect(&reg, dot, "in", Source::out(matte)).unwrap();
    assert_eq!(comp.ports(&reg, dot).unwrap().output("out"), Some(PortType::Matte));
    comp.connect(&reg, copy, "matte", Source::out(dot)).unwrap();

    // Feeding the Dot an image now would put an image into a matte input
    // downstream, so it is refused, and the comp is as it was.
    let before = comp.to_text();
    let e = comp.connect(&reg, dot, "in", Source::out(image)).unwrap_err();
    assert_eq!(e.code, ErrorCode::PortTypeMismatch);
    assert_eq!(e.path.as_deref(), Some(format!("/graph/nodes/{copy}/inputs/matte").as_str()));
    assert_eq!(comp.to_text(), before);
}

#[test]
fn a_groups_ports_come_from_its_input_and_output_nodes() {
    let reg = registry();
    let mut comp = Comp::with_seed(7);
    let group = comp.add_node(&reg, Level::Root, &ty("protostar.group@1"), Some("KeyCore")).unwrap();
    let inside = Level::In(group);
    let plate = comp.add_node(&reg, inside, &ty("protostar.input@1"), Some("plate")).unwrap();
    let garbage = comp.add_node(&reg, inside, &ty("protostar.input@1"), Some("garbage")).unwrap();
    comp.set_param(&reg, garbage, "type", protostar_graph::ParamValue::constant("matte")).unwrap();
    let out = comp.add_node(&reg, inside, &ty("protostar.output@1"), None).unwrap();
    comp.set_param(&reg, out, "type", protostar_graph::ParamValue::constant("matte")).unwrap();
    let key = comp.add_node(&reg, inside, &ty("test.keyer@1"), None).unwrap();
    comp.connect(&reg, key, "in", Source::out(plate)).unwrap();
    comp.connect(&reg, out, "in", Source { node: key, port: "matte".into() }).unwrap();

    let ports = comp.ports(&reg, group).unwrap();
    let inputs: Vec<(&str, PortType)> = ports.inputs.iter().map(|(n, s)| (n.as_str(), s.ty)).collect();
    assert_eq!(inputs, [("garbage", PortType::Matte), ("plate", PortType::Image), ("mask", PortType::Mask)]);
    assert_eq!(ports.output("out"), Some(PortType::Matte));

    let read = comp.add_node(&reg, Level::Root, &ty("test.read@1"), None).unwrap();
    comp.connect(&reg, group, "plate", Source::out(read)).unwrap();
    assert_eq!(comp.connect(&reg, group, "garbage", Source::out(read)).unwrap_err().code, ErrorCode::PortTypeMismatch);
    let grade = comp.add_node(&reg, Level::Root, &ty("test.grade@1"), None).unwrap();
    assert_eq!(comp.connect(&reg, grade, "in", Source::out(group)).unwrap_err().code, ErrorCode::PortTypeMismatch);

    // Inside and outside are different graphs.
    assert_eq!(comp.connect(&reg, key, "clean_plate", Source::out(read)).unwrap_err().code, ErrorCode::UnknownNode);

    // Changing the group's input type would strand the connection made to it.
    let e = comp.set_param(&reg, plate, "type", protostar_graph::ParamValue::constant("matte")).unwrap_err();
    assert_eq!(e.code, ErrorCode::PortTypeMismatch);
}

#[test]
fn nodes_of_unknown_types_are_kept_but_not_wired() {
    let reg = registry();
    let mut comp = Comp::with_seed(8);
    let grade = comp.add_node(&reg, Level::Root, &ty("test.grade@1"), None).unwrap();
    let e = comp.add_node(&reg, Level::Root, &ty("acme.future@3"), None).unwrap_err();
    assert_eq!(e.code, ErrorCode::UnknownType);

    // As a newer build would have saved it.
    let id = comp.new_id(protostar_graph::IdKind::Node);
    comp.graph.nodes.insert(id, protostar_graph::Node::new("Future1", ty("acme.future@3")));
    assert_eq!(comp.connect(&reg, grade, "in", Source::out(id)).unwrap_err().code, ErrorCode::UnknownType);
    assert!(comp.check_connections(&reg).is_empty());
}
