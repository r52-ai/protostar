// SPDX-License-Identifier: MIT OR Apache-2.0
//! InvertAlpha (ADR 0067): its cases, its data window, what it keeps of the
//! input, and a Roto's shapes turned inside out together.

use std::sync::OnceLock;

use protostar_engine::{Proxy, Rect, Request};
use protostar_gpu::{Gpu, GpuExecutor};
use protostar_graph::{Id, Source, TimeRange};
use protostar_nodes::testing::{Bench, run_cases};
use serde_json::json;

const INVERT: &str = "protostar.invert-alpha@1";

#[test]
fn cases() {
    let fails = run_cases("invert-alpha", INVERT);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

fn gpu() -> Option<&'static GpuExecutor> {
    static EXEC: OnceLock<Option<GpuExecutor>> = OnceLock::new();
    EXEC.get_or_init(|| match Gpu::open() {
        Ok(gpu) => Some(protostar_nodes::gpu::executor(gpu)),
        Err(e) => {
            eprintln!("skipped on the GPU: {e}");
            None
        }
    })
    .as_ref()
}

/// The pixels of `node` over `region` from the CPU, after checking that the
/// GPU gives the same to a half float's precision.
fn pixels(bench: &Bench, node: Id, region: Rect, proxy: Proxy) -> Vec<[f32; 4]> {
    let req = Request { proxy, ..bench.request(node, 1001.0, Some(region)) };
    let cpu = bench.engine.render(&req).unwrap();
    let c = cpu.pixels("rgba", region);
    if let Some(exec) = gpu() {
        let g = exec.render(&bench.engine, &req).unwrap();
        assert_eq!(g.info, cpu.info);
        for (i, (g, c)) in g.pixels("rgba", region).iter().zip(&c).enumerate() {
            for s in 0..4 {
                assert!((g[s] - c[s]).abs() <= 1e-3 * c[s].abs().max(1.0), "pixel {i}: GPU {g:?}, CPU {c:?}");
            }
        }
    }
    c
}

fn at(bench: &Bench, node: Id, x: i32, y: i32) -> [f32; 4] {
    pixels(bench, node, Rect::new(x, y, x + 1, y + 1), Proxy::Full)[0]
}

fn near(got: [f32; 4], want: f32) {
    assert!(got.iter().all(|v| (v - want).abs() < 1e-3), "{got:?}, not {want}");
}

/// A Roto with these shapes, and an InvertAlpha on its matte.
fn roto(shapes: serde_json::Value) -> (Bench, Id, Id) {
    let mut b = Bench::new();
    let roto = b.add("protostar.roto@1", None);
    b.set(roto, "shapes", serde_json::from_value(shapes).unwrap()).unwrap();
    let inv = b.add(INVERT, None);
    b.comp.connect(&b.registry, inv, "in", Source { node: roto, port: "matte".into() }).unwrap();
    (b, roto, inv)
}

fn square(x: f64, more: serde_json::Value) -> serde_json::Value {
    let mut s = json!({"points": [[x, 100], [x + 200.0, 100], [x + 200.0, 300], [x, 300]]});
    s.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    s
}

#[test]
fn the_window_covers_the_format_and_the_input_past_it() {
    let mut b = Bench::new();
    let m = b.matte_pattern_in("constant:600x300:0.25,0.25,0.25,0.25", Rect::new(-40, 20, 100, 330));
    let node = b.add(INVERT, Some(m));
    let info = b.engine.info(&b.request(node, 1001.0, None)).unwrap();
    assert_eq!(info.data_window, Rect::new(-40, 0, 600, 330), "the format, and the overscan past it");
    assert_eq!(info.format_rect(), Rect::size(600, 300));
    near(at(&b, node, -20, 310), 0.75);
    near(at(&b, node, 50, 50), 0.75);
    near(at(&b, node, 50, 10), 1.0);
    // A tile with none of the input in it.
    near(at(&b, node, 590, 290), 1.0);
}

#[test]
fn it_reads_the_alpha_and_gives_one_matte() {
    let mut b = Bench::new();
    let m = b.matte_pattern("constant:300x300:0.9,0.2,0.6,1.25");
    let node = b.add(INVERT, Some(m));
    assert_eq!(at(&b, node, 10, 10), [-0.25; 4], "not clamped, and not the colour's inverse");
    let info = b.engine.info(&b.request(node, 1001.0, None)).unwrap();
    assert_eq!(info.layers.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["rgba"]);
    assert_eq!(info.colour_space, b.engine.info(&b.request(m, 1001.0, None)).unwrap().colour_space);
    // Twice is as it was.
    let again = b.add(INVERT, Some(node));
    near(at(&b, again, 10, 10), 1.25);
}

#[test]
fn two_shapes_are_inverted_together() {
    let both = json!([square(100.0, json!({})), square(700.0, json!({}))]);
    let (mut b, roto, inv) = roto(both);
    for (x, want) in [(200, 0.0), (800, 0.0), (500, 1.0), (1900, 1.0)] {
        near(at(&b, inv, x, 200), want);
    }
    // Each shape inverted by itself fills the frame instead.
    let each = json!([square(100.0, json!({"invert": true})), square(700.0, json!({"invert": true}))]);
    b.set(roto, "shapes", serde_json::from_value(each).unwrap()).unwrap();
    for x in [200, 500, 800] {
        let m = b.engine.render(&b.request_output(roto, "matte", 1001.0, None)).unwrap();
        assert_eq!(m.pixels("rgba", Rect::new(x, 200, x + 1, 201)), vec![[1.0; 4]], "at {x}");
    }
}

#[test]
fn soft_overlapping_and_absent_shapes() {
    let half = |x| square(x, json!({"opacity": 0.5}));
    let (mut b, roto, inv) = roto(json!([half(100.0), half(200.0)]));
    near(at(&b, inv, 150, 200), 0.5);
    near(at(&b, inv, 250, 200), 0.25);
    // A feathered edge: what is left of 1, pixel by pixel.
    b.set(roto, "shapes", serde_json::from_value(json!([square(100.0, json!({"feather": 20}))])).unwrap()).unwrap();
    let edge = Rect::new(60, 190, 130, 191);
    let m = b.engine.render(&b.request_output(roto, "matte", 1001.0, Some(edge))).unwrap().pixels("rgba", edge);
    let q = pixels(&b, inv, edge, Proxy::Full);
    assert!(m.iter().any(|p| p[3] > 0.1 && p[3] < 0.9), "the edge is soft");
    for (m, q) in m.iter().zip(&q) {
        assert!((m[3] + q[3] - 1.0).abs() < 1e-5);
    }
    // No shapes, and a shape that is off: nothing is drawn, so all is left.
    for shapes in [json!([]), json!([square(100.0, json!({"enabled": false}))])] {
        b.set(roto, "shapes", serde_json::from_value(shapes).unwrap()).unwrap();
        near(at(&b, inv, 150, 200), 1.0);
        near(at(&b, inv, 1900, 1000), 1.0);
    }
    let whole = b.engine.info(&b.request(inv, 1001.0, None)).unwrap();
    assert_eq!(whole.data_window, whole.format_rect());
}

#[test]
fn a_proxy_is_the_same_smaller() {
    let (b, _, inv) = roto(json!([square(100.0, json!({})), square(700.0, json!({}))]));
    let px = pixels(&b, inv, Rect::new(0, 100, 960, 101), Proxy::Half);
    for (x, want) in [(100, 0.0), (400, 0.0), (250, 1.0), (900, 1.0)] {
        near(px[x], want);
    }
}

#[test]
fn off_or_out_of_its_time_the_matte_passes() {
    let (mut b, _, inv) = roto(json!([square(100.0, json!({}))]));
    b.comp.set_disabled(inv, true).unwrap();
    near(at(&b, inv, 150, 200), 1.0);
    near(at(&b, inv, 900, 900), 0.0);
    b.comp.set_disabled(inv, false).unwrap();
    near(at(&b, inv, 150, 200), 0.0);
    b.comp.set_time(inv, Some(TimeRange { first: 1010, last: 1020, offset: 0 })).unwrap();
    near(at(&b, inv, 150, 200), 1.0);
}

#[test]
fn what_is_missing_is_said() {
    let mut b = Bench::new();
    let node = b.add(INVERT, None);
    let why = b.render(node, None).unwrap_err().to_string();
    assert!(why.contains("in") && why.contains("connect"), "{why}");
    let image = b.pattern("ramp:64x64");
    assert!(b.comp.connect(&b.registry, node, "in", Source::out(image)).is_err(), "an image is no matte");
}
