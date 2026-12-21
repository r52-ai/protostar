// SPDX-License-Identifier: MIT OR Apache-2.0
//! Erode: its cases, Nuke's Erode (filter) with the box filter
//! (`nuke.json`), and a dilate growing the data window.

use protostar_engine::Rect;
use protostar_graph::Plain;
use protostar_nodes::erode::erode_at;
use protostar_nodes::testing::{Bench, run_cases};
use serde_json::Value;

#[test]
fn cases() {
    let fails = run_cases("erode", "protostar.erode@1");
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

fn nuke() -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../nodes/erode/tests/nuke.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The inputs of `nuke.json`, the Expression nodes' alpha at pixel `x, y`.
fn input(name: &str, x: i32, y: i32) -> f32 {
    match name {
        "grey" => ((x * 37 + y * 23) % 11) as f32 / 10.0,
        "box" => f32::from(u8::from((28..38).contains(&x) && (27..35).contains(&y))),
        other => panic!("no input {other}"),
    }
}

/// Every sampled pixel, from the same window rule. Nuke counts y up from
/// the bottom; the window is the same both ways up, so its y serves as is.
#[test]
fn matches_nuke() {
    let doc = nuke();
    let r: Vec<i32> = doc["region"].as_array().unwrap().iter().map(|v| v.as_i64().unwrap() as i32).collect();
    let mut checked = 0;
    for case in doc["cases"].as_array().unwrap() {
        let name = case["input"].as_str().unwrap();
        let size = case["size"].as_f64().unwrap() as f32;
        for (j, row) in case["alpha"].as_array().unwrap().iter().enumerate() {
            for (i, want) in row.as_array().unwrap().iter().enumerate() {
                let want = want.as_f64().unwrap() as f32;
                let (x, y) = (r[0] + i as i32, r[1] + j as i32);
                let got = erode_at(size, |dx, dy| input(name, x + dx, y + dy));
                assert!((got - want).abs() <= 1e-5, "{name} at size {size}, {x},{y}: {got}, Nuke gives {want}");
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 16 * 16 * 16);
}

/// The node, not just its maths: a matte filling its format doesn't grow
/// past it, and its edge repeats; one inside its format grows by the size,
/// rounded up, when dilated, and keeps its window when eroded.
#[test]
fn a_dilate_grows_the_data_window_as_nukes() {
    let mut bench = Bench::new();
    let src = bench.matte_pattern("point:16x16:15,8");
    let node = bench.add("protostar.erode@1", Some(src));
    bench.set(node, "size", Plain::Float(-1.5)).unwrap();
    let out = bench.render(node, None).unwrap();
    assert_eq!(out.info.data_window, Rect::size(16, 16));
    assert_eq!(out.pixels("rgba", Rect::new(13, 8, 16, 9)), vec![[0.5; 4], [1.0; 4], [1.0; 4]]);

    let inner = Rect::new(4, 4, 12, 12);
    let small = bench.matte_pattern_in("constant:16x16:1,1,1,1", inner);
    bench.connect(node, "in", small);
    let info = |b: &Bench| b.engine.info(&b.request(node, 1001.0, None)).unwrap().data_window;
    assert_eq!(info(&bench), inner.expand(2, 2));
    bench.set(node, "size", Plain::Float(1.5)).unwrap();
    assert_eq!(info(&bench), inner);
}
