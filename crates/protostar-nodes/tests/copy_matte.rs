// SPDX-License-Identifier: MIT OR Apache-2.0
//! CopyMatte: its cases, Nuke's Copy and Premult (`nuke.json`), and the
//! data window.

use protostar_engine::Rect;
use protostar_graph::Plain;
use protostar_nodes::copy_matte::copy_matte;
use protostar_nodes::testing::{Bench, run_cases};
use serde_json::Value;

#[test]
fn cases() {
    let fails = run_cases("copy-matte", "protostar.copy-matte@1");
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

fn nuke() -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../nodes/copy-matte/tests/nuke.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The image of `nuke.json` at pixel `x, y`, and the matte, cropped to
/// its box.
fn image(x: i32, y: i32) -> [f32; 4] {
    let f = |cx: i32, cy: i32, m: i32, lo: f32| ((x * cx + y * cy) % m) as f32 / 10.0 - lo;
    [f(37, 23, 18, 0.3), f(13, 29, 17, 0.2), f(7, 11, 15, 0.0), 0.7]
}

fn matte(x: i32, y: i32) -> f32 {
    if (6..58).contains(&x) && (6..58).contains(&y) { ((x * 19 + y * 5) % 16) as f32 / 10.0 - 0.3 } else { 0.0 }
}

/// Every sampled pixel, from the same formulas. Nuke counts y up from the
/// bottom; the inputs are made from x and y as sampled, so y serves as is.
#[test]
fn matches_nuke() {
    let doc = nuke();
    let r: Vec<i32> = doc["region"].as_array().unwrap().iter().map(|v| v.as_i64().unwrap() as i32).collect();
    let mut checked = 0;
    for case in doc["cases"].as_array().unwrap() {
        let premult = case["premultiply"].as_bool().unwrap();
        assert_eq!(case["bbox"], serde_json::json!([0.0, 0.0, 64.0, 64.0]), "the union of the two");
        for (j, row) in case["rgba"].as_array().unwrap().iter().enumerate() {
            for (i, px) in row.as_array().unwrap().iter().enumerate() {
                let (x, y) = (r[0] + i as i32, r[1] + j as i32);
                let got = copy_matte(image(x, y), 3, matte(x, y), premult);
                for (s, want) in px.as_array().unwrap().iter().enumerate() {
                    let want = want.as_f64().unwrap() as f32;
                    assert!(
                        (got[s] - want).abs() <= 1e-5,
                        "premultiply {premult}, at {x},{y} slot {s}: {}, Nuke gives {want}",
                        got[s]
                    );
                }
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 2 * 16 * 16);
}

/// The data window is the union of the image's and the matte's; past the
/// matte's the alpha is 0, and with premultiply so is the colour.
#[test]
fn the_data_window_is_the_image_and_the_mattes() {
    let mut bench = Bench::new();
    let (wi, wm) = (Rect::new(0, 0, 10, 16), Rect::new(6, 2, 16, 12));
    let image = bench.pattern("constant:16x16:0.4,0.8,1.6,1");
    bench.set(image, "window", Plain::floats([wi.x0, wi.y0, wi.x1, wi.y1].map(f64::from).to_vec())).unwrap();
    let m = bench.matte_pattern_in("constant:16x16:0.5,0.5,0.5,0.5", wm);
    let node = bench.add("protostar.copy-matte@1", Some(image));
    bench.connect(node, "matte", m);
    let out = bench.render(node, None).unwrap();
    assert_eq!(out.info.data_window, wi.union(&wm));
    assert_eq!(out.pixels("rgba", Rect::new(8, 5, 9, 6)), vec![[0.2, 0.4, 0.8, 0.5]]);
    assert_eq!(out.pixels("rgba", Rect::new(3, 5, 4, 6)), vec![[0.0; 4]]);
    bench.set(node, "premultiply", Plain::Bool(false)).unwrap();
    let out = bench.render(node, None).unwrap();
    assert_eq!(out.pixels("rgba", Rect::new(3, 5, 4, 6)), vec![[0.4, 0.8, 1.6, 0.0]]);
}
