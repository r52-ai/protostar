// SPDX-License-Identifier: MIT OR Apache-2.0
//! Read: files written here, then the A3_FIGHT renders when `testdata`
//! holds them.

use std::path::{Path, PathBuf};

use protostar_engine::Rect;
use protostar_graph::{Id, Plain};
use protostar_nodes::testing::Bench;
use rusty_exr::{AttributeValue, Box2i, Channel, EncodeOptions, Image, Samples};

fn dir(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join("read").join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A 300 × 200 file whose data window starts 20 pixels left of the format
/// and 10 down: rgba holds (x, y, `marker`, 1) in file coordinates, with a
/// depth channel and a `diffuse` layer, tagged `tag`.
fn write(path: &Path, marker: f32, tag: &str) {
    let dw = Box2i { x_min: -20, y_min: 10, x_max: 279, y_max: 209 };
    let (w, h) = (300usize, 200usize);
    let plane = |f: &dyn Fn(i32, i32) -> f32| {
        let mut v = Vec::with_capacity(w * h);
        for y in dw.y_min..=dw.y_max {
            for x in dw.x_min..=dw.x_max {
                v.push(f(x, y));
            }
        }
        Samples::F32(v)
    };
    let mut image = Image::new(300, 200);
    image.data_window = dw;
    image.header.set("oiio:ColorSpace", AttributeValue::Text(tag.as_bytes().to_vec()));
    for (name, f) in [
        ("R", &(|x: i32, _: i32| x as f32) as &dyn Fn(i32, i32) -> f32),
        ("G", &|_, y| y as f32),
        ("B", &|_, _| marker),
        ("A", &|_, _| 1.0),
        ("Z", &|_, _| 7.0),
        ("diffuse.R", &|_, _| 0.25),
        ("diffuse.G", &|_, _| 0.5),
        ("diffuse.B", &|_, _| 0.75),
    ] {
        image.channels.push(Channel::new(name, w, h, plane(f)));
    }
    let bytes = rusty_exr::encode(&image, &EncodeOptions::new(rusty_exr::Compression::Zips)).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn read(bench: &mut Bench, path: &Path) -> Id {
    let id = bench.add("protostar.read@1", None);
    bench.set(id, "path", Plain::Str(path.to_string_lossy().replace('\\', "/"))).unwrap();
    id
}

fn px(bench: &Bench, id: Id, frame: f64, layer: &str, x: i32, y: i32) -> [f32; 4] {
    let r = Rect::new(x, y, x + 1, y + 1);
    bench.engine.render(&bench.request(id, frame, Some(r))).unwrap().pixels(layer, r)[0]
}

fn cached_bench(folder: &Path) -> (Bench, protostar_nodes::proxy_store::ProxyStore) {
    use protostar_nodes::{proxy_store::ProxyStore, read::Read};
    let cache = ProxyStore::new(folder.to_path_buf()).unwrap();
    cache.set_budget(32 << 20);
    drain(&cache);
    assert!(cache.status().ready);
    let mut bench = Bench::new();
    bench.engine.register("protostar.read@1", std::sync::Arc::new(Read::with_proxies(cache.clone())));
    (bench, cache)
}

fn drain(store: &protostar_nodes::proxy_store::ProxyStore) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let s = store.status();
        assert!(s.error.is_none() && std::time::Instant::now() < until, "{s:?}");
        if !s.busy && s.queued == 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn persisted_read_tiles_reopen_and_isolate_scale_layers_colour_and_missing_media() {
    use protostar_engine::Proxy;
    let d = dir("persist");
    let file = d.join("plate.exr");
    let root = d.join("proxies");
    write(&file, 0.5, "ACEScg");
    let render = |b: &Bench, id: Id, proxy, layers: Option<&[&str]>| {
        let r = Rect::new(0, 0, 120, 100);
        let mut req = b.request(id, 1., Some(r));
        req.proxy = proxy;
        req.layers = layers;
        let image = b.engine.render(&req).unwrap();
        (image.pixels("rgba", r), image.pixels("depth", r))
    };
    let expected = {
        let mut plain = Bench::new();
        let id = read(&mut plain, &file);
        render(&plain, id, Proxy::Half, None)
    };
    {
        let (mut b, store) = cached_bench(&root);
        let id = read(&mut b, &file);
        assert_eq!(render(&b, id, Proxy::Half, None), expected);
        drain(&store);
        assert_eq!(store.status().writes, 1);
    }
    let (mut b, store) = cached_bench(&root);
    let id = read(&mut b, &file);
    assert_eq!(render(&b, id, Proxy::Half, None), expected);
    assert_eq!(store.status().hits, 1);
    let path = std::fs::read_dir(&root)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| e == "tile"))
        .unwrap();
    std::fs::write(&path, b"bad proxy").unwrap();
    b.engine.clear_cache();
    assert_eq!(render(&b, id, Proxy::Half, None), expected);
    drain(&store);
    assert_eq!(store.status().writes, 1);
    assert!(path.metadata().unwrap().len() > 40);
    render(&b, id, Proxy::Quarter, None);
    b.engine.clear_cache();
    render(&b, id, Proxy::Half, Some(&["rgba"]));
    b.set(id, "colour_space", Plain::Str("sRGB - Display".into())).unwrap();
    assert!(render(&b, id, Proxy::Half, None).0 != expected.0);
    drain(&store);
    assert_eq!(store.status().misses, 4);
    render(&b, id, Proxy::Full, None);
    assert_eq!((store.status().hits, store.status().misses), (1, 4));
    b.engine.clear_cache();
    std::fs::rename(&file, d.join("offline.exr")).unwrap();
    let mut req = b.request(id, 1., None);
    req.proxy = Proxy::Half;
    assert!(b.engine.render(&req).is_err());
}

/// Join two uncompressed one-row images into a multipart EXR. Each
/// single-part header already includes type and chunkCount. Multipart
/// adds a header terminator and a part number before each chunk.
fn multipart(red: f32, light: f32) -> Vec<u8> {
    let width = 8192;
    let image = |name: &str, value: f32| {
        let mut image = Image::new(width as u32, 1);
        image.header.set("name", AttributeValue::Text(name.as_bytes().to_vec()));
        image.header.set("oiio:ColorSpace", AttributeValue::Text(b"ACEScg".to_vec()));
        for ch in ["R", "G", "B", "A"] {
            let v = if ch == "A" { 1.0 } else { value };
            image.channels.push(Channel::new(ch, width, 1, Samples::F32(vec![v; width])));
        }
        rusty_exr::encode(&image, &EncodeOptions::new(rusty_exr::Compression::None)).unwrap()
    };
    let mut out = Vec::new();
    let mut chunks = Vec::new();
    for bytes in [image("beauty", red), image("light", light)] {
        let start = rusty_exr::Decoder::new(&bytes).unwrap().chunk_offset(0, 0).unwrap() as usize;
        if out.is_empty() {
            out.extend_from_slice(&bytes[..8]);
            out[5] |= 0x10; // MULTIPART
        }
        out.extend_from_slice(&bytes[8..start - 8]);
        chunks.push(bytes[start..].to_vec());
    }
    out.push(0);
    let first = out.len() + 16;
    out.extend_from_slice(&(first as u64).to_le_bytes());
    out.extend_from_slice(&((first + 4 + chunks[0].len()) as u64).to_le_bytes());
    for (part, chunk) in chunks.into_iter().enumerate() {
        out.extend_from_slice(&(part as u32).to_le_bytes());
        out.extend_from_slice(&chunk);
    }
    out
}

#[test]
fn multipart_reuse_checks_the_requested_part_even_with_restored_dates() {
    use protostar_engine::Proxy;
    use protostar_io::exr::ExrFile;
    let dir = dir("multipart");
    let file = dir.join("passes.exr");
    std::fs::write(&file, multipart(0.25, 0.5)).unwrap();
    let meta = file.metadata().unwrap();
    let stamp = (meta.len(), meta.modified().unwrap());
    {
        let exr = ExrFile::open(&file).unwrap();
        let mut sink = std::io::sink();
        for part in 0..2 {
            let read = exr.fingerprint_part_into(&mut sink, stamp, part).unwrap();
            assert!(read > 0 && read < stamp.0);
        }
        assert!(exr.fingerprint_part_into(&mut sink, stamp, 2).is_err());
        assert!(exr.fingerprint_part_into(&mut sink, (stamp.0 + 1, stamp.1), 0).is_err());
    }
    let (mut b, store) = cached_bench(&dir.join("store"));
    let id = read(&mut b, &file);
    let render = |layer: &str| {
        let r = Rect::new(0, 0, 1, 1);
        let layers = [layer];
        let mut req = b.request(id, 1., Some(r));
        req.layers = Some(&layers);
        req.proxy = Proxy::Half;
        b.engine.render(&req).unwrap().pixels(layer, r)[0]
    };
    let beauty = render("rgba");
    let light = render("light");
    assert_ne!(beauty, light);
    drain(&store);
    assert_eq!(store.status().writes, 2);
    // Replace the second part only. The existing beauty tile remains valid.
    b.engine.clear_cache();
    std::fs::write(&file, multipart(0.25, 0.75)).unwrap();
    assert_eq!(file.metadata().unwrap().len(), stamp.0);
    std::fs::OpenOptions::new().write(true).open(&file).unwrap().set_modified(stamp.1).unwrap();
    assert_eq!(render("rgba"), beauty);
    assert_ne!(render("light"), light);
    drain(&store);
    assert_eq!((store.status().hits, store.status().misses), (1, 3));
}

#[test]
fn write_requests_only_the_output_layer_and_preserves_all_layer_exrs() {
    use protostar_nodes::write::write_frame_with;
    let d = dir("write-layers");
    let file = d.join("plate.exr");
    write(&file, 0.5, "ACEScg");
    let mut b = Bench::new();
    let id = read(&mut b, &file);
    let grade = b.add("protostar.grade@1", Some(id));
    let output = b.add("protostar.write@1", Some(grade));
    for (name, layer, expected) in
        [("review.png", "all", Some("rgba")), ("diffuse.exr", "diffuse", Some("diffuse")), ("master.exr", "all", None)]
    {
        let path = d.join(name);
        b.set(output, "path", Plain::Str(path.to_string_lossy().into_owned())).unwrap();
        b.set(output, "layers", Plain::from(layer)).unwrap();
        let req = b.request(output, 1., None);
        let render = |r: &protostar_engine::Request<'_>| {
            assert_eq!(r.layers, expected.as_ref().map(std::slice::from_ref));
            let rendered = b.engine.render(r)?;
            assert_eq!(rendered.info.layers.len(), if expected.is_some() { 1 } else { 3 });
            Ok(rendered)
        };
        write_frame_with(&b.engine, &req, &render, &mut None).unwrap();
        let output_bytes = std::fs::read(&path).unwrap();
        // Compare with rendering the whole graph then extracting the same layer.
        let full =
            |r: &protostar_engine::Request<'_>| b.engine.render(&protostar_engine::Request { layers: None, ..*r });
        write_frame_with(&b.engine, &req, &full, &mut None).unwrap();
        assert!(std::fs::read(&path).unwrap() == output_bytes, "different output for {name}");
    }
}

#[test]
fn a_same_size_plate_revision_replaces_decoded_rows_tiles_and_exports() {
    use protostar_engine::Proxy;
    use protostar_io::{
        exr::Window,
        write::{ExrOptions, LayerData, compression_named, write_exr},
    };
    let d = dir("revision");
    let plate = d.join("source.exr");
    let replace = |value, stamp| {
        let px = vec![[value, value, value, 1.0]; 32 * 300];
        let channels = ["r", "g", "b", "a"].map(String::from);
        let layer = LayerData { name: "rgba", channels: &channels, px: &px, half: false };
        let opts = ExrOptions {
            compression: compression_named("none").unwrap(),
            text: vec![("oiio:ColorSpace".into(), "ACEScg".into())],
            fps: None,
        };
        let incoming = d.join("incoming.exr");
        write_exr(&incoming, 32, 300, Window { x_min: 0, x_max: 31, y_min: 0, y_max: 299 }, &[layer], &opts).unwrap();
        std::fs::copy(&incoming, &plate).unwrap();
        let f = std::fs::File::options().write(true).open(&plate).unwrap();
        f.set_modified(stamp).unwrap();
        f.metadata().unwrap().len()
    };
    let now = std::time::SystemTime::now();
    let len = replace(0.25, now - std::time::Duration::from_secs(60));
    let (mut b, proxies) = cached_bench(&d.join("proxies"));
    let id = read(&mut b, &plate);
    let sample = |b: &Bench, proxy| {
        let r = Rect::new(2, 2, 3, 3);
        let mut req = b.request(id, 1.0, Some(r));
        req.proxy = proxy;
        b.engine.render(&req).unwrap().pixels("rgba", r)[0][0]
    };
    for p in [Proxy::Full, Proxy::Half] {
        assert_eq!(sample(&b, p), 0.25);
    }
    assert_eq!(replace(0.75, now), len);
    for p in [Proxy::Half, Proxy::Full] {
        assert_eq!(sample(&b, p), 0.75);
    }
    assert_eq!(px(&b, id, 1.0, "rgba", 2, 290)[0], 0.75);
    let export = b.add("protostar.write@1", Some(id));
    b.set(export, "path", Plain::Str(d.join("out.exr").to_string_lossy().into_owned())).unwrap();
    let path = protostar_nodes::write::write_frame(&b.engine, &b.request(export, 1.0, None)).unwrap();
    let mut cold = Bench::new();
    let back = read(&mut cold, &path);
    assert_eq!(px(&cold, back, 1.0, "rgba", 2, 2)[0], 0.75);
    drain(&proxies);
    assert_eq!(proxies.status().writes, 2);
    assert_eq!(replace(0.5, now), len);
    b.engine.clear_cache();
    assert_eq!(sample(&b, Proxy::Half), 0.5);
    assert_eq!(proxies.status().misses, 3);
    assert_eq!(sample(&b, Proxy::Full), 0.5);
}

#[test]
fn merge_preview_matches_full_layers_with_fallback_alpha_mask_and_passthrough() {
    let d = dir("merge-preview");
    let mut bench = Bench::new();
    let mut source = |name: &str, value| {
        let file = d.join(name);
        write(&file, value, "ACEScg");
        read(&mut bench, &file)
    };
    let a = source("a.exr", 0.1);
    let b = source("b.exr", 0.7);
    let mask = bench.pattern("constant:300x200:0,0,0,0.5");
    let m = bench.add("protostar.merge@1", Some(b));
    bench.connect(m, "a", a);
    bench.connect(m, "mask", mask);
    bench.set(m, "a_layer", Plain::from("diffuse")).unwrap();
    bench.set(m, "mix", Plain::from(0.5)).unwrap();
    let gpu = protostar_gpu::Gpu::open().ok().map(protostar_nodes::gpu::executor);
    let r = Rect::new(10, 20, 18, 28);
    for output in ["rgba", "diffuse", "light"] {
        bench.set(m, "output", Plain::from(output)).unwrap();
        let full = bench.render(m, Some(r)).unwrap();
        for layer in [output, "depth"] {
            let mut req = bench.request(m, 1001.0, Some(r));
            let layers = [layer];
            req.layers = Some(&layers);
            let single = bench.engine.render(&req).unwrap();
            assert_eq!(single.info.layers.len(), 1);
            assert_eq!(single.pixels(layer, r), full.pixels(layer, r));
            if let Some(gpu) = &gpu {
                let image = gpu.render_on_gpu(&bench.engine, &req).unwrap();
                assert_eq!(image.available_layers.len(), full.info.layers.len());
                assert_eq!(image.info.layers.len(), 1);
                let rendered = gpu.render(&bench.engine, &req).unwrap();
                assert_eq!(rendered.pixels(layer, r), full.pixels(layer, r));
            }
        }
    }
}

#[test]
fn layers_windows_and_pixels() {
    let d = dir("single");
    let file = d.join("plate.exr");
    write(&file, 0.5, "ACEScg");
    let mut bench = Bench::new();
    let id = read(&mut bench, &file);
    let info = bench.engine.info(&bench.request(id, 1001.0, None)).unwrap();
    assert_eq!((info.format.width, info.format.height), (300, 200));
    assert_eq!(info.data_window, Rect::new(-20, 10, 280, 210));
    let names: Vec<&str> = info.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["rgba", "depth", "diffuse"]);
    assert_eq!(info.layer("diffuse").unwrap().channels, ["r", "g", "b"]);
    assert_eq!(info.colour_space, "ACEScg");
    // A tagged ACEScg file needs no conversion: values come through exactly.
    assert_eq!(px(&bench, id, 1001.0, "rgba", 100, 50), [100.0, 50.0, 0.5, 1.0]);
    assert_eq!(px(&bench, id, 1001.0, "rgba", -15, 200), [-15.0, 200.0, 0.5, 1.0], "outside the format");
    assert_eq!(px(&bench, id, 1001.0, "rgba", 100, 5), [0.0; 4], "outside the data window");
    assert_eq!(px(&bench, id, 1001.0, "depth", 0, 20)[0], 7.0);
    assert_eq!(px(&bench, id, 1001.0, "diffuse", 0, 20), [0.25, 0.5, 0.75, 0.0]);
}

#[test]
fn the_tag_decides_the_colour_space() {
    let d = dir("tagged");
    let file = d.join("karma.exr");
    write(&file, 0.5, "lin_rec709");
    let mut bench = Bench::new();
    let id = read(&mut bench, &file);
    let to_working = bench.colour.convert("lin_rec709", "ACEScg").unwrap();
    let mut want = [10.0, 20.0, 0.5, 1.0];
    to_working.apply_rgba(&mut want);
    let got = px(&bench, id, 1001.0, "rgba", 10, 20);
    for c in 0..4 {
        assert!((got[c] - want[c]).abs() < 1e-5, "{got:?} against {want:?}");
    }
    assert_eq!(px(&bench, id, 1001.0, "depth", 10, 20)[0], 7.0, "depth isn't colour");
    // Setting the parameter overrides the tag.
    bench.set(id, "colour_space", Plain::from("ACEScg")).unwrap();
    assert_eq!(px(&bench, id, 1001.0, "rgba", 10, 20), [10.0, 20.0, 0.5, 1.0]);
}

#[test]
fn disk_proxy_follows_the_frame_resolved_by_time_offset_and_hold() {
    let d = dir("proxy-offset");
    write(&d.join("plate.0001.exr"), 0.25, "ACEScg");
    write(&d.join("plate.0002.exr"), 0.75, "ACEScg");
    let (mut b, store) = cached_bench(&d.join("proxies"));
    let read = read(&mut b, &d.join("plate.####.exr"));
    let shift = b.add("protostar.time-offset@1", Some(read));
    b.set(shift, "frames", Plain::Int(1000)).unwrap();
    let sample = |b: &Bench, frame: f64| {
        let r = Rect::new(1, 10, 2, 11);
        let mut req = b.request(shift, frame, Some(r));
        req.proxy = protostar_engine::Proxy::Half;
        b.engine.render(&req).unwrap().pixels("rgba", r)[0][2]
    };
    assert_eq!(sample(&b, 1001.), 0.25);
    assert_eq!(sample(&b, 1002.), 0.75);
    drain(&store);
    assert_eq!(store.status().writes, 2);
    b.engine.clear_cache();
    b.set(shift, "frames", Plain::Int(999)).unwrap();
    assert_eq!(sample(&b, 1001.), 0.75);
    b.engine.clear_cache();
    assert_eq!(sample(&b, 1005.), 0.75);
    assert_eq!(store.status().hits, 2);
    b.set(read, "after", Plain::from("black")).unwrap();
    assert_eq!(sample(&b, 1005.), 0.);
    assert_eq!(store.status().hits, 2);
}

#[test]
fn frames_hold_go_black_or_are_missing() {
    let d = dir("seq");
    for f in [1001, 1002, 1004] {
        write(&d.join(format!("shot.{f}.exr")), f as f32, "ACEScg");
    }
    let mut bench = Bench::new();
    let id = read(&mut bench, &d.join("shot.####.exr"));
    let frame = |b: &Bench, f: f64| px(b, id, f, "rgba", 0, 20)[2];
    assert_eq!(frame(&bench, 1002.0), 1002.0);
    assert_eq!(frame(&bench, 990.0), 1001.0, "holds the first frame before");
    assert_eq!(frame(&bench, 1100.0), 1004.0, "holds the last frame after");
    bench.set(id, "before", Plain::from("black")).unwrap();
    bench.set(id, "after", Plain::from("black")).unwrap();
    assert_eq!(px(&bench, id, 990.0, "rgba", 0, 20), [0.0; 4]);
    assert_eq!(px(&bench, id, 1005.0, "rgba", 0, 20), [0.0; 4]);
    let err = bench.engine.render(&bench.request(id, 1003.0, None)).unwrap_err();
    assert!(err.to_string().contains("is missing frame 1003"), "{err}");
    // A path variable stands for the folder.
    bench.comp.settings.variables.insert("SHOT".into(), d.to_string_lossy().replace('\\', "/"));
    bench.set(id, "path", Plain::from("@SHOT/shot.%04d.exr")).unwrap();
    assert_eq!(frame(&bench, 1004.0), 1004.0);
}

fn a3() -> Option<PathBuf> {
    let root = std::env::var_os("PROTOSTAR_TESTDATA")
        .map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata"), PathBuf::from)
        .join("a3-fight/render/MASTER_SHOT");
    if root.is_dir() {
        Some(root)
    } else {
        eprintln!("skipped: no {}", root.display());
        None
    }
}

/// ARISSA's aura: ten light-path parts, each a layer, converted from the
/// file's lin_rec709 tag; MOUNTAIN: one frame, tagged lin_ap1, held over
/// the shot.
#[test]
fn a3_fight_renders() {
    let Some(root) = a3() else { return };
    let mut bench = Bench::new();
    let aura = read(&mut bench, &root.join("ARISSA/AURA/v008/MASTER_SHOT_ARISSA_AURA.####.exr"));
    let started = std::time::Instant::now();
    let out = bench.engine.render(&bench.request(aura, 1200.0, None)).unwrap();
    eprintln!("ARISSA AURA 1200: {} tiles in {:.2?}", out.stats.tiles_rendered, started.elapsed());
    assert_eq!(out.info.layers.len(), 10);
    assert_eq!((out.info.format.width, out.info.format.height), (1920, 1080));
    let file =
        protostar_io::exr::ExrFile::open(&root.join("ARISSA/AURA/v008/MASTER_SHOT_ARISSA_AURA.1200.exr")).unwrap();
    let planes = file.decode(0, None).unwrap();
    let to_working = bench.colour.convert("lin_rec709", "ACEScg").unwrap();
    let pixels = out.pixels("rgba", Rect::size(1920, 1080));
    let mut checked = 0;
    for i in (0..1920 * 1080).step_by(997) {
        let get = |n: &str| planes.iter().find(|p| p.name == n).unwrap().samples[i];
        let mut want = [get("R"), get("G"), get("B"), get("A")];
        to_working.apply_rgba(&mut want);
        for c in 0..4 {
            assert!((pixels[i][c] - want[c]).abs() <= 1e-6 * want[c].abs().max(1.0), "pixel {i}");
        }
        checked += 1;
    }
    assert!(checked > 2000);

    let mountain = read(&mut bench, &root.join("ENVIRONMENT/MOUNTAIN/v008/MASTER_SHOT_ENVIRONMENT_MOUNTAIN.####.exr"));
    let file = protostar_io::exr::ExrFile::open(
        &root.join("ENVIRONMENT/MOUNTAIN/v008/MASTER_SHOT_ENVIRONMENT_MOUNTAIN.1257.exr"),
    )
    .unwrap();
    let r = file.decode(0, Some(&["R"])).unwrap();
    for frame in [1075.0, 1257.0, 1300.0] {
        let got = px(&bench, mountain, frame, "rgba", 960, 300)[0];
        assert_eq!(got, r[0].samples[300 * 1920 + 960], "lin_ap1 is ACEScg: no change, at {frame}");
    }
}

/// Reads `path` as ACEScg (no conversion), so the stored values show.
fn read_raw(bench: &mut Bench, path: &Path) -> Id {
    let id = read(bench, path);
    bench.set(id, "colour_space", Plain::from("ACEScg")).unwrap();
    id
}

/// M3's exit check, the Read half: every sequence the capture's
/// `source_renders.json` describes that `testdata` holds, through a Read.
/// Its frame range (an empty data window outside it, an image at both
/// ends), the frames
/// on disk, its layers and channels (part `C` is `rgba`, the others keep
/// their part's name) and, on the sample frame, each channel's min, max,
/// mean, standard deviation and NaN and Inf counts. The capture rounds to
/// six places.
#[test]
fn every_a3_fight_sequence_matches_the_capture() {
    let Some(root) = a3() else { return };
    let capture = root.join("../../capture/source_renders.json");
    let doc: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(capture).unwrap()).unwrap();
    let mut checked = Vec::new();
    let mut absent = Vec::new();
    let mut fails = Vec::new();
    let (mut stats_checked, mut no_stats) = (0, Vec::new());
    for seq in doc["sequences"].as_array().unwrap() {
        let element = seq["element"].as_str().unwrap();
        let pattern = seq["pattern"].as_str().unwrap();
        let file = pattern.rsplit('/').next().unwrap().replace("%04d", "####");
        let folder = root.join(element);
        if !folder.is_dir() {
            absent.push(element);
            continue;
        }
        let mut bench = Bench::new();
        let id = read_raw(&mut bench, &folder.join(&file));
        bench.set(id, "before", Plain::from("black")).unwrap();
        bench.set(id, "after", Plain::from("black")).unwrap();
        let (first, last) = (seq["first"].as_f64().unwrap(), seq["last"].as_f64().unwrap());
        let image_at = |f: f64| !bench.engine.info(&bench.request(id, f, None)).unwrap().data_window.is_empty();
        if image_at(first - 1.0) || image_at(last + 1.0) || !image_at(first) || !image_at(last) {
            fails.push(format!("{element}: the Read's range isn't {first}-{last}"));
        }
        let frames = protostar_io::sequence::Sequence::parse(&folder.join(&file)).frames().unwrap();
        if frames.len() as u64 != seq["count"].as_u64().unwrap() {
            fails.push(format!("{element}: {} frames, the capture has {}", frames.len(), seq["count"]));
        }

        let sample = seq["sample_frame"].as_f64().unwrap();
        let out = bench.engine.render(&bench.request(id, sample, None)).unwrap();
        let parts = seq["parts"].as_array().unwrap();
        let names: Vec<&str> = out.info.layers.iter().map(|l| l.name.as_str()).collect();
        let want: Vec<&str> = parts
            .iter()
            .map(|p| match p["name"].as_str().unwrap() {
                "C" => "rgba",
                n => n,
            })
            .collect();
        if names != want {
            fails.push(format!("{element}: layers {names:?}, the capture's parts {want:?}"));
            continue;
        }
        for (layer, part) in out.info.layers.iter().zip(parts) {
            let channels: Vec<String> = part["channels"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c.as_str().unwrap().rsplit('.').next().unwrap().to_ascii_lowercase())
                .collect();
            if layer.channels != channels {
                fails.push(format!("{element} {}: channels {:?}, want {channels:?}", layer.name, layer.channels));
                continue;
            }
            let (w, h) = (part["width"].as_i64().unwrap(), part["height"].as_i64().unwrap());
            assert_eq!((out.info.format.width, out.info.format.height), (w as u32, h as u32), "{element}");
            let px = out.pixels(&layer.name, Rect::size(w as u32, h as u32));
            if part["stats"].as_object().is_none_or(serde_json::Map::is_empty) {
                no_stats.push(element);
                continue;
            }
            for (slot, name) in part["channels"].as_array().unwrap().iter().enumerate() {
                let name = name.as_str().unwrap();
                let stats = &part["stats"][name];
                stats_checked += 1;
                let values: Vec<f64> = px.iter().map(|p| f64::from(p[slot])).collect();
                let finite: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
                let nan = values.iter().filter(|v| v.is_nan()).count();
                let inf = values.iter().filter(|v| v.is_infinite()).count();
                let n = finite.len() as f64;
                let mean = finite.iter().sum::<f64>() / n;
                let sd = (finite.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n).sqrt();
                let min = finite.iter().copied().fold(f64::INFINITY, f64::min);
                let max = finite.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                for (what, got) in [("min", min), ("max", max), ("mean", mean), ("stddev", sd)] {
                    let want = stats[what].as_f64().unwrap();
                    // Six decimal places, or six significant figures.
                    if (got - want).abs() > 1e-6f64.max(want.abs() * 1e-6) {
                        fails.push(format!("{element} {name} {what}: {got}, the capture has {want}"));
                    }
                }
                for (what, got) in [("nan_count", nan), ("inf_count", inf), ("finite_count", finite.len())] {
                    if got as u64 != stats[what].as_u64().unwrap() {
                        fails.push(format!("{element} {name} {what}: {got}, the capture has {}", stats[what]));
                    }
                }
            }
        }
        checked.push(element);
    }
    eprintln!("checked {}: {checked:?}; not in testdata: {absent:?}", checked.len());
    eprintln!("statistics checked on {stats_checked} channels; none in the capture for {no_stats:?}");
    assert!(fails.is_empty(), "{} failures:\n{}", fails.len(), fails.join("\n"));
    assert!(checked.len() >= 12, "testdata holds 12 of the capture's v008 sequences");
    // The one-part sequences' statistics came later (tools/capture_stats.py).
    assert!(no_stats.is_empty(), "no statistics for {no_stats:?}: run tools/capture_stats.py");
    assert!(stats_checked >= 208, "statistics on {stats_checked} channels, 208 expected");
}

#[test]
fn a_png_with_alpha_comes_in_premultiplied() {
    let d = dir("png-alpha");
    let file = d.join("matte.png");
    let px_in = vec![[0.4, 0.8, 1.0, 0.5]; 8 * 4];
    protostar_io::write::write_png(&file, 8, 4, &px_in, true, true, true).unwrap();
    let mut bench = Bench::new();
    let id = read_raw(&mut bench, &file);
    let info = bench.engine.info(&bench.request(id, 1.0, None)).unwrap();
    assert_eq!((info.format.width, info.format.height), (8, 4));
    assert_eq!(info.data_window, Rect::new(0, 0, 8, 4));
    assert_eq!(info.layers.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["rgba"]);
    let got = px(&bench, id, 1.0, "rgba", 3, 2);
    for (g, w) in got.iter().zip([0.2, 0.4, 0.5, 0.5]) {
        assert!((g - w).abs() < 1e-4, "{got:?}");
    }
}

#[test]
fn an_untagged_png_is_srgb() {
    let d = dir("png-srgb");
    let file = d.join("ref.png");
    protostar_io::write::write_png(&file, 2, 2, &[[0.2, 0.5, 0.8, 1.0]; 4], false, false, false).unwrap();
    let mut bench = Bench::new();
    let id = read(&mut bench, &file);
    let stored = [51.0 / 255.0, 128.0 / 255.0, 204.0 / 255.0, 1.0];
    let mut want = stored;
    bench.colour.convert("sRGB - Display", "ACEScg").unwrap().apply_rgba(&mut want);
    let got = px(&bench, id, 1.0, "rgba", 1, 1);
    assert_eq!(got[3], 0.0, "no alpha channel, as with an EXR without one");
    for c in 0..3 {
        assert!((got[c] - want[c]).abs() < 1e-3 * want[c].abs().max(1.0), "{got:?} against {want:?}");
    }
    assert!((got[0] - stored[0]).abs() > 0.05, "a conversion happened");
}

#[test]
fn a_jpeg_reads_without_alpha() {
    let d = dir("jpeg");
    let file = d.join("still.jpg");
    protostar_io::write::write_jpeg(&file, 16, 16, &[[0.2, 0.5, 0.8, 1.0]; 256], 100).unwrap();
    let mut bench = Bench::new();
    let id = read_raw(&mut bench, &file);
    let info = bench.engine.info(&bench.request(id, 1.0, None)).unwrap();
    assert_eq!(info.layer("rgba").unwrap().channels, ["r", "g", "b"]);
    let got = px(&bench, id, 1.0, "rgba", 9, 9);
    for (g, w) in got.iter().zip([0.2, 0.5, 0.8]) {
        assert!((g - w).abs() < 3.0 / 255.0, "{got:?}");
    }
}

/// Read, a Grade on `diffuse`, a Premult (which doesn't narrow) and a
/// Transform, rendered asking for `layers`; and the same with every layer.
fn chain(bench: &mut Bench, file: &Path) -> Id {
    let id = read(bench, file);
    let grade = bench.add("protostar.grade@1", Some(id));
    bench.set(grade, "layer", Plain::Str("diffuse".into())).unwrap();
    bench.set(grade, "multiply", Plain::List(vec![Plain::Float(2.0); 4])).unwrap();
    let rgba = bench.add("protostar.grade@1", Some(grade));
    bench.set(rgba, "multiply", Plain::List(vec![Plain::Float(0.5); 4])).unwrap();
    let premult = bench.add("protostar.premult@1", Some(rgba));
    let moved = bench.add("protostar.transform@1", Some(premult));
    bench.set(moved, "translate", Plain::List(vec![Plain::Float(3.0), Plain::Float(-2.0)])).unwrap();
    moved
}

#[test]
fn a_render_that_names_its_layers_renders_only_those() {
    let d = dir("layers");
    let file = d.join("plate.exr");
    write(&file, 0.5, "ACEScg");
    let mut bench = Bench::new();
    let top = chain(&mut bench, &file);
    let region = Some(Rect::new(0, 0, 300, 200));
    let asked = |bench: &Bench, layers: &[&str]| {
        let req = protostar_engine::Request { layers: Some(layers), ..bench.request(top, 1001.0, region) };
        bench.engine.render(&req).unwrap()
    };
    let r = Rect::new(0, 0, 300, 200);

    let rgba = asked(&bench, &["rgba"]);
    let names: Vec<&str> = rgba.info.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["rgba"], "the description lists what was asked for");
    let diffuse = asked(&bench, &["diffuse"]);
    let names: Vec<&str> = diffuse.info.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["diffuse"]);
    assert_eq!(asked(&bench, &["no such layer"]).info.layers.len(), 0);

    // After the narrow renders, the whole one: its cached tiles are whole.
    let all = bench.engine.render(&bench.request(top, 1001.0, region)).unwrap();
    let names: Vec<&str> = all.info.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["rgba", "depth", "diffuse"]);
    assert_eq!(rgba.pixels("rgba", r), all.pixels("rgba", r), "rgba alone is rgba of the whole");
    assert_eq!(diffuse.pixels("diffuse", r), all.pixels("diffuse", r));
    assert_eq!(all.pixels("diffuse", Rect::new(10, 20, 11, 21))[0], [0.5, 1.0, 1.5, 0.0], "graded once");
    assert_eq!(all.pixels("rgba", Rect::new(103, 48, 104, 49))[0], [50.0, 25.0, 0.25, 1.0], "alpha is left alone");
    assert!(rgba.pixels("diffuse", r).iter().all(|p| *p == [0.0; 4]), "nothing rendered for diffuse");
}

#[test]
fn a_render_that_names_its_layers_matches_on_the_gpu() {
    let gpu = match protostar_gpu::Gpu::open() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("skipped: {e}");
            return;
        }
    };
    let exec = protostar_nodes::gpu::executor(gpu);
    let d = dir("layers-gpu");
    let file = d.join("plate.exr");
    write(&file, 0.5, "ACEScg");
    let mut bench = Bench::new();
    let top = chain(&mut bench, &file);
    let r = Rect::new(0, 0, 300, 200);
    for layers in [&["rgba"][..], &["diffuse"], &["depth", "rgba"]] {
        let req = protostar_engine::Request { layers: Some(layers), ..bench.request(top, 1001.0, Some(r)) };
        let cpu = bench.engine.render(&req).unwrap();
        let gpu = exec.render(&bench.engine, &req).unwrap();
        assert_eq!(gpu.info.layers, cpu.info.layers, "{layers:?}");
        let on_gpu = exec.render_on_gpu(&bench.engine, &req).unwrap();
        assert_eq!(on_gpu.info.layers, cpu.info.layers, "{layers:?}, left on the GPU");
        for l in &cpu.info.layers {
            let (g, c) = (gpu.pixels(&l.name, r), cpu.pixels(&l.name, r));
            let off =
                g.iter().zip(&c).flat_map(|(g, c)| (0..4).map(move |s| (g[s] - c[s]).abs() / c[s].abs().max(1.0)));
            let worst = off.fold(0.0f32, f32::max);
            assert!(worst <= 1e-3, "{layers:?}: {} off by {worst}", l.name);
        }
    }
    // The whole image after the narrow ones: the GPU cache's tiles are whole.
    let req = bench.request(top, 1001.0, Some(r));
    let (cpu, gpu) = (bench.engine.render(&req).unwrap(), exec.render(&bench.engine, &req).unwrap());
    assert_eq!(gpu.info.layers.len(), 3);
    for l in ["rgba", "depth", "diffuse"] {
        let (g, c) = (gpu.pixels(l, r), cpu.pixels(l, r));
        assert!(
            g.iter().zip(&c).all(|(g, c)| (0..4).all(|s| (g[s] - c[s]).abs() <= 1e-3 * c[s].abs().max(1.0))),
            "{l}"
        );
    }
}
