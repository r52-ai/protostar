// SPDX-License-Identifier: MIT OR Apache-2.0
//! Glow: its cases, its soft knee, and r52Glow's own pixels from Nuke.

use std::path::Path;

use protostar_engine::Rect;
use protostar_graph::Plain;
use protostar_nodes::glow::keep;
use protostar_nodes::testing::{Bench, run_cases};

#[test]
fn cases() {
    let fails = run_cases("glow", "protostar.glow@1");
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
fn the_knee_joins_nothing_to_everything_smoothly() {
    // Threshold 1, knee 0.25: nothing below 0.75, level − 1 above 1.25.
    assert_eq!(keep(0.7, 1.0, 0.25), 0.0);
    assert!((keep(2.0, 1.0, 0.25) * 2.0 - 1.0).abs() < 1e-6);
    assert!((keep(1.0, 1.0, 0.25) - 0.0625).abs() < 1e-6);
    let at = |v: f32| keep(v, 1.0, 0.25) * v;
    assert!((at(1.25 - 1e-4) - at(1.25 + 1e-4)).abs() < 1e-3);
    assert_eq!(keep(0.01, 0.0, 0.25), 1.0, "threshold 0 keeps everything");
}

#[test]
fn light_leaves_the_emitters_window_but_not_the_image() {
    let mut bench = Bench::new();
    let image = bench.pattern("constant:100x100:0.1,0.1,0.1,0.5");
    let lamp = bench.pattern("constant:100x100:4,4,4,1");
    bench.set(lamp, "window", Plain::floats([40.0, 40.0, 60.0, 60.0])).unwrap();
    let node = bench.add("protostar.glow@1", Some(image));
    bench.connect(node, "emitter", lamp);
    let out = bench.render(node, None).unwrap();
    let at = |x: i32| out.pixels("rgba", Rect::new(x, 50, x + 1, 51))[0];
    assert!(at(50)[0] > 1.0 && at(62)[0] > 0.2, "{:?} {:?}", at(50), at(62));
    assert_eq!(at(5), [0.1, 0.1, 0.1, 0.5], "past the reach");
    assert_eq!(at(50)[3], 0.5, "alpha stays");
}

/// The three passes of r52Glow's example on its own frame, sampled in Nuke
/// Indie 17.1v3 (`nodes/glow/tests/nuke_check.py`).
#[test]
fn the_bands_are_r52glows() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let glow = std::env::var("PROTOSTAR_R52GLOW").unwrap_or_else(|_| format!("{root}/testdata/r52glow"));
    let exr = format!("{glow}/examples/assets/aura_1175.exr");
    if !Path::new(&exr).exists() {
        eprintln!("skipped: no {exr}");
        return;
    }
    let text = std::fs::read_to_string(format!("{root}/nodes/glow/tests/aura_nuke_samples.txt")).unwrap();
    let samples: Vec<(i32, i32, &str, [f32; 3])> = text
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            let n = |i: usize| w[i].parse::<f32>().unwrap();
            (n(0) as i32, n(1) as i32, w[2], [n(3), n(4), n(5)])
        })
        .collect();
    assert_eq!(samples.len(), 4 * 144);

    let mut bench = Bench::new();
    let read = bench.add("protostar.read@1", None);
    bench.set(read, "path", Plain::Str(exr)).unwrap();
    bench.set(read, "colour_space", Plain::from("ACEScg")).unwrap(); // as it is
    let black = bench.pattern("constant:1920x1080:0,0,0,0");
    let passes = [
        ("core", 0.15, 3.0, 0.65, 0.7, [1.0, 1.0, 1.0]),
        ("inner", 0.35, 22.0, 0.85, 0.55, [1.0, 1.0, 1.0]),
        ("outer", 0.5, 100.0, 1.25, 0.26, [1.0, 1.2, 1.4]),
    ];
    let check = |got: &[[f32; 4]], label: &str, mix: f32| {
        for (x, y, _, want) in samples.iter().filter(|s| s.2 == label) {
            let px = got[(y * 1920 + x) as usize];
            for c in 0..3 {
                let v = px[c] * mix;
                assert!((v - want[c]).abs() < 1e-3, "{label} at {x},{y}: {v} not {}", want[c]);
            }
        }
    };
    let frame = Rect::size(1920, 1080);
    check(&bench.render(read, None).unwrap().pixels("rgba", frame), "source", 1.0);
    for (label, threshold, size, gain, mix, widths) in passes {
        let node = bench.add("protostar.glow@1", Some(black));
        bench.connect(node, "emitter", read);
        for (k, v) in [("threshold", threshold), ("size", size), ("gain", gain)] {
            bench.set(node, k, Plain::Float(v)).unwrap();
        }
        bench.set(node, "widths", Plain::floats(widths)).unwrap();
        check(&bench.render(node, None).unwrap().pixels("rgba", frame), label, mix);
    }
}
