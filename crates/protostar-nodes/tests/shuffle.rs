// SPDX-License-Identifier: MIT OR Apache-2.0
//! Shuffle: its cases, and what it does to an image's list of layers.

use protostar_engine::{Precision, Rect};
use protostar_graph::Plain;
use protostar_nodes::testing::{Bench, run_cases};

#[test]
fn cases() {
    let fails = run_cases("shuffle", "protostar.shuffle@1");
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
fn a_new_layer_is_added_and_the_rest_pass_through() {
    let mut bench = Bench::new();
    let src = bench.pattern("crypto:16x16");
    let node = bench.add("protostar.shuffle@1", Some(src));
    for (k, v) in [("from", "CryptoObject00"), ("to", "cover"), ("red", "g"), ("green", "a"), ("blue", "zero")] {
        bench.set(node, k, Plain::from(v)).unwrap();
    }
    let out = bench.render(node, None).unwrap();
    let names: Vec<&str> = out.info.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["rgba", "CryptoObject00", "cover"]);
    assert_eq!(out.info.layer("cover").unwrap().precision, Precision::Float, "as fine as where it came from");
    let at = |l: &str| out.pixels(l, Rect::new(8, 8, 9, 9))[0];
    assert_eq!(at("cover"), [0.75, 0.25, 0.0, 0.25]);
    assert_eq!(at("rgba"), [0.5, 0.4, 0.3, 1.0]);
}

#[test]
fn what_is_missing_is_named() {
    let mut bench = Bench::new();
    let src = bench.pattern("ramp:16x16");
    let node = bench.add("protostar.shuffle@1", Some(src));
    bench.set(node, "from", Plain::from("depth")).unwrap();
    let e = bench.render(node, None).unwrap_err().to_string();
    assert!(e.contains("no layer depth") && e.contains("rgba"), "{e}");
    bench.set(node, "from", Plain::from("rgba")).unwrap();
    bench.set(node, "alpha", Plain::from("copy_a")).unwrap();
    let e = bench.render(node, None).unwrap_err().to_string();
    assert!(e.contains("Copy from"), "{e}");
}
