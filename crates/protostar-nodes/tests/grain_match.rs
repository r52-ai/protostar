// SPDX-License-Identifier: MIT OR Apache-2.0
//! Known scene-linear patches, independent seeds, plus edits on real graphs.
use protostar_engine::Rect;
use protostar_graph::Plain;
use protostar_nodes::grain::{GrainParams, matching::measure, mixing};
use protostar_nodes::testing::Bench;

fn patch(n: usize, sizes: [f64; 3], strengths: [f64; 3], rho: f32, seed: f64) -> Vec<[f32; 4]> {
    let settings =
        GrainParams::new(1., false, 1045., seed, std::array::from_fn(|c| [sizes[c], 0.6, 0., strengths[c], 0.]));
    (0..n * n)
        .map(|i| {
            let (x, y) = ((i % n) as i32, (i / n) as i32);
            let values = settings.texture(x + 438, y + 61, mixing(rho));
            let slope = 0.26 + (x - y) as f32 * 0.00025;
            std::array::from_fn(|c| if c == 3 { 1. } else { slope + values[c] * strengths[c] as f32 })
        })
        .collect()
}

#[test]
fn fits_noise_over_a_ramp_across_sizes_seeds_and_channel_correlations() {
    for (side, sizes, rho, seed) in [
        (128, [3.3, 2.9, 2.5], 0., 134.),
        (128, [1.4, 2.8, 4.8], 0., 122.),
        (128, [3.4, 3.2, 3.], 0.45, 60.),
        (128, [2.5; 3], 1., 212.),
        (64, [4.2, 4., 3.9], 0.75, 5.),
        (128, [6.5, 5.8, 5.3], 0., 237.),
    ] {
        let strengths = [0.062, 0.048, 0.089];
        let source = patch(side, sizes, strengths, rho, seed);
        let fit = measure(&source, side).unwrap().profile;
        let back = measure(&patch(128, fit.size, fit.black, fit.shared as f32, 391.), 128).unwrap().profile;
        eprintln!("Input {sizes:?} r={rho} fit {fit:?}, resulting rms {:?}", back.rms);
        assert!((f64::from(rho) - fit.shared).abs() < 0.065);
        for c in 0..3 {
            assert!((fit.size[c] - sizes[c]).abs() <= 0.41);
            assert!((fit.black[c] / strengths[c] - 1.).abs() < 0.09);
            assert!((back.rms[c] / fit.rms[c] - 1.).abs() < 0.09);
        }
    }
}

#[test]
fn rejects_invalid_crops_featureless_patches_edges_and_transparency() {
    let mut p = vec![[0.2, 0.1, 0.08, 1.]; 64 * 64];
    assert!(measure(&p, 64).unwrap_err().contains("No measurable"));
    assert!(measure(&p, 128).is_err());
    for (i, pixel) in p.iter_mut().enumerate() {
        if i % 64 < 32 {
            pixel[0] = 0.7;
        }
    }
    assert!(measure(&p, 64).unwrap_err().contains("flatter"));
    p[5][0] = f32::NAN;
    assert!(measure(&p, 64).is_err());
    p[5] = [0.1, 0.2, 0.3, 0.5];
    assert!(measure(&p, 64).unwrap_err().contains("opaque"));
    let mut real = patch(64, [3.; 3], [0.04, 0., 0.02], 0.5, 20.);
    for p in &mut real {
        p[1] = 0.;
    }
    let fit = measure(&real, 64).unwrap().profile;
    assert_eq!(fit.black[1], 0.);
    assert!(fit.shared.is_finite());
}

#[test]
fn shared_noise_preserves_alpha_and_legacy_output() {
    let mut b = Bench::new();
    let input = b.pattern("constant:128x128:0.45,0.45,0.45,0.5");
    let node = b.add("protostar.grain@1", Some(input));
    let rect = Rect::size(128, 128);
    let before = b.render(node, None).unwrap().pixels("rgba", rect);
    b.set(node, "shared_grain", Plain::Float(0.)).unwrap();
    assert_eq!(before, b.render(node, None).unwrap().pixels("rgba", rect));
    b.set(node, "shared_grain", Plain::Float(1.)).unwrap();
    b.set(node, "intensity", Plain::floats([0.5; 3])).unwrap();
    let after = b.render(node, None).unwrap().pixels("rgba", rect);
    assert_ne!(before, after);
    for [r, g, b, a] in after {
        assert_eq!(r, g);
        assert_eq!(g, b);
        assert_eq!(a, 0.5);
    }
}
