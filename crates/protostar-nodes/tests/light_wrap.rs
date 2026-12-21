// SPDX-License-Identifier: MIT OR Apache-2.0
//! LightWrap: its cases, Nuke's LightWrap gizmo (`nuke.json`), and the
//! data window.

use protostar_engine::Rect;
use protostar_graph::Plain;
use protostar_nodes::blur::{Filter, weights};
use protostar_nodes::light_wrap::{LightWrapParams, wrap_over};
use protostar_nodes::testing::{Bench, run_cases};
use serde_json::Value;

#[test]
fn cases() {
    let fails = run_cases("light-wrap", "protostar.light-wrap@1");
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

fn nuke() -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../nodes/light-wrap/tests/nuke.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The foreground of `nuke.json`: a soft disc, its colour premultiplied.
fn disc(x: i32, y: i32) -> f32 {
    let (dx, dy) = (f64::from(x) - 31.5, f64::from(y) - 31.5);
    ((18.0 - (dx * dx + dy * dy).sqrt()) / 4.0).clamp(0.0, 1.0) as f32
}

fn background(x: i32, y: i32) -> [f32; 3] {
    let f = |cx: i32, cy: i32, m: i32| ((x * cx + y * cy) % m) as f32 / 10.0;
    [f(37, 23, 18), f(13, 29, 17), f(7, 11, 15)]
}

/// Nuke's settings as ours, with Nuke's Rec. 709 luma.
fn params(s: &Value) -> LightWrapParams {
    let f = |k: &str| s[k].as_f64().unwrap() as f32;
    let b = |k: &str| s[k].as_bool().unwrap();
    let g = |k: &str| weights(Filter::Gaussian, f(k));
    LightWrapParams {
        amount: f("Intensity"),
        spread: g("Diffuse"),
        edge: g("FGBlur"),
        background: g("BGBlur"),
        bright_only: !b("disableluma"),
        threshold: f("LumaTolerance"),
        saturation: f("Saturation"),
        glow: b("enableglow"),
        wrap_only: b("onlywrap"),
        luma: [0.2125, 0.7154, 0.0721],
    }
}

/// Every sampled pixel, from the same rules: the inputs fill the format,
/// so every blur repeats the format's edge pixels.
#[test]
fn matches_nuke() {
    let doc = nuke();
    let r: Vec<i32> = doc["region"].as_array().unwrap().iter().map(|v| v.as_i64().unwrap() as i32).collect();
    let region = Rect::new(r[0], r[1], r[0] + r[2], r[1] + r[3]);
    let format = Rect::size(64, 64);
    let mut checked = 0;
    for case in doc["cases"].as_array().unwrap() {
        let s = &case["settings"];
        let p = params(s);
        let (m_win, wrap_win) = p.windows(format, format, format);
        let bbox: Vec<i32> = case["bbox"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as i32).collect();
        assert_eq!(wrap_win, Rect::new(bbox[0], bbox[1], bbox[2], bbox[3]), "{s}");
        let wrap = wrap_over(&p, region, (format, format, m_win), disc, background);
        let mut worst = (0.0f32, String::new());
        for (j, row) in case["rgba"].as_array().unwrap().iter().enumerate() {
            for (i, px) in row.as_array().unwrap().iter().enumerate() {
                let (x, y) = (region.x0 + i as i32, region.y0 + j as i32);
                let w = wrap[j * r[2] as usize + i];
                let a = disc(x, y);
                let fg = [0.3 * a, 0.2 * a, 0.1 * a];
                let got: [f32; 4] =
                    if p.wrap_only { [w[0], w[1], w[2], 0.0] } else { [fg[0] + w[0], fg[1] + w[1], fg[2] + w[2], a] };
                for (c, want) in px.as_array().unwrap().iter().enumerate() {
                    let want = want.as_f64().unwrap() as f32;
                    let e = (got[c] - want).abs() / want.abs().max(1.0);
                    if e > worst.0 {
                        worst = (e, format!("at {x},{y} slot {c}: {}, Nuke gives {want}", got[c]));
                    }
                }
                checked += 1;
            }
        }
        // Past 15 pixels Nuke's Blur approximates (blur_past_its_quality_is_nukes_only_difference).
        let tolerance = if s["Diffuse"].as_f64().unwrap() <= 15.0 { 1e-5 } else { 0.02 };
        assert!(worst.0 <= tolerance, "{s}: off by {:.2e} {}", worst.0, worst.1);
    }
    assert_eq!(checked, 6 * 32 * 24);
}

/// Nuke's Blur shrinks the image for a blur wider than its quality, 15 by
/// default; our blur doesn't. At quality 1000 Nuke's blur of the background
/// is ours to the last bit, at 15 it isn't: so the spread past 15 pixels
/// differs from the gizmo's by that alone.
#[test]
fn blur_past_its_quality_is_nukes_only_difference() {
    let doc = nuke();
    let r: Vec<i32> = doc["region"].as_array().unwrap().iter().map(|v| v.as_i64().unwrap() as i32).collect();
    let region = Rect::new(r[0], r[1], r[0] + r[2], r[1] + r[3]);
    let k = weights(Filter::Gaussian, 25.0);
    let at = |x: i32, y: i32| {
        let (x, y) = (x.clamp(0, 63), y.clamp(0, 63));
        [background(x, y)[0], 0.0, 0.0, 0.0]
    };
    let ours = protostar_nodes::blur::blur(&k, &k, region, at);
    let worst = |q: &str| {
        let rows = doc["blur25"][q].as_array().unwrap();
        let mut e = 0.0f32;
        for (j, row) in rows.iter().enumerate() {
            for (i, want) in row.as_array().unwrap().iter().enumerate() {
                let want = want.as_f64().unwrap() as f32;
                e = e.max((ours[j * r[2] as usize + i][0] - want).abs() / want.abs().max(1.0));
            }
        }
        e
    };
    assert!(worst("1000") <= 1e-5, "quality 1000: {:.2e}", worst("1000"));
    assert!(worst("15") > 1e-4, "quality 15 approximates: {:.2e}", worst("15"));
}

/// The node's data window: the comp's and the matte's, as the gizmo's
/// (the wrap lies inside the matte), and with Glow outside the spread's
/// reach past the background's and the edge's windows, up to the format.
/// A render across tiles agrees with the reference over the whole window.
#[test]
fn the_data_window_is_the_comps_and_the_wraps() {
    let mut bench = Bench::new();
    let comp = bench.pattern("constant:64x64:0.2,0.2,0.2,1");
    bench.set(comp, "window", Plain::floats(vec![0.0, 0.0, 40.0, 64.0])).unwrap();
    let matte = bench.matte_pattern_in("constant:64x64:0.5,0.5,0.5,0.5", Rect::new(30, 10, 50, 30));
    let bg = bench.pattern("constant:64x64:2,2,2,1");
    bench.set(bg, "window", Plain::floats(vec![20.0, 0.0, 64.0, 40.0])).unwrap();
    let node = bench.add("protostar.light-wrap@1", Some(comp));
    bench.connect(node, "matte", matte);
    bench.connect(node, "background", bg);
    bench.set(node, "spread", Plain::Float(3.0)).unwrap();
    let info = |b: &Bench| b.engine.info(&b.request(node, 1001.0, None)).unwrap().data_window;
    assert_eq!(info(&bench), Rect::new(0, 0, 50, 64));
    bench.set(node, "glow", Plain::Bool(true)).unwrap();
    // L × e covers the background's window and the matte's grown by the
    // edge width's reach (1): (20, 0, 64, 40). The wrap reaches the
    // spread's (4) further, and the comp's window takes in the rest.
    assert_eq!(info(&bench), Rect::size(64, 64));
    bench.set(node, "wrap_only", Plain::Bool(true)).unwrap();
    assert_eq!(info(&bench), Rect::new(16, 0, 64, 44));
}
