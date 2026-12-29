// SPDX-License-Identifier: MIT OR Apache-2.0
//! Check actual coordinate displacements, not only the colour of a filtered chart.
use protostar_engine::{Precision, Proxy, Rect};
use protostar_graph::{Id, Plain};
use protostar_nodes::testing::{Bench, run_cases};

const LENS: &str = "protostar.lens-distortion@1";
const ST: &str = "protostar.st-map@1";

#[test]
fn reference_cases() {
    for (folder, ty) in [("lens-distortion", LENS), ("st-map", ST)] {
        let fails = run_cases(folder, ty);
        assert!(fails.is_empty(), "{}", fails.join("\n"));
    }
}

fn warp(b: &mut Bench, src: Id, dir: &str) -> Id {
    let id = b.add(LENS, Some(src));
    for (k, v) in [
        ("direction", Plain::from(dir)),
        ("k1", Plain::Float(-0.16)),
        ("k2", Plain::Float(0.045)),
        ("center", Plain::floats([14., -7.])),
        ("pixel_aspect", Plain::Float(1.25)),
    ] {
        b.set(id, k, v).unwrap();
    }
    id
}

#[test]
fn radial_grid_round_trip_with_off_axis_centre_and_overscan() {
    let mut b = Bench::new();
    let src = b.pattern("ramp:960x540");
    let undistort = warp(&mut b, src, "undistort");
    b.set(undistort, "overscan", Plain::Int(96)).unwrap();
    let info = b.engine.info(&b.request(undistort, 1001., None)).unwrap();
    assert_eq!(info.data_window, Rect::new(-96, -96, 1056, 636));
    let back = warp(&mut b, undistort, "redistort");
    let r = Rect::size(960, 540);
    let image = b.render(back, None).unwrap().pixels("rgba", r);
    let mut worst = 0f64;
    let mut count = 0;
    for y in (4..540).step_by(8) {
        for x in (4..960).step_by(8) {
            let [u, v, _, a] = image[y * 960 + x];
            let error = (f64::from(u) * 960. - x as f64 - 0.5).hypot(f64::from(v) * 540. - y as f64 - 0.5);
            worst = worst.max(error);
            assert!(a > 0.9999, "unsupported at {x} {y}");
            count += 1;
        }
    }
    eprintln!("Lens round trip {count} points, worst {worst:.6} px");
    assert!(worst < 0.5);
}

fn mapped(b: &mut Bench, src: Id, map: Id) -> Id {
    let id = b.add(ST, Some(src));
    b.connect(id, "map", map);
    id
}

#[test]
fn coordinate_export_matches_direct_on_both_branches_and_preserves_identity() {
    let mut b = Bench::new();
    let src = b.pattern("checker:591x330");
    let identity = b.add(LENS, Some(src));
    b.set(identity, "output", Plain::from("stmap")).unwrap();
    let st = mapped(&mut b, src, identity);
    let r = Rect::size(591, 330);
    assert_eq!(b.render(identity, None).unwrap().info.layers[0].precision, Precision::Float);
    assert_eq!(b.render(src, None).unwrap().pixels("rgba", r), b.render(st, None).unwrap().pixels("rgba", r));
    for dir in ["undistort", "redistort"] {
        let image = warp(&mut b, src, dir);
        let map = warp(&mut b, src, dir);
        b.set(map, "output", Plain::from("stmap")).unwrap();
        let st = mapped(&mut b, src, map);
        for filter in ["linear", "cubic"] {
            for id in [image, st] {
                b.set(id, "filter", Plain::from(filter)).unwrap();
            }
            let a = b.render(image, None).unwrap().pixels("rgba", r);
            let c = b.render(st, None).unwrap().pixels("rgba", r);
            let max = a.iter().flatten().zip(c.iter().flatten()).map(|(x, y)| (x - y).abs()).fold(0_f32, f32::max);
            eprintln!("Direct vs map, {dir} {filter}, largest channel difference {max}");
            assert!(max < 0.0003);
        }
    }
}

#[test]
fn coordinates_use_reference_origin_source_format_channels_and_validity() {
    let mut b = Bench::new();
    let src = b.pattern("ramp:101x81");
    let map = b.pattern("constant:16x8:0,1,1,0.5");
    let id = mapped(&mut b, src, map);
    b.set(id, "convention", Plain::from("centres")).unwrap();
    let read = |b: &Bench| b.render(id, None).unwrap().pixels("rgba", Rect::size(1, 1))[0];
    assert_eq!(b.render(id, None).unwrap().info.format_rect(), Rect::size(16, 8));
    let [u, v, _, a] = read(&b);
    assert!((u - 0.25 / 101.).abs() < 1e-6 && (v - 0.25 / 81.).abs() < 1e-6 && a == 0.5);
    b.set(id, "use_alpha", Plain::Bool(false)).unwrap();
    b.set(id, "origin", Plain::from("top")).unwrap();
    assert!((read(&b)[1] - 80.5 / 81.).abs() < 1e-6);
    b.set(id, "channels", Plain::from("ba")).unwrap();
    assert!((read(&b)[0] - 100.5 / 101.).abs() < 1e-6);
    assert_eq!(read(&b)[1], 0.5);
    b.set(id, "channels", Plain::from("uv")).unwrap();
    assert!(b.render(id, None).unwrap_err().to_string().contains("channel"));
    b.set(id, "map_layer", Plain::from("missing")).unwrap();
    assert!(b.render(id, None).unwrap_err().to_string().contains("missing"));
}

#[test]
fn folds_are_transparent_and_proxy_preserves_normalized_lens() {
    let mut b = Bench::new();
    let src = b.add("protostar.constant@1", None);
    let lens = b.add(LENS, Some(src));
    b.set(lens, "k1", Plain::Float(-1.)).unwrap();
    b.set(lens, "output", Plain::from("stmap")).unwrap();
    for direction in ["undistort", "redistort"] {
        b.set(lens, "direction", Plain::from(direction)).unwrap();
        assert_eq!(b.render(lens, Some(Rect::size(1, 1))).unwrap().pixels("rgba", Rect::size(1, 1))[0], [0.; 4]);
    }
    let lens = warp(&mut b, src, "undistort");
    b.set(lens, "output", Plain::from("stmap")).unwrap();
    b.set(lens, "overscan", Plain::Int(48)).unwrap();
    for proxy in [Proxy::Full, Proxy::Half, Proxy::Quarter] {
        let k = proxy.factor();
        let p = Rect::new(256 / k, 120 / k, 256 / k + 1, 120 / k + 1);
        let mut req = b.request(lens, 1001., Some(p));
        req.proxy = proxy;
        let render = b.engine.render(&req).unwrap();
        let [u, v, _, _] = render.pixels("rgba", p)[0];
        let x = 256. + f64::from(k) * 0.5;
        let y = 120. + f64::from(k) * 0.5;
        let rr = (((x - 974.) * 1.25).powi(2) + (y - 533.).powi(2)) / (1200_f64.powi(2) + 540_f64.powi(2));
        let f = 1. - 0.16 * rr + 0.045 * rr * rr;
        assert!((f64::from(u) - (974. + (x - 974.) * f) / 1920.).abs() < 1e-6);
        assert!((1. - f64::from(v) - (533. + (y - 533.) * f) / 1080.).abs() < 1e-6);
        assert_eq!(render.info.data_window.x0, -48 / k);
    }
}

#[test]
fn raw_tagged_float_exr_avoids_colour_processing_and_supports_named_uv() {
    use rusty_exr::{AttributeValue, Channel, EncodeOptions, Image, Samples};
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("tagged-uv.exr");
    let mut exr = Image::new(12, 8);
    exr.header.set("oiio:ColorSpace", AttributeValue::Text(b"sRGB - Display".to_vec()));
    for (name, val) in [("R", 0.25), ("G", 0.625), ("B", 0.4), ("A", 1.), ("lens.U", 0.25), ("lens.V", 0.625)] {
        exr.channels.push(Channel::new(name, 12, 8, Samples::F32(vec![val; 96])));
    }
    std::fs::write(&path, rusty_exr::encode(&exr, &EncodeOptions::new(rusty_exr::Compression::Zips)).unwrap()).unwrap();
    let mut b = Bench::new();
    let src = b.pattern("ramp:128x64");
    let map = b.add("protostar.read@1", None);
    b.set(map, "path", Plain::Str(path.to_string_lossy().replace('\\', "/"))).unwrap();
    b.set(map, "colour_space", Plain::from("sRGB - Display")).unwrap();
    let p = Rect::size(1, 1);
    assert!((b.render(map, None).unwrap().pixels("rgba", p)[0][0] - 0.25).abs() > 0.01);
    b.set(map, "raw_data", Plain::Bool(true)).unwrap();
    let st = mapped(&mut b, src, map);
    for (layer, pair) in [("rgba", "rg"), ("lens", "uv")] {
        b.set(st, "map_layer", Plain::from(layer)).unwrap();
        b.set(st, "channels", Plain::from(pair)).unwrap();
        let mut req = b.request(st, 1001., Some(p));
        req.layers = Some(&["rgba"]);
        let [u, v, _, a] = b.engine.render(&req).unwrap().pixels("rgba", p)[0];
        assert!((u - 0.25).abs() < 1e-6 && (v - 0.375).abs() < 1e-6 && a == 1.);
    }
}

#[test]
fn coordinate_exr_round_trip_preserves_float_uv_and_negative_window() {
    use protostar_nodes::write::write_frame;
    let mut b = Bench::new();
    let src = b.pattern("ramp:360x220");
    let map = warp(&mut b, src, "redistort");
    b.set(map, "overscan", Plain::Int(32)).unwrap();
    b.set(map, "output", Plain::from("stmap")).unwrap();
    let write = b.add("protostar.write@1", Some(map));
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("lens-32bit.exr");
    let filename = Plain::Str(path.to_string_lossy().replace('\\', "/"));
    b.set(write, "path", filename.clone()).unwrap();
    b.set(write, "precision", Plain::from("float")).unwrap();
    write_frame(&b.engine, &b.request(write, 1001., None)).unwrap();
    let back = b.add("protostar.read@1", None);
    b.set(back, "path", filename).unwrap();
    b.set(back, "raw_data", Plain::Bool(true)).unwrap();
    let r = Rect::new(-32, -32, 392, 252);
    let expected = b.render(map, Some(r)).unwrap();
    let actual = b.render(back, Some(r)).unwrap();
    assert_eq!(actual.info.data_window, r);
    assert_eq!(actual.pixels("rgba", r), expected.pixels("rgba", r));
    let live = mapped(&mut b, src, map);
    let from_file = mapped(&mut b, src, back);
    assert_eq!(
        b.render(live, Some(r)).unwrap().pixels("rgba", r),
        b.render(from_file, Some(r)).unwrap().pixels("rgba", r)
    );
}

#[test]
fn native_gpu_lens_to_map_and_identity_cover_every_tile() {
    let Ok(gpu) = protostar_gpu::Gpu::open() else { return };
    let exec = protostar_nodes::gpu::executor(gpu);
    let mut b = Bench::new();
    let src = b.pattern("checker:960x540");
    let uv = b.add(LENS, Some(src));
    b.set(uv, "output", Plain::from("stmap")).unwrap();
    let identity = mapped(&mut b, src, uv);
    let r = Rect::size(960, 540);
    let gpu = |b: &Bench, id| exec.render(&b.engine, &b.request(id, 1001., None)).unwrap().pixels("rgba", r);
    assert_eq!(gpu(&b, src), gpu(&b, identity));
    for dir in ["undistort", "redistort"] {
        let a = warp(&mut b, src, dir);
        let map = warp(&mut b, src, dir);
        b.set(map, "output", Plain::from("stmap")).unwrap();
        let st = mapped(&mut b, src, map);
        let direct = gpu(&b, a);
        let warped = gpu(&b, st);
        let peak =
            direct.iter().flatten().zip(warped.iter().flatten()).map(|(a, b)| (a - b).abs()).fold(0_f32, f32::max);
        eprintln!("GPU direct vs ST map for {dir}, peak {peak}");
        assert!(peak <= 0.001);
    }
}
