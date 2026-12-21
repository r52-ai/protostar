// SPDX-License-Identifier: MIT OR Apache-2.0
//! Keyer: its cases, Nuke's IBKGizmo (`nuke.json`), and its two outputs
//! through the graph.

use protostar_engine::Rect;
use protostar_graph::{Plain, Source};
use protostar_nodes::keyer::KeyerParams;
use protostar_nodes::testing::{Bench, run_cases};
use serde_json::Value;

#[test]
fn cases() {
    let fails = run_cases("keyer", "protostar.keyer@1");
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

fn nuke() -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../nodes/keyer/tests/nuke.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn rgb(v: &Value) -> [f32; 3] {
    let n: Vec<f32> = v.as_array().unwrap().iter().map(|x| x.as_f64().unwrap() as f32).collect();
    [n[0], n[1], n[2]]
}

/// The case's settings, and the screen: the clean plate's colour when it
/// has one, else the screen colour.
fn params(case: &Value) -> (KeyerParams, [f32; 3]) {
    let s = &case["params"];
    let c = s.get("clean_plate").or_else(|| s.get("screen_colour")).map(rgb).unwrap();
    let f = |k: &str| s.get(k).and_then(Value::as_f64).map_or(0.5, |v| v as f32);
    let p = KeyerParams {
        screen_colour: c,
        green: s["screen"] == "green",
        red_weight: f("red_weight"),
        other_weight: f("other_weight"),
        subtract: s.get("subtract").and_then(Value::as_bool).unwrap_or(true),
        clip_black: 0.0,
        clip_white: 1.0,
    };
    (p, c)
}

#[test]
fn matches_nuke() {
    let doc = nuke();
    let plates: Vec<[f32; 3]> = doc["plates"].as_array().unwrap().iter().map(rgb).collect();
    let mut checked = 0;
    for case in doc["cases"].as_array().unwrap() {
        let (p, c) = params(case);
        for (fg, want) in plates.iter().zip(case["out"].as_array().unwrap()) {
            let want: Vec<f32> = want.as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32).collect();
            let (got_rgb, got_a) = p.key(*fg, c);
            let got = [got_rgb[0], got_rgb[1], got_rgb[2], got_a];
            for s in 0..4 {
                assert!(
                    (got[s] - want[s]).abs() <= 1e-5 * want[s].abs().max(1.0),
                    "{fg:?} with {}: {got:?}, Nuke gives {want:?}",
                    case["params"]
                );
            }
            checked += 1;
        }
    }
    assert_eq!(checked, 9 * 19);
}

/// The node, not just its maths: a clean-plate case of `nuke.json` through
/// both outputs.
#[test]
fn the_node_matches_nuke_too() {
    let doc = nuke();
    let case = doc["cases"].as_array().unwrap().iter().find(|c| c["params"].get("clean_plate").is_some()).unwrap();
    let plate = rgb(&doc["plates"][11]);
    let clean = rgb(&case["params"]["clean_plate"]);
    let want: Vec<f32> = case["out"][11].as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32).collect();

    let mut bench = Bench::new();
    let src = bench.pattern(&format!("constant:16x16:{},{},{},1.0", plate[0], plate[1], plate[2]));
    let cp = bench.pattern(&format!("constant:16x16:{},{},{},1.0", clean[0], clean[1], clean[2]));
    let keyer = bench.add("protostar.keyer@1", Some(src));
    bench.connect(keyer, "clean_plate", cp);
    bench.set(keyer, "screen", Plain::from(case["params"]["screen"].as_str().unwrap())).unwrap();
    let at = Rect::new(5, 5, 6, 6);
    let out = bench.engine.render(&bench.request(keyer, 1001.0, None)).unwrap().pixels("rgba", at)[0];
    let matte = bench.engine.render(&bench.request_output(keyer, "matte", 1001.0, None)).unwrap().pixels("rgba", at)[0];
    for s in 0..4 {
        assert!((out[s] - want[s]).abs() <= 1e-5, "out {out:?}, Nuke {want:?}");
        assert!((matte[s] - want[3]).abs() <= 1e-5, "matte {matte:?}, Nuke's alpha {}", want[3]);
    }
}

/// A wire from `matte` carries the matte, not `out`: a Grade masked by the
/// Keyer's matte changes only where the matte is.
#[test]
fn a_wire_from_the_matte_output_carries_the_matte() {
    let mut bench = Bench::new();
    let plate = bench.pattern("constant:8x8:0.2,0.4,0.1,1.0");
    let keyer = bench.add("protostar.keyer@1", Some(plate));
    let white = bench.pattern("constant:8x8:1.0,1.0,1.0,1.0");
    let grade = bench.add("protostar.grade@1", Some(white));
    bench.set(grade, "gain", Plain::floats([0.0, 0.0, 0.0, 1.0])).unwrap();
    bench.comp.connect(&bench.registry, grade, "mask", Source { node: keyer, port: "matte".into() }).unwrap();
    bench.set(grade, "mask_channel", Plain::from("red")).unwrap();
    let px = bench.render(grade, Some(Rect::new(0, 0, 1, 1))).unwrap().pixels("rgba", Rect::new(0, 0, 1, 1))[0];
    // Gain 0 through a matte of 0.4737 leaves 1 − 0.4737 of the white. Read
    // from `out`'s red (0.147) instead, it would leave 0.853.
    let kept = 1.0 - 0.47368421;
    assert!((px[0] - kept).abs() < 1e-5, "{px:?}");
}

/// `out` keeps the plate's other layers; `matte` is the one layer.
#[test]
fn other_layers_pass_through_out_and_matte_is_one_layer() {
    let mut bench = Bench::new();
    let plate = bench.pattern("constant:8x8:0.2,0.4,0.1,1.0");
    let keyer = bench.add("protostar.keyer@1", Some(plate));
    let req = bench.request(keyer, 1001.0, None);
    let input = bench.engine.info(&bench.request(plate, 1001.0, None)).unwrap();
    let out = bench.engine.info(&req).unwrap();
    assert_eq!(out.layers.len(), input.layers.len().max(1));
    assert_eq!(out.layers[0].name, "rgba");
    let matte = bench.engine.info(&bench.request_output(keyer, "matte", 1001.0, None)).unwrap();
    assert_eq!(matte.layers.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["rgba"]);
    assert!(bench.engine.info(&bench.request_output(keyer, "glow", 1001.0, None)).is_err(), "no such output");
}
