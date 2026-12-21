// SPDX-License-Identifier: MIT OR Apache-2.0
//! Merge's own tests, beside the conformance checks.

use protostar_engine::Rect;
use protostar_graph::Plain;
use protostar_nodes::testing::{Bench, run_cases};

const MERGE: &str = "protostar.merge@1";

#[test]
fn cases() {
    let fails = run_cases("merge", MERGE);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
fn a_new_output_layer_leaves_b_alone() {
    let mut bench = Bench::new();
    let b = bench.pattern("constant:8x8:0.2,0.2,0.2,1.0");
    let a = bench.pattern("constant:8x8:0.5,0.25,0.0,0.5");
    let m = bench.add(MERGE, Some(b));
    bench.connect(m, "a", a);
    bench.set(m, "operation", Plain::from("plus")).unwrap();
    bench.set(m, "output", Plain::from("light")).unwrap();
    let out = bench.render(m, None).unwrap();
    let names: Vec<&str> = out.info.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["rgba", "light"]);
    let r = Rect::new(2, 2, 3, 3);
    assert_eq!(out.pixels("rgba", r)[0], [0.2, 0.2, 0.2, 1.0]);
    assert_eq!(out.pixels("light", r)[0], [0.7, 0.45, 0.2, 1.5]);
}

#[test]
fn the_window_is_the_union_and_a_shows_outside_b() {
    let mut bench = Bench::new();
    let b = bench.pattern("constant:64x64:0.0,0.0,1.0,1.0");
    let a = bench.pattern("constant:400x100:1.0,0.0,0.0,1.0");
    let m = bench.add(MERGE, Some(b));
    bench.connect(m, "a", a);
    let out = bench.render(m, Some(Rect::size(400, 100))).unwrap();
    assert_eq!(out.info.data_window, Rect::size(400, 100));
    assert_eq!(out.info.format.width, 64, "the format is B's");
    assert_eq!(out.pixels("rgba", Rect::new(300, 80, 301, 81))[0], [1.0, 0.0, 0.0, 1.0]);
}

#[test]
fn the_mask_limits_the_merge() {
    let mut bench = Bench::new();
    let b = bench.pattern("constant:8x8:0.0,0.0,1.0,1.0");
    let a = bench.pattern("constant:8x8:1.0,0.0,0.0,1.0");
    let mask = bench.pattern("constant:8x8:0.0,0.0,0.0,0.25");
    let m = bench.add(MERGE, Some(b));
    bench.connect(m, "a", a);
    bench.connect(m, "mask", mask);
    let px = bench.render(m, None).unwrap().pixels("rgba", Rect::new(1, 1, 2, 2))[0];
    assert_eq!(px, [0.25, 0.0, 0.75, 1.0]);
}

#[test]
fn no_b_merges_a_onto_nothing() {
    let mut bench = Bench::new();
    let a = bench.pattern("constant:8x8:0.5,0.25,0.0,0.5");
    let m = bench.add(MERGE, None);
    bench.connect(m, "a", a);
    let out = bench.render(m, None).unwrap();
    assert_eq!(out.info.data_window, Rect::size(8, 8));
    assert_eq!(out.pixels("rgba", Rect::new(0, 0, 1, 1))[0], [0.5, 0.25, 0.0, 0.5]);
}
