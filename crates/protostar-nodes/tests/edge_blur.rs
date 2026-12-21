// SPDX-License-Identifier: MIT OR Apache-2.0
//! EdgeBlur: its cases, Nuke's EdgeBlur (`nuke.json`: edges, and every
//! filter at a separate width and height), and the data window.

use protostar_engine::Rect;
use protostar_graph::Plain;
use protostar_nodes::blur::{Filter, grown, repeat_edge, weights};
use protostar_nodes::edge_blur::{EdgeBlurParams, edge_blur_at};
use protostar_nodes::testing::{Bench, Pattern, run_cases};
use serde_json::Value;

#[test]
fn cases() {
    let fails = run_cases("edge-blur", "protostar.edge-blur@1");
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

fn nuke() -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../nodes/edge-blur/tests/nuke.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn params(filter: Filter, w: f32, h: f32, edge_width: f32) -> EdgeBlurParams {
    EdgeBlurParams { kx: weights(filter, w), ky: weights(filter, h), edge_width }
}

/// The inputs of `nuke.json`, the Expression nodes' alpha at pixel `x, y`.
fn input(name: &str, x: i32, y: i32) -> f32 {
    match name {
        "grey" => ((x * 37 + y * 23) % 11) as f32 / 10.0,
        "box" => f32::from(u8::from((28..38).contains(&x) && (27..35).contains(&y))),
        other => panic!("no input {other}"),
    }
}

/// Every sampled pixel, from the same formulas. Nuke counts y up from the
/// bottom; the blur is the same both ways up, so its y serves as is.
#[test]
fn matches_nuke() {
    let doc = nuke();
    let r: Vec<i32> = doc["region"].as_array().unwrap().iter().map(|v| v.as_i64().unwrap() as i32).collect();
    let mut checked = 0;
    for case in doc["cases"].as_array().unwrap() {
        let name = case["input"].as_str().unwrap();
        let size = case["size"].as_f64().unwrap() as f32;
        let width = case["edge_mult"].as_f64().unwrap() as f32;
        let p = params(Filter::Gaussian, size, size, width);
        for (j, row) in case["alpha"].as_array().unwrap().iter().enumerate() {
            for (i, want) in row.as_array().unwrap().iter().enumerate() {
                let want = want.as_f64().unwrap() as f32;
                let (x, y) = (r[0] + i as i32, r[1] + j as i32);
                let got = edge_blur_at(&p, |dx, dy| input(name, x + dx, y + dy));
                assert!(
                    (got - want).abs() <= 1e-5,
                    "{name} at size {size}, edge width {width}, {x},{y}: {got}, Nuke gives {want}"
                );
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 12 * 16 * 16);
}

/// A single pixel, blurred: the product of the weights across and down,
/// for every filter, with a separate width and height.
#[test]
fn every_filter_matches_nuke() {
    let doc = nuke();
    let mut checked = 0;
    for s in doc["spikes"].as_array().unwrap() {
        let filter = Filter::parse(s["filter"].as_str().unwrap()).unwrap();
        let size: Vec<f32> = s["size"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32).collect();
        let (kx, ky) = (weights(filter, size[0]), weights(filter, size[1]));
        let k = |w: &[f32], i: usize| w.get(i).copied().unwrap_or(0.0);
        for (i, want) in s["across"].as_array().unwrap().iter().enumerate() {
            let got = k(&kx, i) * ky[0];
            assert!(
                (got - want.as_f64().unwrap() as f32).abs() < 1e-6,
                "{filter:?} {size:?} across {i}: {got} vs {want}"
            );
            checked += 1;
        }
        for (i, want) in s["down"].as_array().unwrap().iter().enumerate() {
            let got = kx[0] * k(&ky, i);
            assert!(
                (got - want.as_f64().unwrap() as f32).abs() < 1e-6,
                "{filter:?} {size:?} down {i}: {got} vs {want}"
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 16 * 20);
}

/// Across the data window's edge: past it Nuke repeats the edge pixels,
/// and its bbox grows by the reach but not past the format. The grey
/// pattern inside a window, and filling the format, every pixel of a row
/// and a column across Nuke's whole bbox.
#[test]
fn edges_match_nuke() {
    let doc = nuke();
    let format = Rect::size(64, 64);
    let p = params(Filter::Gaussian, 3.0, 3.0, 2.0);
    let mut checked = 0;
    for e in doc["edges"].as_array().unwrap() {
        let n = |v: &Value| -> Vec<i32> { v.as_array().unwrap().iter().map(|x| x.as_i64().unwrap() as i32).collect() };
        let (w, b) = (n(&e["window"]), n(&e["bbox"]));
        let window = Rect::new(w[0], w[1], w[2], w[3]);
        let (rx, ry) = p.reach();
        assert_eq!(grown(window, format, rx, ry), Rect::new(b[0], b[1], b[2], b[3]), "{}", e["input"]);
        let at = |x: i32, y: i32| repeat_edge(window, x, y).map_or(0.0, |(x, y)| input("grey", x, y));
        let row_y = e["row_y"].as_i64().unwrap() as i32;
        let col_x = e["col_x"].as_i64().unwrap() as i32;
        let row = e["row"].as_array().unwrap().iter().enumerate().map(|(i, v)| (b[0] + i as i32, row_y, v));
        let col = e["col"].as_array().unwrap().iter().enumerate().map(|(i, v)| (col_x, b[1] + i as i32, v));
        for (x, y, want) in row.chain(col) {
            let want = want.as_f64().unwrap() as f32;
            let got = edge_blur_at(&p, |dx, dy| at(x + dx, y + dy));
            assert!((got - want).abs() <= 1e-5, "{} at {x},{y}: {got}, Nuke gives {want}", e["input"]);
            checked += 1;
        }
    }
    assert_eq!(checked, 76 + 128);
}

/// The data window: a matte filling its format stays in it; one inside its
/// format grows by the blur's reach, across and down apart.
#[test]
fn the_data_window_grows_as_nukes() {
    let mut bench = Bench::new();
    let src = bench.matte_pattern("constant:64x64:1,1,1,1");
    let node = bench.add("protostar.edge-blur@1", Some(src));
    bench.set(node, "size", Plain::floats(vec![2.5, 5.0])).unwrap();
    let out = bench.render(node, None).unwrap();
    assert_eq!(out.info.data_window, Rect::size(64, 64));
    assert_eq!(out.pixels("rgba", Rect::new(0, 0, 1, 1)), vec![[1.0; 4]], "solid to the corner");

    // A matte inside its format.
    let inner = Rect::new(10, 10, 40, 40);
    let small = bench.matte_pattern_in("constant:64x64:1,1,1,1", inner);
    bench.connect(node, "in", small);
    let format = Rect::size(64, 64);
    let out = bench.engine.info(&bench.request(node, 1001.0, None)).unwrap().data_window;
    // Size 2.5 reaches 3, size 5 reaches 7 (gaussian, 1.5 × the size).
    assert_eq!(out, grown(inner, format, 3, 7));
    assert_eq!(out, Rect::new(7, 3, 43, 47));
    // Past the window the edge repeats, out to the grown window's edge.
    let px = bench.render(node, Some(out)).unwrap().pixels("rgba", Rect::new(7, 20, 8, 21));
    assert_eq!(px, vec![[1.0; 4]]);
}

/// The node blurs across and then down; that gives exactly the 2D sum of
/// `edge_blur_at`, which `matches_nuke` holds to Nuke. Over a checker, at
/// its edges, across tiles, for each filter.
#[test]
fn the_node_is_edge_blur_at_exactly() {
    let spec = "checker:300x200";
    let pattern = Pattern::parse(spec).unwrap();
    let window = pattern.rect();
    let at = |x: i32, y: i32| repeat_edge(window, x, y).map_or(0.0, |(x, y)| pattern.pixel(x, y)[0]);
    let mut bench = Bench::new();
    let src = bench.matte_pattern(spec);
    let node = bench.add("protostar.edge-blur@1", Some(src));
    for (filter, w, h, width) in [("gaussian", 2.2, 6.0, 2.0), ("box", 7.0, 3.5, 0.7), ("quadratic", 4.0, 0.0, 3.0)] {
        bench.set(node, "size", Plain::floats(vec![w, h])).unwrap();
        bench.set(node, "filter", Plain::from(filter)).unwrap();
        bench.set(node, "edge_width", Plain::Float(width)).unwrap();
        let p = params(Filter::parse(filter).unwrap(), w as f32, h as f32, width as f32);
        let region = Rect::new(0, 50, 300, 140);
        let out = bench.render(node, Some(region)).unwrap().pixels("rgba", region);
        for (i, px) in out.iter().enumerate() {
            let rw = region.width() as i32;
            let (x, y) = (region.x0 + i as i32 % rw, region.y0 + i as i32 / rw);
            let want = edge_blur_at(&p, |dx, dy| at(x + dx, y + dy));
            assert_eq!(px[0], want, "{filter} at {x},{y}");
        }
    }
}
