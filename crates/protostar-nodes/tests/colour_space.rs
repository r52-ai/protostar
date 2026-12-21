// SPDX-License-Identifier: MIT OR Apache-2.0
//! ColourSpace: its cases, and Nuke's OCIOColorSpace (`nuke.json`).

use protostar_engine::Rect;
use protostar_graph::Plain;
use protostar_nodes::testing::{Bench, run_cases};
use serde_json::Value;

#[test]
fn cases() {
    let fails = run_cases("colour-space", "protostar.colour-space@1");
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
fn matches_nuke() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../nodes/colour-space/tests/nuke.json");
    let doc: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let colours = doc["colours"].as_array().unwrap();
    let mut worst = 0f64;
    let mut checked = 0;
    for case in doc["cases"].as_array().unwrap() {
        let (from, to) = (case["from"].as_str().unwrap(), case["to"].as_str().unwrap());
        for (colour, want) in colours.iter().zip(case["out"].as_array().unwrap()) {
            let c: Vec<f64> = colour.as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
            let mut bench = Bench::new();
            let src = bench.pattern(&format!("constant:1x1:{},{},{},1", c[0], c[1], c[2]));
            let node = bench.add("protostar.colour-space@1", Some(src));
            bench.set(node, "from", Plain::from(from)).unwrap();
            bench.set(node, "to", Plain::from(to)).unwrap();
            let got = bench.render(node, None).unwrap().pixels("rgba", Rect::new(0, 0, 1, 1))[0];
            for (g, w) in got.iter().zip(want.as_array().unwrap()) {
                let w = w.as_f64().unwrap();
                let d = (f64::from(*g) - w).abs() / w.abs().max(1.0);
                worst = worst.max(d);
                assert!(d <= 1e-5, "{from} -> {to} of {c:?}: {got:?}, Nuke {want}");
            }
            checked += 1;
        }
    }
    eprintln!("{checked} colours within {worst:.1e} of Nuke");
    assert_eq!(checked, 72);
}

#[test]
fn the_output_says_where_it_is() {
    let mut bench = Bench::new();
    let src = bench.pattern("ramp:8x8");
    let node = bench.add("protostar.colour-space@1", Some(src));
    bench.set(node, "to", Plain::from("acescct_ap1")).unwrap();
    let info = bench.engine.info(&bench.request(node, 1001.0, None)).unwrap();
    assert_eq!(info.colour_space, "ACEScct");
    bench.set(node, "to", Plain::from("no such space")).unwrap();
    let err = bench.render(node, None).unwrap_err();
    assert!(err.to_string().contains("no such space"), "{err}");
}

/// Into a log space the layer travels as f32, its rounding being
/// multiplied when it comes back to linear; back out, it returns to half,
/// the working default; other conversions leave it as it was.
#[test]
fn log_travels_at_full_precision() {
    use protostar_engine::Precision;
    let mut bench = Bench::new();
    let src = bench.pattern("ramp:16x16");
    let to_log = bench.add("protostar.colour-space@1", Some(src));
    bench.set(to_log, "to", Plain::from("ACEScct")).unwrap();
    let back = bench.add("protostar.colour-space@1", Some(to_log));
    let to_709 = bench.add("protostar.colour-space@1", Some(src));
    bench.set(to_709, "to", Plain::from("lin_rec709")).unwrap();
    let precision = |b: &Bench, n| b.engine.info(&b.request(n, 1001.0, None)).unwrap().layer("rgba").unwrap().precision;
    assert_eq!(precision(&bench, src), Precision::Half);
    assert_eq!(precision(&bench, to_log), Precision::Float);
    assert_eq!(precision(&bench, back), Precision::Half, "ACEScct back to the working space");
    assert_eq!(precision(&bench, to_709), Precision::Half);
}
