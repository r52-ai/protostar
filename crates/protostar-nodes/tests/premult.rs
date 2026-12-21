// SPDX-License-Identifier: MIT OR Apache-2.0
//! Premult's own tests, beside the conformance checks, and Nuke's Premult
//! and Unpremult (`nuke.json`).

use protostar_graph::Plain;
use protostar_nodes::testing::{Bench, run_cases};

#[test]
fn cases() {
    let fails = run_cases("premult", "protostar.premult@1");
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
fn divide_then_multiply_gives_the_input_back() {
    let mut bench = Bench::new();
    let src = bench.pattern("constant:16x16:0.3,0.12,0.06,0.3");
    let divide = bench.add("protostar.premult@1", Some(src));
    bench.set(divide, "mode", Plain::from("divide")).unwrap();
    let multiply = bench.add("protostar.premult@1", Some(divide));
    let r = protostar_engine::Rect::size(16, 16);
    let back = bench.render(multiply, None).unwrap().pixels("rgba", r);
    let input = bench.render(src, None).unwrap().pixels("rgba", r);
    for (a, b) in back.iter().zip(&input) {
        assert!(a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6), "{a:?} vs {b:?}");
    }
}

#[test]
fn a_layer_with_no_alpha_anywhere_is_an_error() {
    let mut bench = Bench::new();
    let src = bench.pattern("ramp:8x8");
    let node = bench.add("protostar.premult@1", Some(src));
    bench.set(node, "layer", Plain::from("diffuse")).unwrap();
    let err = bench.render(node, None).unwrap_err().to_string();
    assert!(err.contains("diffuse"), "{err}");
}

fn nuke() -> serde_json::Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../nodes/premult/tests/nuke.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The image of `nuke.json` at pixel `x, y`: its alpha runs from −0.5 to
/// 1.5 in steps of 0.1.
fn image(x: i32, y: i32) -> [f32; 4] {
    let f = |cx: i32, cy: i32, m: i32, lo: f32| ((x * cx + y * cy) % m) as f32 / 10.0 - lo;
    [f(37, 23, 18, 0.3), f(13, 29, 17, 0.2), f(7, 11, 15, 0.0), f(19, 5, 21, 0.5)]
}

/// Every sampled pixel, through the node itself: multiply by alpha held to
/// 0..1, divide only where alpha is between 0 and 1.
#[test]
fn matches_nuke() {
    use protostar_nodes::premult::{premultiply, unpremultiply};
    let doc = nuke();
    let r: Vec<i32> = doc["region"].as_array().unwrap().iter().map(|v| v.as_i64().unwrap() as i32).collect();
    let mut checked = 0;
    for case in doc["cases"].as_array().unwrap() {
        let mode = case["mode"].as_str().unwrap();
        for (j, row) in case["rgba"].as_array().unwrap().iter().enumerate() {
            for (i, px) in row.as_array().unwrap().iter().enumerate() {
                let (x, y) = (r[0] + i as i32, r[1] + j as i32);
                let p = image(x, y);
                let a = p[3];
                for (s, want) in px.as_array().unwrap().iter().enumerate() {
                    let want = want.as_f64().unwrap() as f32;
                    let got = match (s, mode) {
                        (3, _) => a,
                        (_, "multiply") => premultiply(p[s], a),
                        _ => unpremultiply(p[s], a),
                    };
                    let e = (got - want).abs() / want.abs().max(1.0);
                    assert!(e <= 1e-5, "{mode} at {x},{y} slot {s}, alpha {a}: {got}, Nuke gives {want}");
                }
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 2 * 16 * 16);
}
