// SPDX-License-Identifier: MIT OR Apache-2.0
//! Grain: its cases, Nuke's noise and Grain gizmo (`nuke.json`), and the
//! grain being a function of the pixel, the frame and the seed alone.

use protostar_engine::Rect;
use protostar_graph::Plain;
use protostar_nodes::grain::{Channel, GrainParams, LEVEL, noise_with, octaves};
use protostar_nodes::testing::{Bench, run_cases};
use serde_json::Value;

#[test]
fn cases() {
    let fails = run_cases("grain", "protostar.grain@1");
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

fn nuke() -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../nodes/grain/tests/nuke.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap()
}

fn floats(v: &Value) -> Vec<f64> {
    v.as_array().unwrap().iter().map(f).collect()
}

/// Nuke's noise() is Perlin's: given the gradients Nuke gives a cell's
/// corners, Perlin's formula gives Nuke's value inside it.
#[test]
fn the_noise_is_nukes_on_nukes_gradients() {
    let doc = nuke();
    for cell in doc["noise"].as_array().unwrap() {
        let c: Vec<i32> = floats(&cell["cell"]).iter().map(|&v| v as i32).collect();
        let at = floats(&cell["f"]);
        let gradient = |x: i32, y: i32, z: i32| {
            let key = format!("{}{}{}", x - c[0], y - c[1], z - c[2]);
            let g = floats(&cell["gradients"][&key]);
            [g[0] as f32, g[1] as f32, g[2] as f32]
        };
        let (x, y, z) =
            ((f64::from(c[0]) + at[0]) as f32, (f64::from(c[1]) + at[1]) as f32, (f64::from(c[2]) + at[2]) as f32);
        let got = noise_with(x, y, z, gradient);
        let want = f(&cell["value"]) as f32;
        assert!((got - want).abs() < 1e-5, "cell {c:?}: {got} against Nuke's {want}");
    }
}

/// Grain's formula with Nuke's own fBm in it gives Grain2's pixels: where
/// each pixel lies in the noise, how many octaves, and how the noise
/// changes the value, black, minimum and alpha included.
#[test]
fn the_formula_is_grain2s() {
    let doc = nuke();
    let (frame, seed, grey) = (f(&doc["frame"]), f(&doc["seed"]), f(&doc["grey"]) as f32);
    for px in doc["pixels"].as_array().unwrap() {
        let i = px["channel"].as_u64().unwrap() as usize;
        let mut per = [[1.0, 0.0, 0.0, 0.0, 0.0]; 3];
        per[i] = [f(&px["size"]), f(&px["irregularity"]), f(&px["intensity"]), f(&px["black"]), f(&px["minimum"])];
        let ch: Channel = GrainParams::new(1.0, true, frame, seed, per).channels[i];
        let (x, y) = (px["x"].as_i64().unwrap() as i32, px["y"].as_i64().unwrap() as i32);
        let what = format!("{} at {x},{y} channel {i}", px["settings"]);
        let (p, want) = (ch.point(x, y), floats(&px["point"]));
        // The same, less whole repeats of 256.
        for (got, want) in [p.0, p.1, p.2].iter().zip(&want) {
            let d = f64::from(*got) - want;
            assert!((d - (d / 256.0).round() * 256.0).abs() < 2e-4, "{what}: point {p:?}, Nuke's {want:?}");
        }
        assert_eq!(u64::from(ch.octaves), px["octaves"].as_u64().unwrap(), "{what}: octaves");
        let alpha = f(&px["alpha"]) as f32;
        let g = ch.apply(grey, f(&px["fbm"]) as f32, 1.0);
        let got = grey + (g - grey) * alpha;
        let want = f(&px["value"]) as f32;
        assert!((got - want).abs() < 1e-4, "{what}: {got} against Nuke's {want}");
    }
}

/// Nyquist: one octave up to 2 pixels, one more each time the size doubles.
#[test]
fn octaves_as_nuke() {
    for (size, want) in [(0.5, 1), (2.0, 1), (2.1, 2), (3.3, 2), (4.0, 2), (9.0, 2)] {
        assert_eq!(octaves(size, 2), want, "size {size}");
    }
    assert_eq!(octaves(9.0, 4), 4);
}

/// Grain on grey 0.5 at `settings`: per channel, the grain's standard
/// deviation and how alike pixels 1, 2 and 4 apart are.
fn grain_stats(settings: &Value, frame: f64, seed: f64, n: i32) -> Vec<(f64, [f64; 3])> {
    let v3 = |k: &str| floats(&settings[k]);
    let (size, irr, m) = (v3("size"), v3("irregularity"), v3("intensity"));
    let p = GrainParams::new(1.0, false, frame, seed, std::array::from_fn(|i| [size[i], irr[i], m[i], 0.0, 0.0]));
    p.channels
        .iter()
        .map(|ch| {
            let img: Vec<Vec<f64>> = (0..n)
                .map(|y| (0..n).map(|x| f64::from(ch.apply(0.5, ch.noise_at(x, y), 1.0) - 0.5)).collect())
                .collect();
            let all = img.iter().flatten();
            let count = f64::from(n * n);
            let mean = all.clone().sum::<f64>() / count;
            let var = all.map(|v| (v - mean).powi(2)).sum::<f64>() / count;
            let n = n as usize;
            let alike = [1usize, 2, 4].map(|lag| {
                let mut s = 0.0;
                for y in 0..n {
                    for x in 0..n - lag {
                        s += (img[y][x] - mean) * (img[y][x + lag] - mean);
                        s += (img[x][y] - mean) * (img[x + lag][y] - mean);
                    }
                }
                s / (2.0 * (n * (n - lag)) as f64) / var
            });
            (var.sqrt(), alike)
        })
        .collect()
}

/// The pattern isn't Nuke's (its permutation isn't copied), but the grain
/// is as strong and as coarse: for each of Nuke's six film presets, each
/// channel's standard deviation within 4% of Nuke's and its pixels as
/// alike as Nuke's to 0.06, over the same 96 × 96 pixels.
#[test]
fn the_grain_is_as_strong_and_as_coarse_as_nukes() {
    let doc = nuke();
    let (frame, seed, n) = (f(&doc["frame"]), f(&doc["seed"]), doc["size"].as_i64().unwrap() as i32);
    let mut fails = Vec::new();
    let mut ratios = Vec::new();
    for (name, preset) in doc["presets"].as_object().unwrap() {
        let ours = grain_stats(&preset["settings"], frame, seed, n);
        for (i, (sd, alike)) in ours.iter().enumerate() {
            let theirs = &preset["grain"][i];
            let ratio = sd / f(&theirs["sd"]);
            ratios.push(ratio);
            if (ratio - 1.0).abs() > 0.04 {
                fails.push(format!("{name} channel {i}: sd {sd:.4} is {ratio:.3} of Nuke's"));
            }
            for (k, (a, b)) in alike.iter().zip(floats(&theirs["alike"])).enumerate() {
                if (a - b).abs() > 0.06 {
                    fails.push(format!(
                        "{name} channel {i}: {a:.3} alike at lag {} against Nuke's {b:.3}",
                        [1, 2, 4][k]
                    ));
                }
            }
        }
    }
    let mean = ratios.iter().sum::<f64>() / ratios.len() as f64;
    assert!((mean - 1.0).abs() < 0.01, "on average {mean:.4} of Nuke's: LEVEL ({LEVEL}) is off");
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

fn grey(bench: &mut Bench) -> protostar_graph::Id {
    bench.pattern("constant:300x200:0.5,0.4,0.3,1.0")
}

/// Every pixel, across tiles, is the reference's grain at that pixel:
/// the grain is a function of the pixel, the frame and the seed alone.
#[test]
fn the_grain_is_the_pixels_whatever_the_tile() {
    let mut bench = Bench::new();
    let src = grey(&mut bench);
    let node = bench.add("protostar.grain@1", Some(src));
    let r = Rect::size(300, 200);
    let got = bench.render(node, None).unwrap().pixels("rgba", r);
    let per = std::array::from_fn(|i| [[3.3, 2.9, 2.5][i], 0.6, [0.416, 0.46, 0.85][i], 0.0, 0.0]);
    let p = GrainParams::new(1.0, true, 1001.0, 134.0, per);
    let input = [0.5f32, 0.4, 0.3];
    for (k, px) in got.iter().enumerate() {
        let (x, y) = ((k % 300) as i32, (k / 300) as i32);
        for (s, ch) in p.channels.iter().enumerate() {
            let want = ch.apply(input[s], ch.noise_at(x, y), 1.0);
            assert!((px[s] - want).abs() < 1e-6, "{x},{y} channel {s}: {} against {want}", px[s]);
        }
    }
    let part = Rect::new(37, 51, 291, 199);
    assert_eq!(
        bench.render(node, Some(part)).unwrap().pixels("rgba", part),
        bench.render(node, None).unwrap().pixels("rgba", part)
    );
}

/// A new pattern each frame and for each seed; the same one again for the
/// same frame and seed.
#[test]
fn the_grain_changes_with_the_frame_and_the_seed() {
    let mut bench = Bench::new();
    let src = grey(&mut bench);
    let node = bench.add("protostar.grain@1", Some(src));
    let r = Rect::size(300, 200);
    let at =
        |bench: &Bench, frame: f64| bench.engine.render(&bench.request(node, frame, None)).unwrap().pixels("rgba", r);
    let a = at(&bench, 1001.0);
    assert_eq!(a, at(&bench, 1001.0));
    assert_ne!(a, at(&bench, 1002.0));
    bench.set(node, "seed", Plain::Int(7)).unwrap();
    assert_ne!(a, at(&bench, 1001.0));
    // Each channel its own pattern, and the alpha untouched.
    let n: Vec<[f32; 4]> = a.iter().map(|p| [p[0] - 0.5, p[1] - 0.4, p[2] - 0.3, p[3]]).collect();
    assert!(n.iter().all(|p| p[3] == 1.0));
    let corr = |i: usize, j: usize| {
        let s: f64 = n.iter().map(|p| f64::from(p[i] * p[j])).sum();
        let (si, sj): (f64, f64) =
            (n.iter().map(|p| f64::from(p[i] * p[i])).sum(), n.iter().map(|p| f64::from(p[j] * p[j])).sum());
        s / (si * sj).sqrt()
    };
    for (i, j) in [(0, 1), (0, 2), (1, 2)] {
        assert!(corr(i, j).abs() < 0.1, "channels {i} and {j} alike: {}", corr(i, j));
    }
}

/// Through alpha: grain in proportion to alpha, none where it is 0; off,
/// grain everywhere.
#[test]
fn through_alpha_scales_the_grain_by_alpha() {
    let mut bench = Bench::new();
    let half = bench.pattern("constant:64x64:0.5,0.5,0.5,0.5");
    let node = bench.add("protostar.grain@1", Some(half));
    let r = Rect::size(64, 64);
    let through = bench.render(node, None).unwrap().pixels("rgba", r);
    bench.set(node, "through_alpha", Plain::Bool(false)).unwrap();
    let all = bench.render(node, None).unwrap().pixels("rgba", r);
    for (t, a) in through.iter().zip(&all) {
        for s in 0..3 {
            assert!(((t[s] - 0.5) * 2.0 - (a[s] - 0.5)).abs() < 1e-6, "{t:?} against {a:?}");
        }
    }
    assert!(all.iter().any(|p| (p[0] - 0.5).abs() > 0.01));
}

/// An image with no alpha can't take grain through it.
#[test]
fn through_alpha_without_alpha_is_an_error() {
    let mut bench = Bench::new();
    let src = bench.pattern("ramp:8x8");
    let node = bench.add("protostar.grain@1", Some(src));
    bench.set(node, "layer", Plain::from("diffuse")).unwrap();
    let err = bench.render(node, None).unwrap_err().to_string();
    assert!(err.contains("diffuse"), "{err}");
}
