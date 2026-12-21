// SPDX-License-Identifier: MIT OR Apache-2.0
//! Blur: its cases, Nuke's values through the node, and the window growing.

use protostar_engine::Rect;
use protostar_graph::Plain;
use protostar_nodes::testing::{Bench, run_cases};

#[test]
fn cases() {
    let fails = run_cases("blur", "protostar.blur@1");
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// A one-pixel spike blurred across in Nuke Indie 17.1v3, from the centre
/// out (the filters' other sizes are in `protostar_nodes::blur`'s tests).
#[test]
#[allow(clippy::excessive_precision)] // the digits Nuke printed
fn a_spike_is_nukes() {
    let cases: [(&str, f64, &[f32]); 4] = [
        ("gaussian", 3.0, &[0.313_237_667, 0.230_188_012, 0.091_350_086, 0.019_577_302, 0.002_265_760_44, 0.0]),
        ("box", 4.3, &[0.232_558_131, 0.232_558_131, 0.151_162_803, 0.0]),
        ("triangle", 2.5, &[0.384_615_421, 0.230_769_232, 0.076_923_064_9, 0.0]),
        ("quadratic", 2.5, &[0.298_804_76, 0.235_059_768, 0.097_609_564_7, 0.017_928_283_7, 0.0]),
    ];
    for (filter, size, nuke) in cases {
        let mut bench = Bench::new();
        let src = bench.pattern("point:64x64:32,32");
        let node = bench.add("protostar.blur@1", Some(src));
        bench.set(node, "size", Plain::floats([size, 0.0])).unwrap();
        bench.set(node, "filter", Plain::from(filter)).unwrap();
        let row = bench.render(node, None).unwrap().pixels("rgba", Rect::new(0, 32, 64, 33));
        for (i, want) in nuke.iter().enumerate() {
            for x in [32 + i, 32 - i] {
                assert!((row[x][0] - want).abs() < 1e-6, "{filter} {size} at {i}: {} not {want}", row[x][0]);
            }
        }
    }
}

#[test]
fn the_window_grows_inside_the_format() {
    let mut bench = Bench::new();
    let src = bench.pattern("constant:64x64:1,1,1,1");
    bench.set(src, "window", Plain::floats([20.0, 20.0, 60.0, 40.0])).unwrap();
    let node = bench.add("protostar.blur@1", Some(src));
    bench.set(node, "size", Plain::floats([4.0, 2.0])).unwrap();
    let info = bench.engine.info(&bench.request(node, 1001.0, None)).unwrap();
    assert_eq!(info.data_window, Rect::new(14, 17, 64, 43));
}
