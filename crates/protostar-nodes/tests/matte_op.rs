// SPDX-License-Identifier: MIT OR Apache-2.0
//! MatteOp: its cases, Nuke's ChannelMerge and Invert (`nuke.json`), and
//! the data window.

use protostar_engine::Rect;
use protostar_graph::Plain;
use protostar_nodes::matte_op::{MatteOpKind, matte_op};
use protostar_nodes::testing::{Bench, run_cases};
use serde_json::Value;

#[test]
fn cases() {
    let fails = run_cases("matte-op", "protostar.matte-op@1");
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

fn nuke() -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../nodes/matte-op/tests/nuke.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The inputs of `nuke.json`, the Expression nodes' alpha at pixel `x, y`.
fn input(name: &str, x: i32, y: i32) -> f32 {
    let (cx, cy, m, lo) = match name {
        "a" => (37, 23, 18, 0.3),
        "b" => (13, 29, 17, 0.2),
        "garbage" => (7, 11, 15, 0.2),
        other => panic!("no input {other}"),
    };
    ((x * cx + y * cy) % m) as f32 / 10.0 - lo
}

/// Every sampled pixel, from the same formulas. Nuke counts y up from the
/// bottom; the inputs are made from x and y as sampled, so y serves as is.
#[test]
fn matches_nuke() {
    let doc = nuke();
    let r: Vec<i32> = doc["region"].as_array().unwrap().iter().map(|v| v.as_i64().unwrap() as i32).collect();
    let mut checked = 0;
    for case in doc["cases"].as_array().unwrap() {
        let name = case["op"].as_str().unwrap();
        let op = MatteOpKind::named(name).unwrap();
        let garbage = case["garbage"].as_bool().unwrap();
        for (j, row) in case["alpha"].as_array().unwrap().iter().enumerate() {
            for (i, want) in row.as_array().unwrap().iter().enumerate() {
                let want = want.as_f64().unwrap() as f32;
                let (x, y) = (r[0] + i as i32, r[1] + j as i32);
                let g = garbage.then(|| input("garbage", x, y));
                let got = matte_op(op, input("a", x, y), input("b", x, y), g);
                assert!((got - want).abs() <= 1e-5, "{name}, garbage {garbage}, at {x},{y}: {got}, Nuke gives {want}");
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 5 * 2 * 16 * 16);
}

/// The data window is the union of A's and B's; an invert covers the
/// format too, and the garbage matte changes nothing.
#[test]
fn the_data_window_is_a_and_bs() {
    let mut bench = Bench::new();
    let (wa, wb) = (Rect::new(4, 4, 8, 8), Rect::new(6, 2, 12, 10));
    let a = bench.matte_pattern_in("constant:16x16:0.5,0.5,0.5,0.5", wa);
    let b = bench.matte_pattern_in("constant:16x16:1,1,1,1", wb);
    let g = bench.matte_pattern_in("constant:16x16:0.5,0.5,0.5,0.5", Rect::new(0, 0, 3, 3));
    let node = bench.add("protostar.matte-op@1", Some(a));
    let info = |b: &Bench| b.engine.info(&b.request(node, 1001.0, None)).unwrap().data_window;
    assert_eq!(info(&bench), wa);
    bench.connect(node, "b", b);
    bench.connect(node, "garbage", g);
    assert_eq!(info(&bench), wa.union(&wb));
    bench.set(node, "op", Plain::from("invert")).unwrap();
    assert_eq!(info(&bench), Rect::size(16, 16));

    // Past A's window an invert gives 1; the garbage takes half in its corner.
    let out = bench.render(node, None).unwrap();
    assert_eq!(out.pixels("rgba", Rect::new(13, 13, 14, 14)), vec![[1.0; 4]]);
    assert_eq!(out.pixels("rgba", Rect::new(1, 1, 2, 2)), vec![[0.5; 4]]);
    assert_eq!(out.pixels("rgba", Rect::new(5, 5, 6, 6)), vec![[0.5; 4]]);
}
