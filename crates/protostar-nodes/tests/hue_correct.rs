// SPDX-License-Identifier: MIT OR Apache-2.0
use protostar_graph::curve;
use protostar_nodes::{
    hue_correct::{polar, sample, wheel},
    testing::{Bench, run_cases},
};

#[test]
fn hue_reference() {
    let errors = run_cases("hue-correct", "protostar.hue-correct@1");
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn hue_wrap_and_guard() {
    let p = [[20., 0.], [170., -1.], [340., 1.]];
    assert!((sample(&p, 359.999) - sample(&p, 0.001)).abs() < 0.001);
    for d in 0..360 {
        let h = d as f32;
        let (angle, _, _) = polar(wheel(h)).unwrap();
        assert!((angle - h).abs() < 0.001);
    }
    assert!(polar([0.5, 0.501, 0.5]).is_none());
    assert!(polar([0.; 3]).is_none());
}

#[test]
fn hue_invalid_points_never_replace_the_grade() {
    let mut b = Bench::new();
    let id = b.add("protostar.hue-correct@1", None);
    for pts in [[[0., 1.], [360., 1.]], [[0., -1.], [120., 1.]], [[10., 1.], [10., 2.]], [[-1., 1.], [60., 1.]]] {
        let before = b.comp.document();
        assert!(b.set(id, "saturation", curve::value(&pts)).is_err());
        assert_eq!(before, b.comp.document());
    }
}
