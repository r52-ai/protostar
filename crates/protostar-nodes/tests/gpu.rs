// SPDX-License-Identifier: MIT OR Apache-2.0
//! The GPU against the CPU (ADR 0013, ADR 0015): every case of every node's
//! `tests/cases.toml`, at 600 × 300 so it spans tiles, rendered both ways.
//! Images travel between nodes as half floats on the GPU, so the two agree
//! to 1e-3 of the value (of 1, below 1). Skipped when there is no GPU.

use std::sync::OnceLock;

use protostar_engine::Rect;
use protostar_gpu::{Gpu, GpuExecutor};
use protostar_graph::manifest::Manifest;
use protostar_graph::{Plain, PortType};
use protostar_nodes::BUILTINS;
use protostar_nodes::resample::Filter;
use protostar_nodes::testing::{Bench, cases_at};

fn executor() -> Option<&'static GpuExecutor> {
    static EXEC: OnceLock<Option<GpuExecutor>> = OnceLock::new();
    EXEC.get_or_init(|| match Gpu::open() {
        Ok(gpu) => {
            eprintln!("GPU: {} ({})", gpu.name, gpu.backend);
            Some(protostar_nodes::gpu::executor(gpu))
        }
        Err(e) => {
            eprintln!("skipped: {e}");
            None
        }
    })
    .as_ref()
}

const TOLERANCE: f32 = 1e-3;

/// The biggest difference, as a share of the value (of 1, below 1), and
/// where it is.
fn worst(gpu: &[[f32; 4]], cpu: &[[f32; 4]]) -> (f32, usize) {
    let mut out = (0.0f32, 0);
    for (i, (g, c)) in gpu.iter().zip(cpu).enumerate() {
        for s in 0..4 {
            let e = if g[s] == c[s] { 0.0 } else { (g[s] - c[s]).abs() / c[s].abs().max(1.0) };
            let e = if e.is_nan() { f32::INFINITY } else { e };
            if e > out.0 {
                out = (e, i);
            }
        }
    }
    out
}

/// Every case of `folder`, GPU against CPU; the failures.
fn compare(exec: &GpuExecutor, folder: &str, m: &Manifest) -> Vec<String> {
    let ty = m.type_ref().to_string();
    let mut fails = Vec::new();
    for (_, case) in cases_at(folder, &ty, Some((600, 300))) {
        let req = case.bench.request_output(case.node, &case.output, 1001.0, None);
        let cpu = match case.bench.engine.render(&req) {
            Ok(r) => r,
            Err(_) => continue, // a case that expects an error
        };
        let gpu = match exec.render(&case.bench.engine, &req) {
            Ok(r) => r,
            Err(e) => {
                fails.push(format!("{folder}/{}: {e}", case.name));
                continue;
            }
        };
        if gpu.info != cpu.info {
            fails.push(format!("{folder}/{}: the GPU's image info differs", case.name));
            continue;
        }
        for l in &cpu.info.layers {
            let (g, c) = (gpu.pixels(&l.name, cpu.region), cpu.pixels(&l.name, cpu.region));
            let (e, i) = worst(&g, &c);
            if e > TOLERANCE {
                let w = cpu.region.width().max(1) as usize;
                let (x, y) = (cpu.region.x0 + (i % w) as i32, cpu.region.y0 + (i / w) as i32);
                fails.push(format!(
                    "{folder}/{} {}: off by {e:.2e} at {x},{y}: GPU {:?}, CPU {:?}",
                    case.name, l.name, g[i], c[i]
                ));
            }
        }
    }
    fails
}

fn has_image_input(m: &Manifest) -> bool {
    m.inputs.iter().any(|(name, spec)| name != "mask" && matches!(spec.ty, PortType::Image | PortType::Matte))
}

#[test]
fn every_case_matches_the_cpu() {
    let Some(exec) = executor() else { return };
    let mut fails = Vec::new();
    for b in BUILTINS {
        let m = Manifest::parse(b.manifest).unwrap();
        if has_image_input(&m) {
            fails.extend(compare(exec, b.folder, &m));
        }
    }
    assert!(fails.is_empty(), "{} failures:\n{}", fails.len(), fails.join("\n"));
}

/// The nodes that make an image from nothing, which no case drives.
#[test]
fn generators_match_the_cpu() {
    let Some(exec) = executor() else { return };
    let colours = [0.2, 1.5, 0.0, 0.5];
    let sets: Vec<(&str, Vec<(&str, Plain)>)> = vec![
        ("protostar.constant@1", vec![("colour", Plain::floats(colours))]),
        ("protostar.ramp@1", vec![]),
        ("protostar.ramp@1", vec![("shape", Plain::from("radial")), ("ease", Plain::from("smooth"))]),
        ("protostar.ramp@1", vec![("start", pair(1700.0, 900.0)), ("end", pair(300.0, 40.0))]),
        ("protostar.noise@1", vec![]),
        ("protostar.noise@1", vec![("kind", Plain::from("turbulence")), ("octaves", Plain::Int(8))]),
        (
            "protostar.noise@1",
            vec![("size", float(37.0)), ("speed", float(0.13)), ("seed", Plain::Int(7)), ("contrast", float(3.0))],
        ),
        ("protostar.noise@1", vec![("lacunarity", float(2.7)), ("offset", pair(-400.0, 33.3))]),
        ("protostar.text@1", vec![]),
        ("protostar.shape@1", vec![("corner", float(40.0)), ("rotate", float(20.0)), ("border", float(9.0))]),
        (
            "protostar.shape@1",
            vec![("shape", Plain::from("ellipse")), ("softness", float(80.0)), ("colour", Plain::floats(colours))],
        ),
    ];
    let mut fails = Vec::new();
    for (ty, params) in &sets {
        let mut bench = Bench::new();
        let node = bench.add(ty, None);
        for (k, v) in params {
            bench.set(node, k, v.clone()).unwrap();
        }
        let req = bench.request(node, 1133.0, None);
        let cpu = bench.engine.render(&req).unwrap();
        let gpu = exec.render(&bench.engine, &req).unwrap();
        let (g, c) = (gpu.pixels("rgba", cpu.region), cpu.pixels("rgba", cpu.region));
        let (e, i) = worst(&g, &c);
        if e > TOLERANCE {
            fails.push(format!("{ty} {params:?}: off by {e:.2e} at {i}: GPU {:?}, CPU {:?}", g[i], c[i]));
        }
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// A glow and a defocus wide enough that their passes go to the GPU in
/// several submits.
#[test]
fn wide_filters_match_the_cpu() {
    let Some(exec) = executor() else { return };
    let mut fails = Vec::new();
    fails.extend(one(exec, "protostar.blur@1", &[("size", pair(180.0, 60.0))], true));
    let glow = [("size", float(140.0)), ("widths", Plain::floats([0.6, 1.0, 1.7])), ("stretch", float(1.6))];
    fails.extend(one(exec, "protostar.glow@1", &glow, false));
    fails.extend(one(exec, "protostar.defocus@1", &[("size", float(24.5))], false));
    fails.extend(one(
        exec,
        "protostar.defocus@1",
        &[
            ("aperture", Plain::from("blades")),
            ("blades", Plain::Int(5)),
            ("rotation", float(28.)),
            ("size", float(11.25)),
            ("aspect", float(0.55)),
            ("roundness", float(0.22)),
        ],
        true,
    ));
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// Defocus by a depth layer as renders hold it: full floats in a file, from
/// half a metre to 60, with patches of nothing.
#[test]
fn defocus_by_a_files_depth_matches_the_cpu() {
    use protostar_io::write::{ExrOptions, LayerData, compression_named, write_exr};
    let Some(exec) = executor() else { return };
    let (w, h) = (300usize, 200usize);
    let at = |i: usize| ((i % w) as f32, (i / w) as f32);
    let lit = |x: f32, y: f32| (x as u32 / 7 + y as u32 / 11).is_multiple_of(5);
    let colour: Vec<[f32; 4]> = (0..w * h)
        .map(|i| {
            let (x, y) = at(i);
            if lit(x, y) { [6.0, 2.5, 0.75, 1.0] } else { [0.125, x / 300.0, y / 200.0, 0.5] }
        })
        .collect();
    let depth: Vec<[f32; 4]> = (0..w * h)
        .map(|i| {
            let (x, y) = at(i);
            let near = 0.5 + 59.5 * (x / 300.0) + 0.37 * (y * 0.1).sin().abs();
            [if (x as u32 / 40 + y as u32 / 40) % 4 == 3 { 0.0 } else { near }, 0.0, 0.0, 0.0]
        })
        .collect();
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("defocus-depth.exr");
    let names = |s: &str| s.chars().map(String::from).collect::<Vec<_>>();
    let (rgba, z) = (names("rgba"), names("z"));
    let layers = [
        LayerData { name: "rgba", channels: &rgba, px: &colour, half: true },
        LayerData { name: "depth", channels: &z, px: &depth, half: false },
    ];
    let opts = ExrOptions {
        compression: compression_named("zip").unwrap(),
        text: vec![("oiio:ColorSpace".into(), "ACEScg".into())],
        fps: None,
    };
    let window = protostar_io::exr::Window { x_min: 0, y_min: 0, x_max: w as i32 - 1, y_max: h as i32 - 1 };
    write_exr(&path, w as u32, h as u32, window, &layers, &opts).unwrap();

    let mut bench = Bench::new();
    let read = bench.add("protostar.read@1", None);
    bench.set(read, "path", Plain::from(path.to_string_lossy().replace('\\', "/").as_str())).unwrap();
    let node = bench.add("protostar.defocus@1", Some(read));
    for (k, v) in
        [("mode", Plain::from("depth")), ("size", float(9.0)), ("focus", float(7.3)), ("maximum", float(16.0))]
    {
        bench.set(node, k, v).unwrap();
    }
    for shaped in [false, true] {
        if shaped {
            for (k, v) in [
                ("aperture", Plain::from("blades")),
                ("blades", Plain::Int(7)),
                ("rotation", float(-33.)),
                ("aspect", float(1.65)),
                ("roundness", float(0.15)),
            ] {
                bench.set(node, k, v).unwrap();
            }
        }
        let req = bench.request(node, 1001.0, None);
        let cpu = bench.engine.render(&req).unwrap();
        let gpu = exec.render(&bench.engine, &req).unwrap();
        let (g, c) = (gpu.pixels("rgba", cpu.region), cpu.pixels("rgba", cpu.region));
        let (e, i) = worst(&g, &c);
        assert!(e <= TOLERANCE, "off by {e:.2e} at pixel {i}: GPU {:?}, CPU {:?}", g[i], c[i]);
    }
}

/// One node on a 600 × 300 checker (and a ramp as the mask), GPU against
/// CPU over the whole output; the failure, if any.
fn one(exec: &GpuExecutor, ty: &str, params: &[(&str, Plain)], mask: bool) -> Option<String> {
    let mut bench = Bench::new();
    let src = bench.source(ty, None, "checker:600x300");
    let node = bench.add(ty, Some(src));
    if mask {
        let m = bench.pattern("ramp:600x300");
        bench.connect(node, "mask", m);
    }
    for (k, v) in params {
        bench.set(node, k, v.clone()).unwrap();
    }
    let req = bench.request(node, 1001.0, None);
    let cpu = bench.engine.render(&req).unwrap();
    let gpu = match exec.render(&bench.engine, &req) {
        Ok(g) => g,
        Err(e) => return Some(format!("{ty} {params:?}: {e}")),
    };
    let (g, c) = (gpu.pixels("rgba", cpu.region), cpu.pixels("rgba", cpu.region));
    let (e, i) = worst(&g, &c);
    let bad = g.iter().zip(&c).filter(|(g, c)| worst(&[**g], &[**c]).0 > TOLERANCE).count();
    (e > TOLERANCE)
        .then(|| format!("{ty} {params:?}: off by {e:.2e} at pixel {i} ({bad} pixels): GPU {:?}, CPU {:?}", g[i], c[i]))
}

#[test]
fn hue_gpu_matches_reference_and_mask() {
    let Some(exec) = executor() else { return };
    let builtin = BUILTINS.iter().find(|n| n.folder == "hue-correct").unwrap();
    let failures = compare(exec, "hue-correct", &Manifest::parse(builtin.manifest).unwrap());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    let points = protostar_graph::curve::value;
    let params = [
        ("saturation", points(&[[20., 0.1], [100., 0.7], [310., 1.05]])),
        ("hue", points(&[[30., -12.], [210., 20.]])),
        ("luminance", points(&[[20., 0.15], [330., -0.1]])),
        ("mix", float(0.75)),
    ];
    if let Some(e) = one(exec, "protostar.hue-correct@1", &params, true) {
        panic!("{e}");
    }
}

#[test]
fn curves_match_cpu_with_mask_and_hdr_points() {
    let Some(exec) = executor() else { return };
    let ty = "protostar.curves@1";
    let builtin = BUILTINS.iter().find(|n| n.folder == "curves").unwrap();
    let failures = compare(exec, "curves", &Manifest::parse(builtin.manifest).unwrap());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    let master =
        protostar_graph::curve::value(&[[-1., -0.2], [0., 0.05], [0.35, 0.7], [0.7, 0.76], [1., 0.94], [2., 1.4]]);
    let red = protostar_graph::curve::value(&[[0., 0.], [0.7, 0.6], [1., 1.]]);
    for interpolation in ["linear", "smooth"] {
        let params = [
            ("master", master.clone()),
            ("red", red.clone()),
            ("mix", float(0.75)),
            ("interpolation", Plain::from(interpolation)),
        ];
        if let Some(failure) = one(exec, ty, &params, true) {
            panic!("{failure}");
        }
    }
}

fn float(v: f64) -> Plain {
    Plain::Float(v)
}

fn pair(x: f64, y: f64) -> Plain {
    Plain::List(vec![Plain::Float(x), Plain::Float(y)])
}

#[test]
fn warps_match_the_cpu() {
    let Some(exec) = executor() else { return };
    let moves: Vec<Vec<(&str, Plain)>> = vec![
        vec![("rotate", float(17.0)), ("translate", pair(3.3, -7.71))],
        vec![("rotate", float(63.0))],
        vec![("rotate", float(90.0))],
        vec![("rotate", float(-135.5)), ("scale", pair(0.8, 1.1))],
        vec![("scale", pair(0.37, 0.52))],
        vec![("scale", pair(2.6, 1.7)), ("center", pair(40.0, -20.0))],
        vec![("skew_x", float(0.3)), ("skew_y", float(-0.2))],
        vec![("translate", pair(0.5, 0.25))],
        vec![("scale", pair(0.0, 1.0))],
    ];
    let mut fails = Vec::new();
    for filter in Filter::ALL {
        for m in &moves {
            let mut params = m.clone();
            params.push(("filter", Plain::from(filter.name())));
            fails.extend(one(exec, "protostar.transform@1", &params, false));
        }
    }
    // A card leaning away, then one shrunk to a seventh, which reads most.
    for (tl, tr, br, bl) in [
        ((40.0, 30.0), (260.0, 70.0), (300.0, 210.0), (10.0, 180.0)),
        ((20.0, 20.0), (70.0, 24.0), (66.0, 60.0), (24.0, 52.0)),
    ] {
        let corner = |(x, y): (f64, f64)| pair(x, y);
        let pin = [
            ("top_left", corner(tl)),
            ("top_right", corner(tr)),
            ("bottom_right", corner(br)),
            ("bottom_left", corner(bl)),
        ];
        fails.extend(one(exec, "protostar.corner-pin@1", &pin, false));
    }
    let masked = [("rotate", float(30.0)), ("mix", float(0.6))];
    fails.extend(one(exec, "protostar.transform@1", &masked, true));
    for (w, h, resize) in [(257, 131, "fit"), (1280, 720, "fill"), (900, 200, "none"), (77, 300, "fill")] {
        for filter in ["cubic", "impulse", "lanczos6", "mitchell"] {
            let params = [
                ("width", Plain::Int(w)),
                ("height", Plain::Int(h)),
                ("resize", Plain::from(resize)),
                ("filter", Plain::from(filter)),
            ];
            fails.extend(one(exec, "protostar.reformat@1", &params, false));
        }
    }
    for size in [0.3, 2.4, -3.7, 6.5] {
        fails.extend(one(exec, "protostar.erode@1", &[("size", float(size))], false));
    }
    // Two passes, across then down, so every size stays on the GPU.
    for (filter, w, h, width) in [
        ("gaussian", 0.7, 0.7, 2.0),
        ("gaussian", 3.0, 3.0, 0.3),
        ("gaussian", 20.0, 20.0, 2.0),
        ("gaussian", 12.0, 0.0, 1.0),
        ("box", 4.3, 9.0, 2.0),
        ("triangle", 6.5, 2.5, 5.0),
        ("quadratic", 20.0, 7.0, 2.0),
    ] {
        let params =
            [("size", Plain::floats(vec![w, h])), ("filter", Plain::from(filter)), ("edge_width", float(width))];
        fails.extend(one(exec, "protostar.edge-blur@1", &params, false));
    }
    assert!(fails.is_empty(), "{} failures:\n{}", fails.len(), fails.join("\n"));
}

/// A comp's worth of nodes, from a file on disk to a Write, GPU against
/// CPU: Read runs on the CPU and is uploaded, the rest stay on the GPU.
#[test]
fn a_chain_matches_the_cpu() {
    let Some(exec) = executor() else { return };
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("gpu-chain");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let slash = |p: &std::path::Path| p.to_string_lossy().replace('\\', "/");

    let mut bench = Bench::new();
    let ramp = bench.pattern("ramp:700x400");
    let w = bench.add("protostar.write@1", Some(ramp));
    bench.set(w, "path", Plain::Str(format!("{}/plate.exr", slash(&dir)))).unwrap();
    let plate = protostar_nodes::write::write_frame(&bench.engine, &bench.request(w, 1001.0, None)).unwrap();

    let read = bench.add("protostar.read@1", None);
    bench.set(read, "path", Plain::Str(slash(&plate))).unwrap();
    let grade = bench.add("protostar.grade@1", Some(read));
    bench.set(grade, "gain", Plain::floats([1.4, 1.1, 0.8, 1.0])).unwrap();
    bench.set(grade, "gamma", Plain::floats([1.2, 1.2, 1.2, 1.0])).unwrap();
    let moved = bench.add("protostar.transform@1", Some(grade));
    bench.set(moved, "rotate", float(10.0)).unwrap();
    bench.set(moved, "scale", pair(0.7, 0.7)).unwrap();
    let back = bench.pattern("checker:700x400");
    let merge = bench.add("protostar.merge@1", Some(back));
    bench.connect(merge, "a", moved);
    bench.set(merge, "operation", Plain::from("screen")).unwrap();
    let premult = bench.add("protostar.premult@1", Some(merge));
    let out = bench.add("protostar.write@1", Some(premult));
    bench.set(out, "path", Plain::Str(format!("{}/out.exr", slash(&dir)))).unwrap();

    for region in [None, Some(protostar_engine::Rect::new(100, 50, 400, 250))] {
        let req = bench.request(out, 1001.0, region);
        let cpu = bench.engine.render(&req).unwrap();
        let gpu = exec.render(&bench.engine, &req).unwrap();
        assert_eq!(gpu.region, cpu.region);
        let (g, c) = (gpu.pixels("rgba", cpu.region), cpu.pixels("rgba", cpu.region));
        let (e, i) = worst(&g, &c);
        // Half floats at every step of five, so a little looser.
        assert!(e < 3e-3, "{region:?}: off by {e:.2e} at {i}: GPU {:?}, CPU {:?}", g[i], c[i]);
    }
}

/// M3's exit check, the GPU half: Read, Grade, ColourSpace and Write, with
/// each Write's file written twice, once rendered on the CPU and once on
/// the GPU, and the files compared. Each node's render agrees to 1e-3, as
/// every GPU case does, and so does the EXR: the ColourSpace hands the
/// Write ACEScct, which travels the GPU as f32, a log space's precision.
/// (As half, its rounding came back from log about 12 times bigger, up to
/// 6e-3.) The PNG, through the default display and view, agrees to one
/// 8-bit step.
#[test]
fn read_grade_colour_space_and_write_files_match_the_cpu() {
    let Some(exec) = executor() else { return };
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("gpu-exit");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let slash = |p: &std::path::Path| p.to_string_lossy().replace('\\', "/");

    let mut bench = Bench::new();
    let ramp = bench.pattern("ramp:700x400");
    let w = bench.add("protostar.write@1", Some(ramp));
    bench.set(w, "path", Plain::Str(format!("{}/plate.exr", slash(&dir)))).unwrap();
    let plate = protostar_nodes::write::write_frame(&bench.engine, &bench.request(w, 1001.0, None)).unwrap();

    let read = bench.add("protostar.read@1", None);
    bench.set(read, "path", Plain::Str(slash(&plate))).unwrap();
    bench.set(read, "colour_space", Plain::from("lin_rec709")).unwrap();
    let grade = bench.add("protostar.grade@1", Some(read));
    bench.set(grade, "lift", Plain::floats([0.02, 0.0, -0.01, 0.0])).unwrap();
    bench.set(grade, "gain", Plain::floats([1.6, 1.1, 0.8, 1.0])).unwrap();
    bench.set(grade, "gamma", Plain::floats([1.3, 1.0, 0.8, 1.0])).unwrap();
    bench.set(grade, "contrast", Plain::floats([1.2, 1.2, 1.2, 1.0])).unwrap();
    let space = bench.add("protostar.colour-space@1", Some(grade));
    bench.set(space, "to", Plain::from("ACEScct")).unwrap();
    let info = bench.engine.info(&bench.request(space, 1001.0, None)).unwrap();
    assert_eq!(info.layer("rgba").unwrap().precision, protostar_engine::Precision::Float, "log travels as f32");
    let mut writes = Vec::new();
    for device in ["cpu", "gpu"] {
        for (from, ext) in [(space, "exr"), (grade, "png")] {
            let w = bench.add("protostar.write@1", Some(from));
            bench.set(w, "path", Plain::Str(format!("{}/{device}.{ext}", slash(&dir)))).unwrap();
            writes.push((device, w));
        }
    }
    // Each node's render, GPU against CPU.
    for (what, n) in [("Read", read), ("Grade", grade), ("ColourSpace", space)] {
        let req = bench.request(n, 1001.0, None);
        let cpu = bench.engine.render(&req).unwrap();
        let gpu = exec.render(&bench.engine, &req).unwrap();
        let (g, c) = (gpu.pixels("rgba", cpu.region), cpu.pixels("rgba", cpu.region));
        let (e, i) = worst(&g, &c);
        assert!(e <= TOLERANCE, "{what}: off by {e:.2e} at {i}: GPU {:?}, CPU {:?}", g[i], c[i]);
    }
    let on_cpu = |r: &protostar_engine::Request<'_>| bench.engine.render(r);
    let on_gpu = |r: &protostar_engine::Request<'_>| exec.render(&bench.engine, r);
    for (device, w) in writes {
        let render: &dyn Fn(&protostar_engine::Request<'_>) -> _ = if device == "gpu" { &on_gpu } else { &on_cpu };
        protostar_nodes::write::write_frame_with(&bench.engine, &bench.request(w, 1001.0, None), render, &mut None)
            .unwrap();
    }

    let planes = |name: &str| {
        let f = protostar_io::exr::ExrFile::open(&dir.join(name)).unwrap();
        f.decode(0, None).unwrap()
    };
    let (cpu, gpu) = (planes("cpu.exr"), planes("gpu.exr"));
    assert_eq!(cpu.len(), gpu.len());
    for (c, g) in cpu.iter().zip(&gpu) {
        assert_eq!(c.name, g.name);
        let (e, i) = c
            .samples
            .iter()
            .zip(&g.samples)
            .map(|(c, g)| (g - c).abs() / c.abs().max(1.0))
            .enumerate()
            .fold((0.0f32, 0), |w, (i, e)| if e > w.0 { (e, i) } else { w });
        assert!(e <= TOLERANCE, "EXR {}: off by {e:.2e} at {i}: GPU {}, CPU {}", c.name, g.samples[i], c.samples[i]);
    }

    let pixels = |name: &str| {
        let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(dir.join(name)).unwrap()));
        let mut reader = decoder.read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut buf).unwrap();
        buf
    };
    let (cpu, gpu) = (pixels("cpu.png"), pixels("gpu.png"));
    assert_eq!(cpu.len(), 700 * 400 * 4);
    let worst = cpu.iter().zip(&gpu).map(|(c, g)| c.abs_diff(*g)).max().unwrap();
    assert!(worst <= 1, "PNG off by {worst} steps");
}

/// Both of a Keyer's outputs in one render, so the plan holds the node
/// twice: its keyed image graded, masked by its own matte.
#[test]
fn both_keyer_outputs_in_one_render_match_the_cpu() {
    let Some(exec) = executor() else { return };
    let mut bench = Bench::new();
    let plate = bench.pattern("ramp:700x400");
    let keyer = bench.add("protostar.keyer@1", Some(plate));
    bench.set(keyer, "screen_colour", Plain::floats([0.3, 0.8, 0.2, 1.0])).unwrap();
    let grade = bench.add("protostar.grade@1", Some(keyer));
    bench.set(grade, "gain", Plain::floats([2.0, 0.5, 1.5, 1.0])).unwrap();
    bench
        .comp
        .connect(&bench.registry, grade, "mask", protostar_graph::Source { node: keyer, port: "matte".into() })
        .unwrap();
    let req = bench.request(grade, 1001.0, None);
    assert_eq!(bench.engine.plan(&req).unwrap().len(), 4, "ramp, Keyer out, Keyer matte, Grade");
    let cpu = bench.engine.render(&req).unwrap();
    let gpu = exec.render(&bench.engine, &req).unwrap();
    let (g, c) = (gpu.pixels("rgba", cpu.region), cpu.pixels("rgba", cpu.region));
    let (e, i) = worst(&g, &c);
    assert!(e < 3e-3, "off by {e:.2e} at {i}: GPU {:?}, CPU {:?}", g[i], c[i]);
}

/// The GPU's tile cache: a second render takes every tile from it, a
/// change renders only the nodes downstream of it, and a moved view
/// renders only the tiles it hasn't seen, assembled with the cached ones.
/// Its own executor, so the other tests' tiles don't crowd it.
#[test]
fn the_cache_keeps_what_hasnt_changed() {
    let Ok(gpu) = Gpu::open() else { return };
    let exec = protostar_nodes::gpu::executor(gpu);
    let mut bench = Bench::new();
    let ramp = bench.pattern("ramp:1000x600");
    let grade = bench.add("protostar.grade@1", Some(ramp));
    bench.set(grade, "gain", Plain::floats([1.4, 1.1, 0.8, 1.0])).unwrap();
    let moved = bench.add("protostar.transform@1", Some(grade));
    bench.set(moved, "rotate", float(5.0)).unwrap();
    let back = bench.pattern("checker:1000x600");
    let merge = bench.add("protostar.merge@1", Some(back));
    bench.connect(merge, "a", moved);

    let check = |bench: &Bench, region: Option<protostar_engine::Rect>| {
        let req = bench.request(merge, 1001.0, region);
        let cpu = bench.engine.render(&req).unwrap();
        let gpu = exec.render(&bench.engine, &req).unwrap();
        let (g, c) = (gpu.pixels("rgba", cpu.region), cpu.pixels("rgba", cpu.region));
        let (e, i) = worst(&g, &c);
        assert!(e < 3e-3, "{region:?}: off by {e:.2e} at {i}: GPU {:?}, CPU {:?}", g[i], c[i]);
        (gpu.stats, g)
    };

    let (first, pixels) = check(&bench, None);
    assert_eq!((first.tiles_cached, first.nodes), (0, 5));
    let (again, same) = check(&bench, None);
    assert_eq!(again.tiles_rendered, 0, "{again:?}");
    assert_eq!(again.tiles_cached, 12, "the merge's tiles alone: nothing upstream is asked for");
    assert_eq!(same, pixels, "the cached tiles are the rendered ones");

    // A change to the grade: the ramp and the checker stay cached.
    bench.set(grade, "gain", Plain::floats([0.6, 1.1, 1.3, 1.0])).unwrap();
    let (changed, _) = check(&bench, None);
    assert_eq!(changed.tiles_cached, 2 * 12, "{changed:?}");
    assert_eq!(changed.tiles_rendered, 3 * 12, "{changed:?}");

    // A view half over what's been rendered and half beyond the frame.
    let view = protostar_engine::Rect::new(700, 300, 1300, 700);
    let (moved_view, _) = check(&bench, Some(view));
    assert!(moved_view.tiles_cached > 0 && moved_view.tiles_rendered > 0, "{moved_view:?}");
    let (still, _) = check(&bench, Some(view));
    assert_eq!(still.tiles_rendered, 0, "{still:?}");
    // And the whole frame again, its tiles now spread over two renders'
    // textures.
    let (whole, _) = check(&bench, None);
    assert_eq!(whole.tiles_rendered, 0, "{whole:?}");

    let stats = exec.cache_stats();
    assert!(stats.hits > 0 && stats.bytes > 0 && stats.bytes <= stats.budget, "{stats:?}");
    // No room: everything renders, and the cache lets every texture go.
    exec.set_cache_budget(0);
    assert_eq!(exec.cache_stats().bytes, 0);
    let (none, _) = check(&bench, None);
    assert_eq!(none.tiles_cached, 0, "{none:?}");
    assert_eq!(exec.cache_stats().tiles, 0);
}

/// The filters on a matte whose data window sits inside its format, across
/// tiles: the edge pixels repeat past it and the window grows (ADR 0019),
/// and EdgeBlur's first pass fills the tiles its second reads (ADR 0020).
/// GPU against CPU over the whole grown window.
#[test]
fn filters_on_a_window_inside_the_format_match_the_cpu() {
    let Some(exec) = executor() else { return };
    let mut fails = Vec::new();
    let settings: Vec<(&str, Vec<(&str, Plain)>)> = vec![
        ("protostar.edge-blur@1", vec![("size", Plain::floats(vec![6.0, 2.5]))]),
        ("protostar.edge-blur@1", vec![("size", Plain::floats(vec![20.0, 9.0])), ("filter", Plain::from("box"))]),
        ("protostar.erode@1", vec![("size", float(-2.4))]),
        ("protostar.erode@1", vec![("size", float(1.7))]),
    ];
    for (ty, params) in settings {
        let mut bench = Bench::new();
        let src = bench.matte_pattern_in("checker:600x300", Rect::new(37, 21, 555, 270));
        let node = bench.add(ty, Some(src));
        for (k, v) in &params {
            bench.set(node, k, v.clone()).unwrap();
        }
        let window = bench.engine.info(&bench.request(node, 1001.0, None)).unwrap().data_window;
        let req = bench.request(node, 1001.0, Some(window));
        let cpu = bench.engine.render(&req).unwrap();
        let gpu = match exec.render(&bench.engine, &req) {
            Ok(g) => g,
            Err(e) => {
                fails.push(format!("{ty} {params:?}: {e}"));
                continue;
            }
        };
        let (g, c) = (gpu.pixels("rgba", window), cpu.pixels("rgba", window));
        let (e, i) = worst(&g, &c);
        if e > TOLERANCE {
            fails.push(format!(
                "{ty} {params:?} over {window:?}: off by {e:.2e} at pixel {i}: GPU {:?}, CPU {:?}",
                g[i], c[i]
            ));
        }
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// MatteOp's operations on mattes whose data windows differ, across
/// tiles, with a garbage matte: GPU against CPU over the whole window.
#[test]
fn matte_ops_on_unlike_windows_match_the_cpu() {
    let Some(exec) = executor() else { return };
    let mut fails = Vec::new();
    for op in ["max", "min", "multiply", "subtract", "invert"] {
        for garbage in [false, true] {
            let mut bench = Bench::new();
            let a = bench.matte_pattern_in("checker:600x300", Rect::new(37, 21, 555, 270));
            let b = bench.matte_pattern_in("ramp:600x300", Rect::new(300, 0, 600, 200));
            let node = bench.add("protostar.matte-op@1", Some(a));
            bench.connect(node, "b", b);
            if garbage {
                let g = bench.matte_pattern("point:600x300:310,150");
                bench.connect(node, "garbage", g);
            }
            bench.set(node, "op", Plain::from(op)).unwrap();
            let window = bench.engine.info(&bench.request(node, 1001.0, None)).unwrap().data_window;
            let req = bench.request(node, 1001.0, Some(window));
            let cpu = bench.engine.render(&req).unwrap();
            let gpu = match exec.render(&bench.engine, &req) {
                Ok(g) => g,
                Err(e) => {
                    fails.push(format!("{op}, garbage {garbage}: {e}"));
                    continue;
                }
            };
            let (g, c) = (gpu.pixels("rgba", window), cpu.pixels("rgba", window));
            let (e, i) = worst(&g, &c);
            if e > TOLERANCE {
                fails.push(format!(
                    "{op}, garbage {garbage}: off by {e:.2e} at pixel {i}: GPU {:?}, CPU {:?}",
                    g[i], c[i]
                ));
            }
        }
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// CopyMatte on an image and a matte whose data windows differ, across
/// tiles, with and without premultiplying: GPU against CPU over the whole
/// window.
#[test]
fn copy_matte_on_unlike_windows_matches_the_cpu() {
    let Some(exec) = executor() else { return };
    let mut fails = Vec::new();
    for premultiply in [true, false] {
        let mut bench = Bench::new();
        let image = bench.pattern("ramp:600x300");
        bench.set(image, "window", Plain::floats(vec![0.0, 40.0, 420.0, 300.0])).unwrap();
        let matte = bench.matte_pattern_in("checker:600x300", Rect::new(37, 21, 555, 270));
        let node = bench.add("protostar.copy-matte@1", Some(image));
        bench.connect(node, "matte", matte);
        bench.set(node, "premultiply", Plain::Bool(premultiply)).unwrap();
        let window = bench.engine.info(&bench.request(node, 1001.0, None)).unwrap().data_window;
        let req = bench.request(node, 1001.0, Some(window));
        let cpu = bench.engine.render(&req).unwrap();
        let gpu = match exec.render(&bench.engine, &req) {
            Ok(g) => g,
            Err(e) => {
                fails.push(format!("premultiply {premultiply}: {e}"));
                continue;
            }
        };
        let (g, c) = (gpu.pixels("rgba", window), cpu.pixels("rgba", window));
        let (e, i) = worst(&g, &c);
        if e > TOLERANCE {
            fails.push(format!(
                "premultiply {premultiply}: off by {e:.2e} at pixel {i}: GPU {:?}, CPU {:?}",
                g[i], c[i]
            ));
        }
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// LightWrap's four passes on a comp, a matte and a background whose data
/// windows differ, across tiles, at several settings: GPU against CPU over
/// the whole window.
#[test]
fn light_wrap_on_unlike_windows_matches_the_cpu() {
    let Some(exec) = executor() else { return };
    let mut fails = Vec::new();
    let settings: Vec<Vec<(&str, Plain)>> = vec![
        vec![],
        vec![("spread", float(40.0)), ("glow", Plain::Bool(true)), ("amount", float(3.0))],
        vec![("bright_only", Plain::Bool(false)), ("edge_width", float(3.0)), ("spread", float(6.0))],
        vec![("background_blur", float(7.5)), ("threshold", float(0.3)), ("saturation", float(0.4))],
        vec![("wrap_only", Plain::Bool(true)), ("glow", Plain::Bool(true)), ("spread", float(9.0))],
    ];
    for params in settings {
        let mut bench = Bench::new();
        let comp = bench.pattern("ramp:600x300");
        bench.set(comp, "window", Plain::floats(vec![0.0, 0.0, 560.0, 300.0])).unwrap();
        let matte = bench.matte_pattern_in("checker:600x300", Rect::new(137, 41, 455, 270));
        let bg = bench.pattern("ramp:600x300");
        bench.set(bg, "window", Plain::floats(vec![60.0, 20.0, 600.0, 230.0])).unwrap();
        let node = bench.add("protostar.light-wrap@1", Some(comp));
        bench.connect(node, "matte", matte);
        bench.connect(node, "background", bg);
        for (k, v) in &params {
            bench.set(node, k, v.clone()).unwrap();
        }
        let window = bench.engine.info(&bench.request(node, 1001.0, None)).unwrap().data_window;
        let req = bench.request(node, 1001.0, Some(window));
        let cpu = bench.engine.render(&req).unwrap();
        let gpu = match exec.render(&bench.engine, &req) {
            Ok(g) => g,
            Err(e) => {
                fails.push(format!("{params:?}: {e}"));
                continue;
            }
        };
        let (g, c) = (gpu.pixels("rgba", window), cpu.pixels("rgba", window));
        let (e, i) = worst(&g, &c);
        if e > TOLERANCE {
            let w = window.width() as usize;
            let (x, y) = (window.x0 + (i % w) as i32, window.y0 + (i / w) as i32);
            fails
                .push(format!("{params:?} over {window:?}: off by {e:.2e} at {x},{y}: GPU {:?}, CPU {:?}", g[i], c[i]));
        }
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// Grain's noise across tiles, through alpha and not, at several
/// settings and frames: GPU against CPU over the whole image.
#[test]
fn grain_matches_the_cpu() {
    let Some(exec) = executor() else { return };
    let mut fails = Vec::new();
    let settings: Vec<Vec<(&str, Plain)>> = vec![
        vec![],
        vec![("through_alpha", Plain::Bool(false)), ("amount", float(2.0))],
        vec![("shared_grain", float(0.45))],
        vec![("shared_grain", float(1.0)), ("size", Plain::floats(vec![0., 2.5, 3.]))],
        vec![("size", Plain::floats(vec![0.3, 1.7, 9.0])), ("irregularity", Plain::floats(vec![0.0, 0.3, 1.0]))],
        vec![("black", Plain::floats(vec![0.05, 0.02, 0.0])), ("minimum", Plain::floats(vec![0.01, 0.0, 0.005]))],
        vec![("seed", Plain::Int(7)), ("intensity", Plain::floats(vec![1.5, 0.2, 2.0]))],
    ];
    for params in settings {
        for frame in [1001.0, 1077.0] {
            let mut bench = Bench::new();
            // A ramp with the checker as its alpha, so the grain goes
            // through two alphas.
            let ramp = bench.pattern("ramp:600x300");
            let matte = bench.matte_pattern("checker:600x300");
            let src = bench.add("protostar.copy-matte@1", Some(ramp));
            bench.connect(src, "matte", matte);
            bench.set(src, "premultiply", Plain::Bool(false)).unwrap();
            let node = bench.add("protostar.grain@1", Some(src));
            for (k, v) in &params {
                bench.set(node, k, v.clone()).unwrap();
            }
            let req = bench.request(node, frame, None);
            let cpu = bench.engine.render(&req).unwrap();
            let gpu = match exec.render(&bench.engine, &req) {
                Ok(g) => g,
                Err(e) => {
                    fails.push(format!("{params:?}: {e}"));
                    continue;
                }
            };
            let window = cpu.info.data_window;
            let (g, c) = (gpu.pixels("rgba", window), cpu.pixels("rgba", window));
            let (e, i) = worst(&g, &c);
            if e > TOLERANCE {
                let w = window.width() as usize;
                let (x, y) = (window.x0 + (i % w) as i32, window.y0 + (i / w) as i32);
                fails.push(format!(
                    "{params:?} at frame {frame}: off by {e:.2e} at {x},{y}: GPU {:?}, CPU {:?}",
                    g[i], c[i]
                ));
            }
        }
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// Roto on every shape of `nodes/roto/tests/nuke.json`, six times the
/// size so the shapes cross tiles: GPU against CPU over the whole window.
#[test]
fn roto_matches_the_cpu() {
    let Some(exec) = executor() else { return };
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../nodes/roto/tests/nuke.json");
    let doc: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    // Every number in a shape's points, feather and feather points, times k.
    fn grown(v: &serde_json::Value, k: f64) -> serde_json::Value {
        match v {
            serde_json::Value::Number(n) => serde_json::json!(n.as_f64().unwrap() * k),
            serde_json::Value::Array(a) => serde_json::Value::Array(a.iter().map(|x| grown(x, k)).collect()),
            other => other.clone(),
        }
    }
    let mut fails = Vec::new();
    for (name, case) in doc["cases"].as_object().unwrap() {
        let mut shapes = case["shapes"].clone();
        for s in shapes.as_array_mut().unwrap() {
            for field in ["points", "feather", "feather_points"] {
                if let Some(v) = s.get(field) {
                    s[field] = grown(v, 6.0);
                }
            }
        }
        let mut bench = Bench::new();
        let src = bench.pattern("constant:400x400:0,0,0,1");
        let node = bench.add("protostar.roto@1", Some(src));
        bench.set(node, "shapes", serde_json::from_value(shapes).unwrap()).unwrap();
        let req = bench.request_output(node, "matte", 1001.0, None);
        let cpu = bench.engine.render(&req).unwrap();
        let gpu = match exec.render(&bench.engine, &req) {
            Ok(g) => g,
            Err(e) => {
                fails.push(format!("{name}: {e}"));
                continue;
            }
        };
        let window = cpu.info.data_window;
        let (g, c) = (gpu.pixels("rgba", window), cpu.pixels("rgba", window));
        let (e, i) = worst(&g, &c);
        if e > TOLERANCE {
            let w = window.width() as usize;
            let (x, y) = (window.x0 + (i % w) as i32, window.y0 + (i / w) as i32);
            fails.push(format!("{name}: off by {e:.2e} at {x},{y}: GPU {:?}, CPU {:?}", g[i], c[i]));
        }
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// How long EdgeBlur takes on a 4K matte on the GPU, the cache cleared
/// each time; not a check, a measure. Run with
/// `cargo test --release -p protostar-nodes --test gpu -- --ignored --nocapture`.
#[test]
#[ignore = "a timing, not a check"]
fn edge_blur_at_4k_timing() {
    let Some(exec) = executor() else { return };
    let mut bench = Bench::new();
    let src = bench.matte_pattern("checker:3840x2160");
    let node = bench.add("protostar.edge-blur@1", Some(src));
    for size in [3.0, 10.0, 20.0] {
        bench.set(node, "size", Plain::floats(vec![size, size])).unwrap();
        let req = bench.request(node, 1001.0, None);
        exec.render(&bench.engine, &req).unwrap();
        let mut best = f64::INFINITY;
        for _ in 0..5 {
            exec.clear_cache();
            let t = std::time::Instant::now();
            exec.render(&bench.engine, &req).unwrap();
            best = best.min(t.elapsed().as_secs_f64());
        }
        eprintln!(
            "EdgeBlur size {size} at 3840 x 2160: {:.1} ms (with the checker's upload and read back)",
            best * 1e3
        );
    }
}

/// The viewer pass (ADR 0010) against the CPU: the render's pixels, each
/// screen pixel taking the image pixel under its centre, through exposure,
/// the default display and view on the CPU, and gamma. Fit, 1:1 off
/// centre past the image's edge, and zoomed in, each agreeing to one
/// 8-bit code (the tiles are half floats on the GPU, the view's `pow` is
/// the GPU's).
#[test]
fn the_viewer_matches_the_cpu_view() {
    use protostar_gpu::{Look, Viewport};
    let Some(exec) = executor() else { return };
    let mut bench = Bench::new();
    let ramp = bench.pattern("ramp:700x400");
    let grade = bench.add("protostar.grade@1", Some(ramp));
    bench.set(grade, "gain", Plain::floats([4.0, 2.0, 0.5, 1.0])).unwrap();
    let colour = bench.request(grade, 1001.0, None).colour;
    let display = colour.default_display();
    let view = colour.default_view(&display);

    let look = Look { exposure: 0.5, gamma: 1.3, ..Look::default() };
    for vp in [
        Viewport::fit(700, 400, 350, 300),
        Viewport { width: 300, height: 200, zoom: 1.0, centre: [620.0, 60.0] },
        Viewport::centred(700, 400, 256, 160, 2.5),
    ] {
        let region = vp.region();
        let req = bench.request(grade, 1001.0, Some(region));
        let cpu = bench.engine.render(&req).unwrap();
        let transform = colour.view(&cpu.info.colour_space, &display, &view).unwrap();
        let image = exec.render_on_gpu(&bench.engine, &req).unwrap();
        let pass = exec.view_pass(&transform).unwrap();
        let target = exec.viewer_image(vp.width, vp.height);
        exec.draw(&image, "rgba", &pass, look, &vp, &target).unwrap();
        let got = exec.read_viewer(&target).unwrap();

        let px = cpu.pixels("rgba", region);
        let scale = 1.0 / vp.zoom;
        let origin = [vp.centre[0] - vp.width as f32 * scale / 2.0, vp.centre[1] - vp.height as f32 * scale / 2.0];
        let gain = look.exposure.exp2();
        let mut worst = 0u8;
        for y in 0..vp.height {
            for x in 0..vp.width {
                let ix = (origin[0] + (x as f32 + 0.5) * scale).floor() as i32;
                let iy = (origin[1] + (y as f32 + 0.5) * scale).floor() as i32;
                let p = if region.contains(ix, iy) {
                    px[((iy - region.y0) * region.width() as i32 + ix - region.x0) as usize]
                } else {
                    [0.0; 4]
                };
                let shown = |p: [f32; 4]| -> [u8; 3] {
                    let mut c = [p[0] * gain, p[1] * gain, p[2] * gain, 1.0];
                    transform.apply_rgba(&mut c);
                    std::array::from_fn(|k| (c[k].clamp(0.0, 1.0).powf(1.0 / look.gamma) * 255.0).round() as u8)
                };
                let want = shown(p);
                let g = got[(y * vp.width + x) as usize];
                if (0..3).all(|k| g[k].abs_diff(want[k]) <= 1) {
                    assert_eq!(g[3], 255);
                    continue;
                }
                // The GPU's image is half float. A colour outside the
                // display's gamut is the difference of bright channels, so
                // near black that rounding shows: each channel may be off
                // by what one step of a half in the input does there.
                let mut range = [want; 2];
                for nudge in 0..8 {
                    let step = |k: usize| if nudge >> k & 1 == 0 { 1.0 - 1.0 / 1024.0 } else { 1.0 + 1.0 / 1024.0 };
                    let near = shown([p[0] * step(0), p[1] * step(1), p[2] * step(2), p[3]]);
                    for k in 0..3 {
                        range[0][k] = range[0][k].min(near[k]);
                        range[1][k] = range[1][k].max(near[k]);
                    }
                }
                for k in 0..3 {
                    worst = worst.max(range[0][k].saturating_sub(g[k])).max(g[k].saturating_sub(range[1][k]));
                }
                assert_eq!(g[3], 255);
            }
        }
        assert!(worst <= 1, "{vp:?}: {worst} codes off");
        let colours: std::collections::BTreeSet<[u8; 4]> = got.iter().copied().collect();
        assert!(colours.len() > 100, "{vp:?}: the viewer shows {} colours, not the ramp", colours.len());
    }
}

/// The viewer's channel keys and surround (M8): one channel, or the
/// luminance, shows as grey through the view, and pixels outside both the
/// format and the data window take the surround colour, the rest as ever.
#[test]
fn the_viewer_shows_one_channel_and_the_surround() {
    use protostar_gpu::{Channels, Look, Viewport};
    let Some(exec) = executor() else { return };
    let mut bench = Bench::new();
    let ramp = bench.pattern("ramp:700x400");
    let grade = bench.add("protostar.grade@1", Some(ramp));
    bench.set(grade, "gain", Plain::floats([4.0, 2.0, 0.5, 0.7])).unwrap();
    let colour = bench.request(grade, 1001.0, None).colour;
    let display = colour.default_display();
    let view = colour.default_view(&display);
    let surround = [0.07, 0.08, 0.09];
    let luma = [0.2, 0.7, 0.1];

    // Off the bottom right corner, so the surround shows.
    let vp = Viewport { width: 300, height: 200, zoom: 0.75, centre: [690.0, 390.0] };
    let region = vp.region();
    let req = bench.request(grade, 1001.0, Some(region));
    let cpu = bench.engine.render(&req).unwrap();
    let (format, dw) = (cpu.info.format, cpu.info.data_window);
    let transform = colour.view(&cpu.info.colour_space, &display, &view).unwrap();
    let image = exec.render_on_gpu(&bench.engine, &req).unwrap();
    let pass = exec.view_pass(&transform).unwrap();
    let target = exec.viewer_image(vp.width, vp.height);
    let px = cpu.pixels("rgba", region);
    let scale = 1.0 / vp.zoom;
    let origin = [vp.centre[0] - vp.width as f32 * scale / 2.0, vp.centre[1] - vp.height as f32 * scale / 2.0];

    for channels in [
        Channels::Rgb,
        Channels::Red,
        Channels::Green,
        Channels::Blue,
        Channels::Alpha,
        Channels::Luma(luma),
        Channels::OverWhite,
    ] {
        let look = Look { channels, surround: Some(surround), ..Look::default() };
        exec.draw(&image, "rgba", &pass, look, &vp, &target).unwrap();
        let got = exec.read_viewer(&target).unwrap();
        let (mut worst, mut surrounded) = (0u8, 0);
        for y in 0..vp.height {
            for x in 0..vp.width {
                let ix = (origin[0] + (x as f32 + 0.5) * scale).floor() as i32;
                let iy = (origin[1] + (y as f32 + 0.5) * scale).floor() as i32;
                let in_format = ix >= 0 && iy >= 0 && ix < format.width as i32 && iy < format.height as i32;
                let want: [u8; 3] = if !in_format && !dw.contains(ix, iy) {
                    surrounded += 1;
                    std::array::from_fn(|k| (surround[k] * 255.0f32).round() as u8)
                } else {
                    let p = if region.contains(ix, iy) {
                        px[((iy - region.y0) * region.width() as i32 + ix - region.x0) as usize]
                    } else {
                        [0.0; 4]
                    };
                    let g = |v: f32| [v, v, v];
                    let rgb = match channels {
                        Channels::Rgb => [p[0], p[1], p[2]],
                        Channels::OverWhite => std::array::from_fn(|i| p[i] + (1.0 - p[3].clamp(0.0, 1.0))),
                        Channels::Red => g(p[0]),
                        Channels::Green => g(p[1]),
                        Channels::Blue => g(p[2]),
                        Channels::Alpha => g(p[3]),
                        Channels::Luma(w) => g(w[0] * p[0] + w[1] * p[1] + w[2] * p[2]),
                    };
                    let mut c = [rgb[0], rgb[1], rgb[2], 1.0];
                    transform.apply_rgba(&mut c);
                    std::array::from_fn(|k| (c[k].clamp(0.0, 1.0) * 255.0).round() as u8)
                };
                let g = got[(y * vp.width + x) as usize];
                for k in 0..3 {
                    worst = worst.max(g[k].abs_diff(want[k]));
                }
            }
        }
        assert!(worst <= 1, "{channels:?}: {worst} codes off");
        assert!(surrounded > 1000, "{channels:?}: only {surrounded} surround pixels in view");
    }
}

/// A stopped request stops on the GPU as on the CPU (ADR 0042), before it
/// renders anything; one whose stop isn't set renders as ever.
#[test]
fn a_stopped_render_stops_on_the_gpu() {
    let Ok(gpu) = Gpu::open() else { return };
    let exec = protostar_nodes::gpu::executor(gpu);
    let mut bench = Bench::new();
    let ramp = bench.pattern("ramp:1000x600");
    let grade = bench.add("protostar.grade@1", Some(ramp));
    bench.set(grade, "gain", Plain::floats([1.4, 1.1, 0.8, 1.0])).unwrap();
    let stop = protostar_engine::Stop::new();
    stop.stop();
    let req = protostar_engine::Request { stop: Some(&stop), ..bench.request(grade, 1001.0, None) };
    assert!(exec.render(&bench.engine, &req).unwrap_err().stopped);
    assert!(exec.render_on_gpu(&bench.engine, &req).unwrap_err().stopped);
    assert_eq!(exec.cache_stats().tiles, 0, "nothing rendered");
    let unset = protostar_engine::Stop::new();
    let req = protostar_engine::Request { stop: Some(&unset), ..bench.request(grade, 1001.0, None) };
    assert_eq!(exec.render(&bench.engine, &req).unwrap().stats.tiles_rendered, 2 * 12);
}
