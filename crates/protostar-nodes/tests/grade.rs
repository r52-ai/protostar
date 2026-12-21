// SPDX-License-Identifier: MIT OR Apache-2.0
//! Grade: its cases, and the values Nuke's Grade gives (`nuke.json`).

use protostar_graph::Plain;
use protostar_nodes::grade::GradeParams;
use protostar_nodes::testing::{Bench, run_cases};
use serde_json::Value;

#[test]
fn cases() {
    let fails = run_cases("grade", "protostar.grade@1");
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

fn nuke() -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../nodes/grade/tests/nuke.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn params(case: &Value) -> GradeParams {
    let mut p = GradeParams::default();
    for (k, v) in case["params"].as_object().unwrap() {
        let f = v.as_f64().map(|f| f as f32);
        match (k.as_str(), f, v.as_bool()) {
            ("blackpoint", Some(f), _) => p.blackpoint = [f; 4],
            ("whitepoint", Some(f), _) => p.whitepoint = [f; 4],
            ("lift", Some(f), _) => p.lift = [f; 4],
            ("gain", Some(f), _) => p.gain = [f; 4],
            ("multiply", Some(f), _) => p.multiply = [f; 4],
            ("offset", Some(f), _) => p.offset = [f; 4],
            ("gamma", Some(f), _) => p.gamma = [f; 4],
            ("black_clamp", _, Some(b)) => p.black_clamp = b,
            ("white_clamp", _, Some(b)) => p.white_clamp = b,
            other => panic!("unknown Nuke parameter {other:?}"),
        }
    }
    p
}

#[test]
fn matches_nuke() {
    let doc = nuke();
    let inputs: Vec<f32> = doc["inputs"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32).collect();
    let mut checked = 0;
    for case in doc["cases"].as_array().unwrap() {
        let p = params(case);
        for (v, w) in inputs.iter().zip(case["red"].as_array().unwrap()) {
            let w = w.as_f64().unwrap() as f32;
            let got = p.apply(*v, 0);
            assert!((got - w).abs() <= 1e-5 * w.abs().max(1.0), "{v} gave {got}, Nuke gives {w}, with {p:?}");
            checked += 1;
        }
    }
    assert_eq!(checked, 40);
}

/// Contrast against Nuke's ColorCorrect (`contrast` in `nuke.json`): its
/// centre is 0.18, our default pivot, and below 0 it is a straight line.
/// ColorCorrect never clamps, so neither does the Grade here.
#[test]
fn contrast_matches_nuke_color_correct() {
    let doc = nuke();
    let section = &doc["contrast"];
    let inputs: Vec<f32> = section["inputs"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32).collect();
    let mut checked = 0;
    for case in section["cases"].as_array().unwrap() {
        let k = case["contrast"].as_f64().unwrap() as f32;
        let p = GradeParams { contrast: [k; 4], black_clamp: false, ..Default::default() };
        for (v, w) in inputs.iter().zip(case["red"].as_array().unwrap()) {
            let w = w.as_f64().unwrap() as f32;
            let got = p.apply(*v, 0);
            assert!((got - w).abs() <= 1e-5 * w.abs().max(1.0), "{v} at contrast {k} gave {got}, Nuke gives {w}");
            checked += 1;
        }
    }
    assert_eq!(checked, 40);
}

/// The node, not just its maths, gives Nuke's numbers.
#[test]
fn the_node_matches_nuke_too() {
    let doc = nuke();
    let case = &doc["cases"][0];
    let mut bench = Bench::new();
    let src = bench.pattern("constant:4x4:0.18,0.5,3.0,1.0");
    let grade = bench.add("protostar.grade@1", Some(src));
    for (k, v) in case["params"].as_object().unwrap() {
        let f = v.as_f64().unwrap();
        bench.set(grade, k, Plain::floats([f; 4])).unwrap();
    }
    let px = bench.render(grade, None).unwrap().pixels("rgba", protostar_engine::Rect::new(1, 1, 2, 2))[0];
    let red = case["red"].as_array().unwrap();
    let want = [red[3].as_f64().unwrap(), red[4].as_f64().unwrap(), red[7].as_f64().unwrap()];
    for c in 0..3 {
        assert!((f64::from(px[c]) - want[c]).abs() <= 1e-5 * want[c].abs().max(1.0), "{px:?} against {want:?}");
    }
    assert_eq!(px[3], 1.0, "alpha is kept by default");
}

#[test]
fn edge_values_stay_finite() {
    let flat = GradeParams { blackpoint: [0.5; 4], whitepoint: [0.5; 4], ..Default::default() };
    assert!(flat.apply(0.7, 0).is_finite());
    let hard = GradeParams { gamma: [0.0; 4], contrast: [4.0; 4], pivot: 0.0, ..Default::default() };
    for v in [0.0, 1e-6, 0.5, 1.0, 1e4] {
        assert!(hard.apply(v, 0).is_finite(), "{v}");
    }
}
