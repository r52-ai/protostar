// SPDX-License-Identifier: MIT OR Apache-2.0
//! Proxy scales (ADR 0044): a render at ½ or ¼ against the full render
//! averaged down. Read and pointwise nodes match it exactly; a node that
//! resamples or draws matches it closely, its edges filtered at the
//! smaller scale. The GPU matches the CPU at a proxy scale, and a full
//! render after a proxy one is still full.

use std::path::{Path, PathBuf};

use protostar_engine::{Proxy, Rect, Rendered, Request};
use protostar_graph::shape::{FeatherType, Point, Shape};
use protostar_graph::{Id, Plain};
use protostar_nodes::testing::Bench;
use rusty_exr::{AttributeValue, Box2i, Channel, EncodeOptions, Image, Samples};

fn dir(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join("proxy").join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A 1100 × 700 plate of smooth waves, its data window starting 3 pixels
/// left of the format and 5 down, so the proxy's edges average in the
/// zeros beyond it. `tag` names its colour space.
fn write(path: &Path, tag: &str) {
    let dw = Box2i { x_min: -3, y_min: 5, x_max: 1096, y_max: 704 };
    let (w, h) = ((dw.x_max - dw.x_min + 1) as usize, (dw.y_max - dw.y_min + 1) as usize);
    let plane = |f: &dyn Fn(f32, f32) -> f32| {
        let mut v = Vec::with_capacity(w * h);
        for y in dw.y_min..=dw.y_max {
            for x in dw.x_min..=dw.x_max {
                v.push(f(x as f32, y as f32));
            }
        }
        Samples::F32(v)
    };
    let mut image = Image::new(1100, 700);
    image.data_window = dw;
    image.header.set("oiio:ColorSpace", AttributeValue::Text(tag.as_bytes().to_vec()));
    for (name, f) in [
        ("R", &(|x: f32, y: f32| 0.5 + 0.4 * (x / 37.0).sin() * (y / 53.0).cos()) as &dyn Fn(f32, f32) -> f32),
        ("G", &|x, _| x / 1100.0),
        ("B", &|_, y| y / 700.0),
        ("A", &|x, y| if (x / 90.0).sin() * (y / 70.0).sin() > 0.0 { 1.0 } else { 0.5 }),
    ] {
        image.channels.push(Channel::new(name, w, h, plane(f)));
    }
    let bytes = rusty_exr::encode(&image, &EncodeOptions::new(rusty_exr::Compression::Zip)).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn read(bench: &mut Bench, path: &Path) -> Id {
    let id = bench.add("protostar.read@1", None);
    bench.set(id, "path", Plain::Str(path.to_string_lossy().replace('\\', "/"))).unwrap();
    id
}

/// The render over its whole data window, beyond the format too.
fn render(bench: &Bench, node: Id, output: &str, proxy: Proxy) -> Rendered {
    let req = Request { proxy, ..bench.request_output(node, output, 1001.0, None) };
    let window = bench.engine.info(&req).unwrap().data_window;
    bench.engine.render(&Request { region: Some(window), ..req }).unwrap()
}

/// The full render averaged down to `proxy`, over the proxy render's data
/// window, and the proxy render's pixels there.
fn both(full: &Rendered, small: &Rendered, proxy: Proxy, layer: &str) -> (Vec<[f32; 4]>, Vec<[f32; 4]>) {
    let k = proxy.factor();
    // A node that filters pads its window by the filter's reach in proxy
    // pixels, so the proxy's window may be a little larger.
    let r = small.info.data_window.union(&proxy.rect(full.info.data_window));
    let big = Rect::new(r.x0 * k, r.y0 * k, r.x1 * k, r.y1 * k);
    let px = full.pixels(layer, big);
    let bw = big.width() as usize;
    let mut want = Vec::new();
    for y in 0..r.height() as usize {
        for x in 0..r.width() as usize {
            let mut sum = [0.0f32; 4];
            for dy in 0..k as usize {
                for dx in 0..k as usize {
                    let p = px[(y * k as usize + dy) * bw + x * k as usize + dx];
                    for c in 0..4 {
                        sum[c] += p[c] / (k * k) as f32;
                    }
                }
            }
            want.push(sum);
        }
    }
    (want, small.pixels(layer, r))
}

/// The largest and the mean difference, over every channel.
fn off(want: &[[f32; 4]], got: &[[f32; 4]]) -> (f32, f32) {
    let mut worst = 0.0f32;
    let mut sum = 0.0f64;
    for (w, g) in want.iter().zip(got) {
        for c in 0..4 {
            let d = (w[c] - g[c]).abs();
            worst = worst.max(d);
            sum += f64::from(d);
        }
    }
    (worst, (sum / (want.len() * 4).max(1) as f64) as f32)
}

fn check(bench: &Bench, node: Id, output: &str, layer: &str, worst: f32, mean: f32) {
    let full = render(bench, node, output, Proxy::Full);
    for proxy in [Proxy::Half, Proxy::Quarter] {
        let small = render(bench, node, output, proxy);
        assert_eq!(small.info.format, proxy.format(full.info.format), "{proxy:?}");
        let window = proxy.rect(full.info.data_window);
        assert!(small.info.data_window.union(&window) == small.info.data_window, "{proxy:?}: {window:?} isn't in it");
        let (want, got) = both(&full, &small, proxy, layer);
        let (w, m) = off(&want, &got);
        assert!(w <= worst && m <= mean, "{proxy:?}: off by {w} at worst, {m} on average");
    }
}

fn from_matte(bench: &mut Bench, node: Id, roto: Id) {
    let source = protostar_graph::Source { node: roto, port: "matte".into() };
    bench.comp.connect(&bench.registry, node, "in", source).unwrap();
}

fn int_pair(x: i64, y: i64) -> Plain {
    Plain::List(vec![Plain::Float(x as f64), Plain::Float(y as f64)])
}

#[test]
fn read_and_pointwise_nodes_match_the_full_render_averaged() {
    let d = dir("pointwise");
    let file = d.join("plate.exr");
    write(&file, "ACEScg");
    let mut bench = Bench::new();
    let plate = read(&mut bench, &file);
    check(&bench, plate, "out", "rgba", 1e-5, 1e-6);
    let grade = bench.add("protostar.grade@1", Some(plate));
    bench.set(grade, "multiply", Plain::floats([2.0, 0.5, 1.5, 1.0])).unwrap();
    check(&bench, grade, "out", "rgba", 1e-5, 1e-6);
    // Whole pixels at every scale: moved, not resampled.
    let moved = bench.add("protostar.transform@1", Some(grade));
    bench.set(moved, "translate", int_pair(40, -24)).unwrap();
    check(&bench, moved, "out", "rgba", 1e-5, 1e-6);

    // A file in sRGB: converted to the working space before it is averaged.
    let srgb = d.join("srgb.exr");
    write(&srgb, "sRGB Encoded Rec.709 (sRGB)");
    let mut bench = Bench::new();
    let plate = read(&mut bench, &srgb);
    check(&bench, plate, "out", "rgba", 1e-4, 1e-6);
}

#[test]
fn resampling_and_drawing_match_closely() {
    let d = dir("resampled");
    let file = d.join("plate.exr");
    write(&file, "ACEScg");
    let mut bench = Bench::new();
    let plate = read(&mut bench, &file);
    let turned = bench.add("protostar.transform@1", Some(plate));
    bench.set(turned, "rotate", Plain::Float(10.0)).unwrap();
    bench.set(turned, "center", int_pair(550, 350)).unwrap();
    bench.set(turned, "translate", int_pair(31, 17)).unwrap();
    // The edges of the image and of the alpha's steps are filtered at the
    // smaller scale; the smooth inside matches.
    check(&bench, turned, "out", "rgba", 0.35, 0.003);
    let sized = bench.add("protostar.reformat@1", Some(plate));
    bench.set(sized, "width", Plain::Int(640)).unwrap();
    bench.set(sized, "height", Plain::Int(480)).unwrap();
    check(&bench, sized, "out", "rgba", 0.2, 0.002);

    // A feathered shape drawn at the smaller scale, eroded.
    let corner = |x: f64, y: f64| Point { at: [x, y], ..Point::default() };
    let shape = Shape {
        name: None,
        points: vec![corner(200.0, 120.0), corner(900.0, 160.0), corner(820.0, 600.0), corner(260.0, 560.0)],
        feather_points: vec![Point::default(); 4],
        feather: 24.0,
        feather_type: FeatherType::Smooth,
        falloff: 1.0,
        opacity: 1.0,
        invert: false,
        enabled: true,
    };
    let roto = bench.add("protostar.roto@1", None);
    bench.set(roto, "shapes", Plain::List(vec![shape.to_plain()])).unwrap();
    check(&bench, roto, "matte", "rgba", 0.05, 0.001);
    let eroded = bench.add("protostar.erode@1", None);
    from_matte(&mut bench, eroded, roto);
    bench.set(eroded, "size", Plain::Float(12.0)).unwrap();
    check(&bench, eroded, "out", "rgba", 0.05, 0.001);
}

#[test]
fn a_full_render_after_a_proxy_one_is_full() {
    let d = dir("cache");
    let file = d.join("plate.exr");
    write(&file, "ACEScg");
    let mut bench = Bench::new();
    let plate = read(&mut bench, &file);
    let grade = bench.add("protostar.grade@1", Some(plate));
    bench.set(grade, "multiply", Plain::floats([2.0, 2.0, 2.0, 1.0])).unwrap();
    let first = render(&bench, grade, "out", Proxy::Full);
    let half = render(&bench, grade, "out", Proxy::Half);
    assert_eq!(half.stats.tiles_cached, 0, "a proxy has its own tiles");
    let again = render(&bench, grade, "out", Proxy::Full);
    assert_eq!(again.stats.tiles_rendered, 0);
    let r = first.info.data_window;
    assert_eq!(again.pixels("rgba", r), first.pixels("rgba", r));
}

#[test]
fn the_gpu_matches_the_cpu_at_a_proxy_scale() {
    let gpu = match protostar_gpu::Gpu::open() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("skipped: {e}");
            return;
        }
    };
    let exec = protostar_nodes::gpu::executor(gpu);
    let d = dir("gpu");
    let file = d.join("plate.exr");
    write(&file, "ACEScg");
    let mut bench = Bench::new();
    let plate = read(&mut bench, &file);
    let grade = bench.add("protostar.grade@1", Some(plate));
    bench.set(grade, "gain", Plain::floats([1.4, 1.1, 0.8, 1.0])).unwrap();
    let turned = bench.add("protostar.transform@1", Some(grade));
    bench.set(turned, "rotate", Plain::Float(10.0)).unwrap();
    bench.set(turned, "translate", int_pair(31, 17)).unwrap();
    let shape = Shape {
        name: None,
        points: [[200.0, 120.0], [900.0, 160.0], [820.0, 600.0]]
            .into_iter()
            .map(|at| Point { at, ..Point::default() })
            .collect(),
        feather_points: vec![Point::default(); 3],
        feather: 16.0,
        feather_type: FeatherType::Linear,
        falloff: 1.0,
        opacity: 1.0,
        invert: false,
        enabled: true,
    };
    let roto = bench.add("protostar.roto@1", None);
    bench.set(roto, "shapes", Plain::List(vec![shape.to_plain()])).unwrap();
    let eroded = bench.add("protostar.erode@1", None);
    from_matte(&mut bench, eroded, roto);
    bench.set(eroded, "size", Plain::Float(6.0)).unwrap();
    let blurred = bench.add("protostar.edge-blur@1", Some(eroded));
    bench.set(blurred, "size", int_pair(9, 9)).unwrap();
    for (proxy, node) in [Proxy::Half, Proxy::Quarter].into_iter().flat_map(|p| [(p, turned), (p, blurred)]) {
        let req = Request { proxy, ..bench.request(node, 1001.0, None) };
        let cpu = bench.engine.render(&req).unwrap();
        let gpu = exec.render(&bench.engine, &req).unwrap();
        assert_eq!(gpu.info.data_window, cpu.info.data_window);
        let r = cpu.info.data_window;
        let (g, c) = (gpu.pixels("rgba", r), cpu.pixels("rgba", r));
        let worst = g
            .iter()
            .zip(&c)
            .flat_map(|(g, c)| (0..4).map(move |s| (g[s] - c[s]).abs() / c[s].abs().max(1.0)))
            .fold(0.0f32, f32::max);
        assert!(worst <= 1e-3, "{proxy:?}: off by {worst}");
    }
}
