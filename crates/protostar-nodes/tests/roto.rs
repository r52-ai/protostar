// SPDX-License-Identifier: MIT OR Apache-2.0
//! Roto: its cases, Nuke's Roto (`nuke.json`), and its data window.

use protostar_graph::Plain;
use protostar_graph::shape;
use protostar_nodes::roto::{Drawn, matte};
use serde_json::Value;

fn nuke() -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../nodes/roto/tests/nuke.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn drawn(shapes: &Value) -> Vec<Drawn> {
    let plain: Plain = serde_json::from_value(shapes.clone()).unwrap();
    shape::shapes(&plain).unwrap().iter().map(Drawn::new).collect()
}

/// Per case: the worst difference, the root mean square over pixels either
/// side touches, and the matte's total against Nuke's.
fn compare(case: &Value) -> (f64, f64, f64, (i32, i32)) {
    let shapes = drawn(&case["shapes"]);
    let (mut worst, mut at, mut sq, mut n, mut ours, mut theirs) = (0.0f64, (0, 0), 0.0, 0, 0.0, 0.0);
    for (y, row) in case["matte"].as_array().unwrap().iter().enumerate() {
        for (x, v) in row.as_array().unwrap().iter().enumerate() {
            let want = v.as_f64().unwrap();
            let got = matte(&shapes, x as i32, y as i32);
            let d = (got - want).abs();
            if d > worst {
                (worst, at) = (d, (x as i32, y as i32));
            }
            if got != 0.0 || want != 0.0 {
                sq += d * d;
                n += 1;
            }
            ours += got;
            theirs += want;
        }
    }
    (worst, (sq / f64::from(n.max(1))).sqrt(), ours / theirs.max(1e-9), at)
}

#[test]
fn cases() {
    let fails = protostar_nodes::testing::run_cases("roto", "protostar.roto@1");
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// Nuke's Roto on 14 cases, every pixel of a 64 × 64 format: the worst
/// difference allowed, the root mean square over the pixels either touches,
/// and how close the matte's total must be. Straight edges and feathers
/// match; curved edges differ by a little (Nuke's edge isn't exact area),
/// and three places by more, as `lesson.md` records.
#[test]
fn matches_nuke() {
    let limits: &[(&str, f64, f64, f64)] = &[
        ("square-off-the-grid", 0.19, 0.006, 0.001), // its corner pixel: Nuke 0.6, area 0.42
        ("slanted-edge", 0.004, 0.001, 0.001),
        ("circle", 0.1, 0.02, 0.005),
        ("feather-out", 0.001, 0.001, 0.001),
        ("feather-in", 0.001, 0.001, 0.001),
        ("smooth-falloff-2", 0.001, 0.001, 0.001),
        ("smooth0", 0.001, 0.001, 0.001),
        ("smooth1-falloff-half", 0.002, 0.001, 0.001),
        ("one-feather-point", 0.1, 0.005, 0.001), // the feather's thin end
        ("circle-feather", 0.015, 0.006, 0.005),
        ("l-shape-feather", 0.001, 0.001, 0.001),
        ("curves-and-corners", 0.085, 0.012, 0.006), // the feather's edge at the tightest turn
        ("opacity-and-invert", 0.001, 0.001, 0.001),
        ("two-shapes", 0.001, 0.001, 0.001),
    ];
    let doc = nuke();
    let cases = doc["cases"].as_object().unwrap();
    assert_eq!(cases.len(), limits.len());
    let mut fails = Vec::new();
    for (name, worst, rms, total) in limits {
        let (w, r, t, at) = compare(&cases[*name]);
        if w > *worst || r > *rms || (t - 1.0).abs() > *total {
            fails.push(format!("{name}: worst {w:.4} at {at:?}, rms {r:.4}, total {t:.4}"));
        }
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// The data window holds every shape and its feather, and the whole
/// format when a shape is inverted; with no shapes it is empty.
#[test]
fn the_data_window_is_the_shapes() {
    use protostar_engine::Rect;
    use protostar_nodes::testing::Bench;
    let window = |shapes: &str| {
        let mut bench = Bench::new();
        let src = bench.pattern("constant:64x64:0,0,0,1");
        let node = bench.add("protostar.roto@1", Some(src));
        bench.set(node, "shapes", serde_json::from_str(shapes).unwrap()).unwrap();
        bench.engine.info(&bench.request_output(node, "matte", 1001.0, None)).unwrap().data_window
    };
    assert_eq!(window("[]"), Rect::EMPTY);
    assert_eq!(window(r#"[{"points": [[10, 12], [30, 12], [30, 40]]}]"#), Rect::new(10, 12, 31, 41));
    // Out 4 at each side; the sharp corner at (30, 40) is bevelled, so
    // its feather reaches y = 40 + 4 × 0.58, not 44.
    assert_eq!(window(r#"[{"points": [[10, 12], [30, 12], [30, 40]], "feather": 4}]"#), Rect::new(6, 8, 35, 44));
    assert_eq!(window(r#"[{"points": [[10, 12], [30, 12], [30, 40]], "invert": true}]"#), Rect::size(64, 64));
    // Beyond the format, pixels still exist.
    assert_eq!(window(r#"[{"points": [[-10, 50], [80, 50], [80, 90]]}]"#), Rect::new(-10, 50, 81, 91));
}

/// A shape keyed at two frames with the same points moves smoothly.
#[test]
fn keyed_shapes_move_between_keys() {
    use protostar_graph::{Key, ParamValue};
    use protostar_nodes::testing::Bench;
    let mut bench = Bench::new();
    let src = bench.pattern("constant:64x64:0,0,0,1");
    let node = bench.add("protostar.roto@1", Some(src));
    let at = |x: f64| -> Plain {
        serde_json::from_str(&format!(r#"[{{"points": [[{x}, 0], [{x}, 64], [64, 64], [64, 0]]}}]"#)).unwrap()
    };
    let ids = (bench.comp.new_id(protostar_graph::IdKind::Key), bench.comp.new_id(protostar_graph::IdKind::Key));
    let keys = ParamValue::Keys(vec![Key::new(ids.0, 1001.0, at(10.0)), Key::new(ids.1, 1011.0, at(20.0))]);
    let registry = bench.registry.clone();
    bench.comp.set_param(&registry, node, "shapes", keys).unwrap();
    let edge = |frame: f64| {
        let r = bench.engine.render(&bench.request_output(node, "matte", frame, None)).unwrap();
        r.pixels("rgba", protostar_engine::Rect::new(0, 32, 64, 33)).iter().position(|p| p[3] > 0.0).unwrap()
    };
    assert_eq!(edge(1001.0), 10);
    assert_eq!(edge(1006.0), 15);
    assert_eq!(edge(1011.0), 20);
}
