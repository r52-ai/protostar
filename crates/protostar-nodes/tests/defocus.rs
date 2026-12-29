// SPDX-License-Identifier: MIT OR Apache-2.0
//! Defocus: its cases, the lens's sum, and near things staying sharp in
//! front of far ones.

use protostar_engine::Rect;
use protostar_graph::Plain;
use protostar_nodes::defocus::{DefocusParams, FAR};
use protostar_nodes::testing::{Bench, run_cases};

#[test]
fn cases() {
    let fails = run_cases("defocus", "protostar.defocus@1");
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
fn the_radius_is_a_thin_lenss() {
    let p = DefocusParams { by_depth: true, size: 12.0, focus: 5.0, maximum: 30.0 };
    assert_eq!(p.radius(5.0), 0.0);
    assert!((p.radius(10.0) - 6.0).abs() < 1e-5);
    assert!((p.radius(FAR) - 12.0).abs() < 1e-5);
    assert!((p.radius(2.5) - 12.0).abs() < 1e-5);
    assert_eq!(p.radius(0.01), 30.0, "held to the maximum");
    for z in [0.0, -1.0, f32::INFINITY, f32::NAN] {
        assert_eq!(DefocusParams::distance(z), FAR, "{z}");
    }
}

/// A disc's light adds up to the point's, where nothing is near an edge.
#[test]
fn a_disc_keeps_its_light() {
    let mut bench = Bench::new();
    let src = bench.pattern("point:64x64:32,32");
    let node = bench.add("protostar.defocus@1", Some(src));
    for size in [0.7, 3.0, 8.5] {
        bench.set(node, "size", Plain::Float(size)).unwrap();
        let px = bench.render(node, None).unwrap().pixels("rgba", Rect::size(64, 64));
        let sum: f32 = px.iter().map(|p| p[0]).sum();
        assert!((sum - 1.0).abs() < 1e-4, "size {size}: {sum}");
        let (mid, rim) = (px[32 * 64 + 32][0], px[32 * 64 + 31 + size as usize][0]);
        assert!(size < 3.0 || (mid - rim).abs() < 1e-6, "even from the middle to inside the rim: {mid}, {rim}");
    }
}

/// A sharp near half (z 2, in focus) beside a blurred far one (z 100): the
/// far colour doesn't smear over the near.
#[test]
fn the_background_stays_behind() {
    let mut bench = Bench::new();
    let red = bench.pattern("constant:64x64:1,0,0,1");
    bench.set(red, "window", Plain::floats([0.0, 0.0, 32.0, 64.0])).unwrap();
    let blue = bench.pattern("constant:64x64:0,0,1,1");
    let image = bench.add("protostar.merge@1", Some(blue));
    bench.connect(image, "a", red);
    let near = bench.pattern("constant:64x64:2,0,0,1");
    bench.set(near, "window", Plain::floats([0.0, 0.0, 32.0, 64.0])).unwrap();
    let far = bench.pattern("constant:64x64:100,0,0,1");
    let depth = bench.add("protostar.merge@1", Some(far));
    bench.connect(depth, "a", near);
    let node = bench.add("protostar.defocus@1", Some(image));
    bench.connect(node, "depth", depth);
    for (k, v) in [("mode", Plain::from("depth")), ("depth_layer", Plain::from("rgba")), ("focus", Plain::Float(2.0))] {
        bench.set(node, k, v).unwrap();
    }
    let out = bench.render(node, None).unwrap();
    let at = |x: i32| out.pixels("rgba", Rect::new(x, 32, x + 1, 33))[0];
    assert_eq!(at(31), [1.0, 0.0, 0.0, 1.0], "the near edge stays sharp");
    assert!(at(33)[2] > 0.9, "{:?}", at(33));
}

#[test]
fn no_depth_says_so() {
    let mut bench = Bench::new();
    let src = bench.pattern("ramp:16x16");
    let node = bench.add("protostar.defocus@1", Some(src));
    bench.set(node, "mode", Plain::from("depth")).unwrap();
    let e = bench.render(node, None).unwrap_err().to_string();
    assert!(e.contains("needs a depth layer") && e.contains("rgba"), "{e}");
}

#[test]
fn aperture_orientation_roundness_and_anamorphic_footprints() {
    let mut b = Bench::new();
    let src = b.pattern("point:80x80:40,40");
    let node = b.add("protostar.defocus@1", Some(src));
    let render = |b: &Bench| b.render(node, None).unwrap().pixels("rgba", Rect::size(80, 80));
    let at = |img: &[[f32; 4]], x: i32, y: i32| img[((40 + y) * 80 + 40 + x) as usize][0];
    b.set(node, "size", Plain::Float(16.)).unwrap();
    let circle = render(&b);
    b.set(node, "aperture", Plain::from("blades")).unwrap();
    b.set(node, "blades", Plain::Int(3)).unwrap();
    let triangle = render(&b);
    assert!(at(&triangle, 0, -14) > 0. && at(&triangle, 0, 14) == 0.);
    b.set(node, "rotation", Plain::Float(90.)).unwrap();
    let turned = render(&b);
    assert!(at(&turned, 14, 0) > 0. && at(&turned, -14, 0) == 0.);
    b.set(node, "roundness", Plain::Float(1.)).unwrap();
    assert_eq!(render(&b), circle);
    b.set(node, "aspect", Plain::Float(0.5)).unwrap();
    let oval = render(&b);
    assert!(at(&oval, 0, -14) > 0. && at(&oval, 9, 0) == 0.);
    for img in [triangle, turned, circle, oval] {
        let sum: f32 = img.iter().map(|p| p[0]).sum();
        assert!((sum - 1.).abs() < 1e-4, "integral {sum}");
        assert!(img.iter().all(|p| p[0] == p[3]));
    }
}

#[test]
fn iris_stays_normalized_across_tile_edges_and_different_requests() {
    let mut b = Bench::new();
    let src = b.pattern("constant:530x55:0.3,0.4,1.5,0.8");
    let n = b.add("protostar.defocus@1", Some(src));
    for (name, v) in [
        ("aperture", Plain::from("blades")),
        ("blades", Plain::Int(5)),
        ("rotation", Plain::Float(-19.)),
        ("size", Plain::Float(14.5)),
        ("aspect", Plain::Float(2.4)),
        ("roundness", Plain::Float(0.35)),
    ] {
        b.set(n, name, v).unwrap();
    }
    let full = Rect::size(530, 55);
    for v in b.render(n, None).unwrap().pixels("rgba", full) {
        for (got, expected) in v.into_iter().zip([0.3, 0.4, 1.5, 0.8]) {
            assert!((got - expected).abs() < 0.0001, "{got} vs {expected}");
        }
    }
    let r = Rect::new(251, 20, 267, 44);
    let ramp = b.pattern("ramp:530x55");
    b.connect(n, "in", ramp);
    let crop = b.render(n, Some(r)).unwrap().pixels("rgba", r);
    assert_eq!(crop, b.render(n, None).unwrap().pixels("rgba", r));
    b.set(n, "size", Plain::Float(0.)).unwrap();
    assert_eq!(b.render(n, None).unwrap().pixels("rgba", full), b.render(ramp, None).unwrap().pixels("rgba", full));
}
