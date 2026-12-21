// SPDX-License-Identifier: MIT OR Apache-2.0
//! M1's exit, part 1: a comp built in code round-trips through its file
//! byte for byte.
//!
//! `tests/fixtures/shot1.comp` is the comp below as this build writes it. A
//! change to the file layout shows up as a failure here; if the change is
//! meant, write the fixture again with `PROTOSTAR_BLESS=1 cargo test` and
//! review the diff.

mod common;

use std::path::PathBuf;

use common::{registry, ty};
use protostar_graph::file::bak_path;
use protostar_graph::{
    Backdrop, Comp, Ease, IdKind, Interp, Key, Knob, Level, Look, LookValue, Node, ParamType, ParamValue, Plain,
    RecipeRef, Source, Target, TimeRange, UpdateMode,
};

/// Shot 1's graph, roughly, using every part of the model: settings and
/// variables, constants, keys with eases, an expression, split dimensions, a
/// time range, a disabled node, a group with inputs, an output, knobs, a look
/// and a recipe, backdrops at two levels, viewer slots and the wipe, and a
/// node and fields only a newer build knows.
fn shot1() -> Comp {
    let reg = registry();
    let mut c = Comp::with_seed(0x5107_0001);
    c.settings.fps = [24000, 1001];
    c.settings.frames.first = 1001;
    c.settings.frames.last = 1120;
    c.settings.format.width = 3840;
    c.settings.format.height = 2160;
    c.settings.variables.insert("PLATES".into(), "@SHOT/plates".into());

    let plate = c.add_node(&reg, Level::Root, &ty("test.read@1"), Some("Plate")).unwrap();
    c.set_param(&reg, plate, "path", ParamValue::constant("@PLATES/sh010.####.exr")).unwrap();
    let bg = c.add_node(&reg, Level::Root, &ty("test.read@1"), Some("Background")).unwrap();
    c.set_param(&reg, bg, "path", ParamValue::constant("@PLATES/bg010.exr")).unwrap();
    c.move_node(bg, [0.0, 160.0]).unwrap();

    // The key, as a group a recipe laid out.
    let key = c.add_node(&reg, Level::Root, &ty("protostar.group@1"), Some("GreenScreenKey")).unwrap();
    c.move_node(key, [240.0, 0.0]).unwrap();
    let inside = Level::In(key);
    let input = c.add_node(&reg, inside, &ty("protostar.input@1"), Some("plate")).unwrap();
    let core = c.add_node(&reg, inside, &ty("test.keyer@1"), Some("KeyCore")).unwrap();
    let edge = c.add_node(&reg, inside, &ty("test.keyer@1"), Some("KeyEdge")).unwrap();
    let copy = c.add_node(&reg, inside, &ty("test.copy-matte@1"), None).unwrap();
    let out = c.add_node(&reg, inside, &ty("protostar.output@1"), None).unwrap();
    for (node, x) in [(input, 0.0), (core, 200.0), (edge, 200.0), (copy, 400.0), (out, 600.0)] {
        c.move_node(node, [x, if node == edge { 120.0 } else { 0.0 }]).unwrap();
    }
    c.connect(&reg, core, "in", Source::out(input)).unwrap();
    c.connect(&reg, edge, "in", Source::out(input)).unwrap();
    c.connect(&reg, copy, "in", Source::out(input)).unwrap();
    c.connect(&reg, copy, "matte", Source { node: core, port: "matte".into() }).unwrap();
    c.connect(&reg, out, "in", Source::out(copy)).unwrap();
    c.set_param(&reg, edge, "strength", ParamValue::Expr("KeyCore.strength * 0.5".into())).unwrap();
    for (node, k) in [(input, "plate"), (core, "key_core"), (edge, "key_edge"), (copy, "copy_matte")] {
        c.node_mut(node).unwrap().recipe_key = Some(k.into());
    }
    c.add_knob(
        &reg,
        key,
        Knob {
            name: "screen_colour".into(),
            label: "Screen colour".into(),
            ty: ParamType::Colour,
            targets: vec![
                Target { node: core, param: "screen_colour".into() },
                Target { node: edge, param: "screen_colour".into() },
            ],
        },
    )
    .unwrap();
    c.add_look(
        &reg,
        key,
        Look {
            name: "Soft".into(),
            set: vec![LookValue { node: core, param: "strength".into(), value: ParamValue::constant(0.4) }],
        },
    )
    .unwrap();
    c.node_mut(key).unwrap().recipe = Some(RecipeRef { id: "protostar.green-screen-key".into(), version: 1 });
    c.add_backdrop(
        inside,
        Backdrop { label: "Core and edge".into(), rect: [180.0, -40.0, 260.0, 240.0], colour: "#2c5a48".into() },
    )
    .unwrap();
    c.connect(&reg, key, "plate", Source::out(plate)).unwrap();

    // A grade with every kind of value.
    let grade = c.add_node(&reg, Level::Root, &ty("test.grade@1"), None).unwrap();
    c.move_node(grade, [480.0, 0.0]).unwrap();
    c.connect(&reg, grade, "in", Source::out(key)).unwrap();
    let (k1, k2, k3) = (c.new_id(IdKind::Key), c.new_id(IdKind::Key), c.new_id(IdKind::Key));
    let mut first = Key::new(k1, 1001.0, Plain::floats([1.0, 1.0, 1.0, 1.0])).with_interp(Interp::Linear, Interp::Ease);
    first.ease_out = Some(Ease { influence: 0.333, speed: 0.0 });
    let mut last = Key::new(k2, 1040.5, Plain::floats([1.2, 1.1, 0.95, 1.0])).with_interp(Interp::Ease, Interp::Hold);
    last.ease_in = Some(Ease { influence: 0.5, speed: 0.01 });
    c.set_param(&reg, grade, "gain", ParamValue::Keys(vec![first, last])).unwrap();
    c.set_param(
        &reg,
        grade,
        "position",
        ParamValue::Split(vec![
            ParamValue::Keys(vec![Key::new(k3, 1001.0, 0.0).with_interp(Interp::Smooth, Interp::Smooth)]),
            ParamValue::constant(-12.25),
        ]),
    )
    .unwrap();
    c.set_param(&reg, grade, "gamma", ParamValue::constant(1.1)).unwrap();
    c.set_param(&reg, grade, "mix", ParamValue::constant(0.75)).unwrap();
    c.set_time(grade, Some(TimeRange { first: 1030, last: 1100, offset: 4 })).unwrap();

    let spare = c.add_node(&reg, Level::Root, &ty("test.grade@1"), Some("Spare")).unwrap();
    c.set_disabled(spare, true).unwrap();
    c.move_node(spare, [480.0, 200.0]).unwrap();

    c.add_backdrop(
        Level::Root,
        Backdrop { label: "Plates".into(), rect: [-40.0, -40.0, 120.0, 300.0], colour: "#3a4a6b".into() },
    )
    .unwrap();

    // A node and fields only a newer build knows: kept unchanged.
    let future = c.new_id(IdKind::Node);
    let mut node = Node::new("Future1", ty("acme.future@3"));
    node.pos = [480.0, 400.0];
    node.params.insert("glow".into(), ParamValue::constant(Plain::Int(3)));
    node.extra.insert("lanes".into(), serde_json::json!({"count": 2, "names": ["a", "b"]}));
    c.graph.nodes.insert(future, node);
    c.extra.insert("notes".into(), serde_json::json!("Keep the hair detail."));

    c.set_slot("1", Some(grade)).unwrap();
    c.set_slot("2", Some(plate)).unwrap();
    c.set_wipe("1", "2", true, 0.25).unwrap();
    c.set_update(UpdateMode::OnRelease);
    c.check_structure().unwrap();
    c
}

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/shot1.comp")
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("protostar-graph-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_comp_round_trips_through_its_text_byte_for_byte() {
    let comp = shot1();
    let text = comp.to_text();
    let back = Comp::from_text(&text).unwrap();
    assert_eq!(back.to_text(), text);
    assert_eq!(back.graph, comp.graph);
    assert_eq!(back.settings, comp.settings);
    assert_eq!(back.viewer, comp.viewer);
    assert_eq!(back.extra, comp.extra);
}

#[test]
fn the_comp_file_is_the_fixture() {
    let text = shot1().to_text();
    if std::env::var_os("PROTOSTAR_BLESS").is_some() {
        std::fs::write(fixture(), &text).unwrap();
    }
    let on_disk = std::fs::read_to_string(fixture()).unwrap();
    assert_eq!(text, on_disk, "the comp file layout changed; see this file's header");
    let reopened = Comp::from_text(&on_disk).unwrap();
    assert_eq!(reopened.to_text(), on_disk);
}

#[test]
fn saving_keeps_the_previous_file_and_reopens_to_the_same_bytes() {
    let dir = temp_dir("save");
    let path = dir.join("sh010_v001.comp");
    let mut comp = shot1();
    comp.save(&path).unwrap();
    let first = std::fs::read(&path).unwrap();
    assert_eq!(first, comp.to_text().as_bytes());
    assert!(!bak_path(&path).exists(), "nothing to back up on the first save");

    let reopened = Comp::open(&path).unwrap();
    assert_eq!(reopened.to_text().as_bytes(), first.as_slice());

    comp.settings.frames.last = 1130;
    comp.save(&path).unwrap();
    assert_eq!(std::fs::read(bak_path(&path)).unwrap(), first);
    assert_eq!(std::fs::read(&path).unwrap(), comp.to_text().as_bytes());
    let leftovers: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(leftovers.len(), 2, "only the comp and its .bak: {leftovers:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn ids_in_an_opened_comp_are_never_given_out_again() {
    let text = shot1().to_text();
    // The same seed as the comp was built with would give the same ids again.
    let mut comp = Comp::from_text_seeded(&text, 0x5107_0001).unwrap();
    let used = comp.graph.nodes.keys().copied().collect::<Vec<_>>();
    for _ in 0..64 {
        let id = comp.new_id(IdKind::Node);
        assert!(!used.contains(&id));
    }
}

#[test]
fn files_that_are_not_comps_or_are_broken_are_refused() {
    let text = shot1().to_text();
    let cases = [
        ("{}".to_string(), "format"),
        (text.replace("\"version\": 1,", "\"version\": 2,"), "newer ProtoStar"),
        (text.replacen("\"name\": \"Plate\"", "\"name\": \"Background\"", 1), "taken"),
        (text.replacen("\"name\": \"Plate\"", "\"name\": \"1Plate\"", 1), "can't be a name"),
        (text.replacen("\"type\": \"test.read@1\"", "\"type\": \"test.read\"", 1), "id@version"),
        (text.replacen("\"on\": true", "\"on\": \"yes\"", 1), "can't be read"),
    ];
    for (bad, needle) in cases {
        assert_ne!(bad, text, "the case for {needle:?} changed nothing");
        let e = Comp::from_text(&bad).unwrap_err();
        assert!(e.message.contains(needle), "{e} should mention {needle:?}");
    }
}

#[test]
fn a_connection_to_a_missing_node_is_refused_on_open() {
    let comp = shot1();
    let plate = comp.find_by_name(Level::Root, "Plate").unwrap();
    let text = comp.to_text();
    let dangling = text.replace(&format!("{{\"node\": \"{plate}\""), "{\"node\": \"n_000000\"");
    assert_ne!(dangling, text);
    let e = Comp::from_text(&dangling).unwrap_err();
    assert_eq!(e.code, protostar_graph::ErrorCode::UnknownNode);
}
