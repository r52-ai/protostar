// SPDX-License-Identifier: MIT OR Apache-2.0
//! Saturation: its cases, and the brightness staying where it was.

use protostar_nodes::saturation::{REC709, saturate};
use protostar_nodes::testing::run_cases;

#[test]
fn cases() {
    let fails = run_cases("saturation", "protostar.saturation@1");
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
fn brightness_stays_put() {
    let luma = |c: [f32; 3]| c.iter().zip(REC709).map(|(v, w)| v * w).sum::<f32>();
    for c in [[0.2, 0.6, 0.1], [3.0, 0.0, 1.0], [0.0, 0.0, 2.0]] {
        for s in [0.0, 0.5, 1.7, 4.0] {
            assert!((luma(saturate(c, REC709, s)) - luma(c)).abs() < 1e-5, "{c:?} at {s}");
        }
    }
}
