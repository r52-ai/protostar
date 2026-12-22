// SPDX-License-Identifier: MIT OR Apache-2.0
use protostar_graph::{Plain, curve};
use protostar_nodes::curves::Transfer;
use protostar_nodes::testing::{Bench, run_cases};

#[test]
fn curves_reference_cases() {
    let failures = run_cases("curves", "protostar.curves@1");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn curves_smooth_interpolation_has_no_overshoot() {
    let points = [[-1., -0.2], [0., 0.], [0.02, 0.8], [0.7, 0.8], [1., 1.], [1.001, -0.5], [4., 1.]];
    let c = Transfer::new(&points);
    for pair in points.windows(2) {
        let [[a, y], [b, z]] = [pair[0], pair[1]];
        assert_eq!(c.sample(a as f32, true, "offset"), y as f32);
        for i in 0..=128 {
            let x = (a + (b - a) * f64::from(i) / 128.) as f32;
            let out = c.sample(x, true, "offset");
            assert!((y.min(z) as f32 - 1e-6..=y.max(z) as f32 + 1e-6).contains(&out), "{x} -> {out}");
        }
    }
}

#[test]
fn curves_reject_invalid_edits_atomically() {
    let mut b = Bench::new();
    let id = b.add("protostar.curves@1", None);
    for v in [
        curve::value(&[[0., 0.]]),
        curve::value(&[[0., 0.], [0., 1.]]),
        curve::value(&[[1., 0.], [0., 1.]]),
        curve::value(&[[1., 0.], [2., f64::INFINITY]]),
        curve::value(&[[1., 0.], [2., f64::NAN]]),
        curve::value(&[[32000., 0.], [32000.00001, 1.]]),
        curve::value(&(0..=curve::MAX_POINTS).map(|i| [i as f64, 0.]).collect::<Vec<_>>()),
        Plain::floats([0., 1.]),
    ] {
        let before = b.comp.document();
        assert!(b.set(id, "master", v).is_err());
        assert_eq!(b.comp.document(), before);
    }
}
