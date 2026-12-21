// SPDX-License-Identifier: MIT OR Apache-2.0
//! Despill: its cases, the working space's luma weights, and Keep
//! brightness keeping the brightness.

use protostar_graph::Plain;
use protostar_nodes::despill::{DespillParams, Limit};
use protostar_nodes::testing::{Bench, run_cases};

#[test]
fn cases() {
    let fails = run_cases("despill", "protostar.despill@1");
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// The weights the node finds for ACEScg, the comp's default working space.
fn acescg_weights() -> [f32; 3] {
    let mut bench = Bench::new();
    let src = bench.pattern("constant:4x4:0.2,0.6,0.1,1.0");
    let node = bench.add("protostar.despill@1", Some(src));
    let plan = bench.engine.plan(&bench.request(node, 1001.0, None)).unwrap();
    let step = (0..plan.len()).find(|&s| plan.type_ref(s) == "protostar.despill@1").unwrap();
    DespillParams::from_ctx(&plan.ctx(step)).unwrap().luma
}

/// Close to ACEScg's luminance row (AP1 to XYZ at its own D60 white). The
/// weights go through OCIO's conversion to linear Rec. 709, which adapts
/// D60 to D65 (Bradford) and moves each primary's share a little: about
/// (0.2676, 0.6744, 0.0580). They still sum to 1.
#[test]
fn acescg_weights_are_near_ap1_luminance() {
    let w = acescg_weights();
    for (got, want) in w.iter().zip([0.272_228_7, 0.674_081_8, 0.053_689_5]) {
        assert!((got - want).abs() < 6e-3, "{w:?}");
    }
    assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-4, "{w:?}");
}

#[test]
fn keep_brightness_keeps_the_brightness() {
    let luma = acescg_weights();
    let y = |p: [f32; 3]| p[0] * luma[0] + p[1] * luma[1] + p[2] * luma[2];
    for green in [true, false] {
        for limit in [Limit::Average, Limit::Stronger, Limit::Weaker] {
            let p = DespillParams { green, limit, amount: 0.8, keep_brightness: true, luma };
            for px in [[0.2, 0.6, 0.1], [0.1, 0.3, 0.7], [0.5, 0.5, 0.5], [1.5, 3.0, 0.2], [-0.1, 0.4, 0.2]] {
                let out = p.apply(px);
                assert!((y(out) - y(px)).abs() < 1e-6, "{px:?} → {out:?} with {p:?}");
            }
        }
    }
}

/// The node, not just its maths: a mask limits it, as the shared controls
/// do for every colour node.
#[test]
fn a_mask_limits_it() {
    let mut bench = Bench::new();
    let src = bench.pattern("constant:8x8:0.2,0.6,0.1,1.0");
    let node = bench.add("protostar.despill@1", Some(src));
    bench.set(node, "keep_brightness", Plain::Bool(false)).unwrap();
    bench.set(node, "mix", Plain::Float(0.5)).unwrap();
    let px = bench.render(node, None).unwrap().pixels("rgba", protostar_engine::Rect::new(2, 2, 3, 3))[0];
    // Green down from 0.6 to the limit 0.15, half mixed: 0.375.
    assert!((px[1] - 0.375).abs() < 1e-6, "{px:?}");
}
