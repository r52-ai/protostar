// SPDX-License-Identifier: MIT OR Apache-2.0
//! Transform's own tests, beside the conformance checks: Nuke's samples,
//! and the things a move must get exactly right.

use protostar_engine::Rect;
use protostar_graph::{Id, Plain};
use protostar_nodes::resample::Filter;
use protostar_nodes::testing::{Bench, run_cases};
use protostar_nodes::transform::TransformParams;
use serde_json::Value;

const TRANSFORM: &str = "protostar.transform@1";
const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../nodes/transform/tests/nuke");
const W: usize = 32;
const H: usize = 24;

/// A Read of one of Nuke's files, taken as already in the working space.
pub fn read(bench: &mut Bench, path: &str) -> Id {
    let id = bench.add("protostar.read@1", None);
    bench.set(id, "path", Plain::Str(path.to_owned())).unwrap();
    bench.set(id, "colour_space", Plain::from("ACEScg")).unwrap();
    id
}

fn pixels(bench: &Bench, node: Id) -> Vec<[f32; 4]> {
    bench.render(node, Some(Rect::size(W as u32, H as u32))).unwrap().pixels("rgba", Rect::size(W as u32, H as u32))
}

fn pair(v: &Value) -> [f64; 2] {
    [v[0].as_f64().unwrap(), v[1].as_f64().unwrap()]
}

/// Every case, its settings turned from Nuke's (y up, centre from the
/// bottom-left) into ProtoStar's (y down, centre from the frame's centre).
fn cases() -> Vec<(String, TransformParams)> {
    let json: Value = serde_json::from_str(&std::fs::read_to_string(format!("{DIR}/cases.json")).unwrap()).unwrap();
    let d = &json["defaults"];
    json["cases"]
        .as_object()
        .unwrap()
        .iter()
        // Nuke's Sinc4 is not offered: see resample.rs.
        .filter(|(name, _)| !name.ends_with("sinc4"))
        .map(|(name, c)| {
            let get = |k: &str| if c.get(k).is_some() { &c[k] } else { &d[k] };
            let [tx, ty] = pair(get("translate"));
            let [cx, cy] = pair(get("center"));
            let p = TransformParams {
                translate: [tx, -ty],
                rotate: get("rotate").as_f64().unwrap(),
                scale: pair(get("scale")),
                skew_x: get("skewX").as_f64().unwrap(),
                skew_y: get("skewY").as_f64().unwrap(),
                center: [cx - W as f64 / 2.0, H as f64 / 2.0 - cy],
                filter: Filter::named(get("filter").as_str().unwrap()).unwrap(),
            };
            (name.clone(), p)
        })
        .collect()
}

fn set_all(bench: &mut Bench, node: Id, p: &TransformParams) {
    bench.set(node, "translate", Plain::floats(p.translate)).unwrap();
    bench.set(node, "rotate", Plain::Float(p.rotate)).unwrap();
    bench.set(node, "scale", Plain::floats(p.scale)).unwrap();
    bench.set(node, "skew_x", Plain::Float(p.skew_x)).unwrap();
    bench.set(node, "skew_y", Plain::Float(p.skew_y)).unwrap();
    bench.set(node, "center", Plain::floats(p.center)).unwrap();
    bench.set(node, "filter", Plain::from(p.filter.name())).unwrap();
}

/// Output pixels whose filter stays inside the input: at the edge Nuke
/// repeats the edge pixel where black fades in here.
fn inside(p: &TransformParams) -> Vec<bool> {
    let forward = p.matrix(W as f64, H as f64);
    let inverse = forward.inverse().unwrap();
    let f = forward.0;
    let widen = (1.0 / f[0][0].hypot(f[1][0])).max(1.0 / f[0][1].hypot(f[1][1])).max(1.0);
    let reach = p.filter.support() * widen + 1.0;
    (0..W * H)
        .map(|k| {
            let [x, y] = inverse.apply([(k % W) as f64 + 0.5, (k / W) as f64 + 0.5]);
            x > reach && y > reach && x < W as f64 - reach && y < H as f64 - reach
        })
        .collect()
}

/// A 5 × 5 box average, twice: what is left once the fine detail, where
/// filters differ, is gone.
fn smooth(data: &[f32]) -> Vec<f32> {
    let mut d = data.to_vec();
    for _ in 0..2 {
        let prev = d.clone();
        for y in 0..H {
            for x in 0..W {
                let (mut sum, mut n) = (0.0, 0.0);
                for j in y.saturating_sub(2)..(y + 3).min(H) {
                    for i in x.saturating_sub(2)..(x + 3).min(W) {
                        sum += prev[j * W + i];
                        n += 1.0;
                    }
                }
                d[y * W + x] = sum / n;
            }
        }
    }
    d
}

/// Transform matches Nuke's, case by case (`tests/nuke_check.py` made the
/// files): moves, scales up and by halves, skews, turns and the cubic
/// filters to float precision. Three things come close rather than exact,
/// within 1% of the brightest value (4): shrinking by other amounts, where
/// Nuke's widened filter differs a little; Mitchell and the Lanczos
/// filters, whose tables differ a little; and a turn with an uneven scale,
/// compared once smoothed, which still checks every pixel landed in the
/// right place.
#[test]
fn matches_nuke() {
    let mut report = Vec::new();
    let mut failed = false;
    for (name, p) in cases() {
        let mut bench = Bench::new();
        let src = read(&mut bench, &format!("{DIR}/input.exr"));
        let node = bench.add(TRANSFORM, Some(src));
        set_all(&mut bench, node, &p);
        let nuke_node = read(&mut bench, &format!("{DIR}/{name}.exr"));
        let (ours, nuke) = (pixels(&bench, node), pixels(&bench, nuke_node));

        let shrinks = p.scale[0] < 1.0 || p.scale[1] < 1.0;
        let smoothed = p.rotate != 0.0 && p.scale[0] != p.scale[1];
        let exact =
            (!shrinks && !smoothed && !matches!(p.filter, Filter::Mitchell | Filter::Lanczos4 | Filter::Lanczos6))
                || (p.scale == [0.5, 0.5] && p.rotate == 0.0);
        let mut mask = inside(&p);
        if smoothed {
            // Smoothing reaches 4 pixels further.
            let m = mask.clone();
            for (k, v) in mask.iter_mut().enumerate() {
                let (x, y) = ((k % W) as isize, (k / W) as isize);
                *v = (-4..=4).all(|dy| {
                    (-4..=4).all(|dx| {
                        let (i, j) = (x + dx, y + dy);
                        i >= 0 && j >= 0 && i < W as isize && j < H as isize && m[j as usize * W + i as usize]
                    })
                });
            }
        }
        let n = mask.iter().filter(|&&v| v).count();
        if n == 0 {
            // At 32 x 24, a filter widened to shrink by 0.3 reaches every edge.
            assert_eq!(name, "scale_down_03_rotate_20", "{name} compares no pixels");
            continue;
        }
        let mut worst = (0.0f32, String::new());
        for ch in 0..4 {
            let get = |px: &[[f32; 4]]| {
                let d: Vec<f32> = px.iter().map(|v| v[ch]).collect();
                if smoothed { smooth(&d) } else { d }
            };
            let (a, b) = (get(&ours), get(&nuke));
            for k in (0..W * H).filter(|&k| mask[k]) {
                let d = (a[k] - b[k]).abs();
                if d > worst.0 {
                    worst = (
                        d,
                        format!(
                            "{} at {},{}: ours {} nuke {}",
                            "rgba".as_bytes()[ch] as char,
                            k % W,
                            k / W,
                            a[k],
                            b[k]
                        ),
                    );
                }
            }
        }
        let tolerance = if exact { 1e-5 } else { 0.04 };
        failed |= worst.0 > tolerance;
        report.push(format!("{name}: {:.6} over {n} pixels, tolerance {tolerance} ({})", worst.0, worst.1));
    }
    assert!(!failed, "{}", report.join("\n"));
}

#[test]
fn cases_toml() {
    let fails = run_cases("transform", TRANSFORM);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
fn whole_pixel_moves_are_exact_and_the_window_follows() {
    let mut bench = Bench::new();
    let src = read(&mut bench, &format!("{DIR}/input.exr"));
    let node = bench.add(TRANSFORM, Some(src));
    // Right 3 and down 2.
    bench.set(node, "translate", Plain::floats([3.0, 2.0])).unwrap();
    let out = bench.render(node, None).unwrap();
    let input = pixels(&bench, src);
    let moved = out.pixels("rgba", Rect::size(W as u32, H as u32));
    assert_eq!(moved[9 * W + 10], input[7 * W + 7]);
    // The window moved with the image (and its filter's reach), past the
    // frame's right and bottom edges.
    let dw = out.info.data_window;
    assert!(dw.x1 > W as i32 + 2 && dw.y1 > H as i32 + 1, "{dw:?}");
}

#[test]
fn a_moved_off_image_comes_back() {
    let mut bench = Bench::new();
    let src = read(&mut bench, &format!("{DIR}/input.exr"));
    let away = bench.add(TRANSFORM, Some(src));
    bench.set(away, "translate", Plain::floats([100.0, 0.0])).unwrap();
    let back = bench.add(TRANSFORM, Some(away));
    bench.set(back, "translate", Plain::floats([-100.0, 0.0])).unwrap();
    assert_eq!(pixels(&bench, back), pixels(&bench, src));
}

#[test]
fn every_layer_moves_and_the_mask_holds_it_back() {
    let mut bench = Bench::new();
    let src = read(&mut bench, &format!("{DIR}/input.exr"));
    let node = bench.add(TRANSFORM, Some(src));
    bench.set(node, "translate", Plain::floats([3.0, 0.0])).unwrap();
    let input = pixels(&bench, src);
    let full = pixels(&bench, node);
    // The input's own alpha (0 from x = 28) as the mask: the right edge
    // stays put.
    bench.connect(node, "mask", src);
    let masked = pixels(&bench, node);
    assert_eq!(masked[5 * W + 30], input[5 * W + 30]);
    assert_eq!(masked[5 * W + 10], full[5 * W + 10]);
    // Half mix is halfway.
    let half = bench.add(TRANSFORM, Some(src));
    bench.set(half, "translate", Plain::floats([3.0, 0.0])).unwrap();
    bench.set(half, "mix", Plain::Float(0.5)).unwrap();
    let h = pixels(&bench, half);
    assert!((h[100][0] - (input[100][0] + full[100][0]) / 2.0).abs() < 1e-6);
}

#[test]
fn a_quarter_turn_lands_on_whole_pixels() {
    let mut bench = Bench::new();
    let src = bench.pattern("ramp:40x40");
    let node = bench.add(TRANSFORM, Some(src));
    bench.set(node, "rotate", Plain::Float(90.0)).unwrap();
    let r = Rect::size(40, 40);
    let out = bench.render(node, None).unwrap().pixels("rgba", r);
    let input = bench.render(src, None).unwrap().pixels("rgba", r);
    // Counter-clockwise on screen: the top-right goes to the top-left, so
    // output (x, y) comes from input (39 − y, x).
    for (x, y) in [(5, 7), (20, 20), (33, 2)] {
        let want = input[x * 40 + (39 - y)];
        let got = out[y * 40 + x];
        assert!(got.iter().zip(&want).all(|(a, b)| (a - b).abs() < 1e-5), "{x},{y}: {got:?} vs {want:?}");
    }
}

#[test]
fn a_scale_of_zero_leaves_nothing() {
    let mut bench = Bench::new();
    let src = bench.pattern("ramp:64x64");
    let node = bench.add(TRANSFORM, Some(src));
    bench.set(node, "scale", Plain::floats([0.0, 0.0])).unwrap();
    let out = bench.render(node, None).unwrap();
    assert!(out.info.data_window.is_empty());
}
