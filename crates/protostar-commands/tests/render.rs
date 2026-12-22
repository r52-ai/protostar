// SPDX-License-Identifier: MIT OR Apache-2.0
//! The frame queries and renders, on a small comp built through commands:
//! a Read of an EXR the test writes, then a Grade.

use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use protostar_commands::{Device, Session};
use protostar_io::exr::Window;
use protostar_io::write::{ExrOptions, LayerData, compression_named, write_exr};
use serde_json::{Value as Json, json};

const W: i32 = 64;
const H: i32 = 48;

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("protostar-render-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn slash(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// The plate: r = x / 64, g = y / 48, b = 0.25, a = 1.
fn plate(x: i32, y: i32) -> [f32; 4] {
    [x as f32 / W as f32, y as f32 / H as f32, 0.25, 1.0]
}

fn ok(s: &mut Session, req: Json) -> Json {
    let out = s.handle(req.clone(), "cli");
    assert_eq!(out["ok"], json!(true), "{req} gave {out:#}");
    out["result"].clone()
}

fn fails(s: &mut Session, req: Json, code: &str) -> Json {
    let out = s.handle(req.clone(), "cli");
    assert_eq!(out["error"]["code"], json!(code), "{req} gave {out:#}");
    out
}

/// A session with Read → Grade (gain 2) on a 64 × 48 plate, frames 1–3;
/// the Read's and the Grade's ids.
fn comp(dir: &Path) -> (Session, String, String) {
    let px: Vec<[f32; 4]> = (0..H).flat_map(|y| (0..W).map(move |x| plate(x, y))).collect();
    let channels: Vec<String> = ["r", "g", "b", "a"].map(String::from).to_vec();
    let path = dir.join("plate.exr");
    let window = Window { x_min: 0, y_min: 0, x_max: W - 1, y_max: H - 1 };
    let layer = LayerData { name: "rgba", channels: &channels, px: &px, half: false };
    write_exr(
        &path,
        W as u32,
        H as u32,
        window,
        &[layer],
        &ExrOptions {
            compression: compression_named("none").unwrap(),
            text: vec![("oiio:ColorSpace".into(), "ACEScg".into())],
            fps: None,
        },
    )
    .unwrap();

    let mut s = Session::with_seed(protostar_nodes::standard().0, 7);
    // f32 throughout, so values are checked exactly; the GPU has its own
    // test below.
    s.set_device(Device::Cpu);
    ok(
        &mut s,
        json!({ "cmd": "comp.set_settings", "frames": { "first": 1, "last": 3 },
                "format": { "width": W, "height": H, "aspect": 1.0 } }),
    );
    let read = ok(&mut s, json!({ "cmd": "node.add", "type": "protostar.read@1", "params": { "path": slash(&path) } }))
        ["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let grade = ok(
        &mut s,
        json!({ "cmd": "node.add", "type": "protostar.grade@1",
                "params": { "gain": [2.0, 2.0, 2.0, 1.0] }, "inputs": { "in": { "node": read } } }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    (s, read, grade)
}

fn close(got: &Json, want: [f64; 4]) {
    let got: Vec<f64> = got.as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    for (g, w) in got.iter().zip(want) {
        assert!((g - w).abs() < 1e-5, "{got:?} vs {want:?}");
    }
}

#[test]
fn curves_preserve_point_order_through_undo_and_reopen() {
    let dir = temp_dir("curves");
    let (mut s, read, _) = comp(&dir);
    let node = ok(
        &mut s,
        json!({"cmd":"node.add","type":"protostar.curves@1","inputs":{"in":{"node":read}},
        "params":{"master":[[0,0],[0.5,0.75],[1,1]],"interpolation":"linear"}}),
    )["id"]
        .clone();
    let sample = |s: &mut Session| {
        ok(s,json!({"cmd":"frame.sample","node":node,"frame":2,"points":[[32,24]]}))
        ["layers"]["rgba"]["points"][0]["value"].clone()
    };
    let red = |points: Json| json!({"cmd":"param.set","node":node,"param":"red","value":points});
    let original = [0.75, 0.75, 0.375, 1.0];
    close(&sample(&mut s), original);
    // The master maps 0.5 to 0.75 first. Applying red first would give 0.45.
    ok(&mut s, red(json!([[0, 0], [0.5, 0.3], [0.75, 0.4], [1, 1]])));
    let corrected = [0.4, 0.75, 0.375, 1.0];
    close(&sample(&mut s), corrected);
    for bad in [json!([[0, 0], [0, 1]]), json!([[1, 1], [0, 0]]), json!([[0, 1], [2]]), json!([[0, 0]])] {
        fails(&mut s, red(bad), "invalid_value");
    }
    ok(&mut s, json!({"cmd":"undo"}));
    close(&sample(&mut s), original);
    ok(&mut s, json!({"cmd":"redo"}));
    close(&sample(&mut s), corrected);
    let saved = dir.join("curves.comp");
    ok(&mut s, json!({"cmd":"session.save_as","path":saved}));
    drop(s);
    let (mut reopened, _) = Session::open(protostar_nodes::standard().0, &saved).unwrap();
    reopened.set_device(Device::Cpu);
    close(&sample(&mut reopened), corrected);
}

#[test]
fn sample_reads_points_and_a_box() {
    let dir = temp_dir("sample");
    let (mut s, _, grade) = comp(&dir);
    let r = ok(
        &mut s,
        json!({ "cmd": "frame.sample", "node": grade, "frame": 2, "points": [[3, 5], [60, 40]], "box": [0, 0, 64, 48] }),
    );
    let rgba = &r["layers"]["rgba"];
    assert_eq!(rgba["channels"], json!(["r", "g", "b", "a"]));
    assert_eq!(rgba["points"][0]["at"], json!([3, 5]));
    let [x, y] = [3, 5];
    let p = plate(x, y);
    close(&rgba["points"][0]["value"], [2.0 * f64::from(p[0]), 2.0 * f64::from(p[1]), 0.5, 1.0]);
    // Mean of x / 64 over 0..64 is 63 / 128; doubled, 63 / 64.
    close(&rgba["box"]["mean"], [63.0 / 64.0, 47.0 / 48.0, 0.5, 1.0]);
    assert_eq!(r["colour_space"], json!("ACEScg"));
    assert_eq!(r["data_window"], json!([0, 0, W, H]));
}

#[test]
fn sample_says_what_it_needs() {
    let dir = temp_dir("sample-errors");
    let (mut s, _, grade) = comp(&dir);
    fails(&mut s, json!({ "cmd": "frame.sample", "node": grade }), "invalid_value");
    let out = fails(
        &mut s,
        json!({ "cmd": "frame.sample", "node": grade, "points": [[0, 0]], "layers": ["depth"] }),
        "invalid_value",
    );
    assert!(out["error"]["message"].as_str().unwrap().contains("it has rgba"), "{out}");
    fails(&mut s, json!({ "cmd": "frame.sample", "node": grade, "box": [5, 5, 5, 9] }), "invalid_value");
    fails(&mut s, json!({ "cmd": "frame.sample", "node": "n_000000", "points": [[0, 0]] }), "unknown_node");
}

#[test]
fn stats_cover_the_frame() {
    let dir = temp_dir("stats");
    let (mut s, read, grade) = comp(&dir);
    let coverage = ok(&mut s, json!({"cmd":"frame.stats","node":read,"coverage":true}));
    let bins = &coverage["layers"]["rgba"]["a"]["coverage"];
    assert_eq!(bins[31], json!(W * H));
    assert_eq!(bins[0], 0);
    let r = ok(&mut s, json!({ "cmd": "frame.stats", "node": grade }));
    assert_eq!(r["region"], json!([0, 0, W, H]));
    assert_eq!(r["pixels"], json!(W * H));
    let red = &r["layers"]["rgba"]["r"];
    assert_eq!(red["min"], json!(0.0));
    assert!((red["max"].as_f64().unwrap() - 2.0 * 63.0 / 64.0).abs() < 1e-6);
    // r above 1 where x / 64 > 0.5: x from 33 to 63.
    assert_eq!(red["above_one"], json!(31 * H));
    assert_eq!(red["nan"], json!(0));
    let a = ok(&mut s, json!({ "cmd": "frame.stats", "node": read, "region": [0, 0, 8, 8], "layers": ["rgba"] }));
    assert_eq!(a["layers"]["rgba"]["b"]["mean"], json!(0.25));
}

#[test]
fn a_thumbnail_is_a_small_png() {
    let dir = temp_dir("thumbnail");
    let (mut s, _, grade) = comp(&dir);
    let r = ok(&mut s, json!({ "cmd": "frame.thumbnail", "node": grade, "size": 16 }));
    assert_eq!((r["width"].clone(), r["height"].clone()), (json!(16), json!(12)));
    assert!(!r["display"].as_str().unwrap().is_empty() && !r["view"].as_str().unwrap().is_empty());
    let png = BASE64_STANDARD.decode(r["png"].as_str().unwrap()).unwrap();
    let decoder = png::Decoder::new(std::io::Cursor::new(png));
    let reader = decoder.read_info().unwrap();
    assert_eq!((reader.info().width, reader.info().height), (16, 12));
    // Never bigger than the format.
    let big = ok(&mut s, json!({ "cmd": "frame.thumbnail", "node": grade, "size": 4000 }));
    assert_eq!(big["width"], json!(W));
}

#[test]
fn render_frame_writes_any_node_or_returns_it() {
    let dir = temp_dir("frame");
    let (mut s, _, grade) = comp(&dir);
    let to = dir.join("grade.####.exr");
    let r = ok(&mut s, json!({ "cmd": "render.frame", "node": grade, "frame": 2, "path": slash(&to) }));
    assert_eq!(r["path"], json!(slash(&dir.join("grade.0002.exr"))));
    assert!(dir.join("grade.0002.exr").is_file());
    // The comp itself is unchanged: no Write was left in it.
    let nodes = ok(&mut s, json!({ "cmd": "graph.describe" }));
    assert_eq!(nodes["nodes"].as_array().unwrap().len(), 2, "{nodes}");

    let r = ok(&mut s, json!({ "cmd": "render.frame", "node": grade }));
    assert_eq!((r["width"].clone(), r["height"].clone()), (json!(W), json!(H)));
    assert!(r["png"].as_str().unwrap().len() > 100);
}

#[test]
fn a_range_renders_every_frame_and_reports() {
    let dir = temp_dir("range");
    let (mut s, _, grade) = comp(&dir);
    let w = ok(
        &mut s,
        json!({ "cmd": "node.add", "type": "protostar.write@1",
                "params": { "path": format!("{}/out.####.png", slash(&dir)) }, "inputs": { "in": { "node": grade } } }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let r = ok(&mut s, json!({ "cmd": "render.range", "node": w, "wait": true }));
    assert_eq!(r["state"], json!("done"), "{r}");
    assert_eq!(r["frames_done"], json!(3));
    for f in 1..=3 {
        assert!(dir.join(format!("out.{f:04}.png")).is_file());
    }
    let job = r["job"].as_str().unwrap().to_owned();
    assert_eq!(ok(&mut s, json!({ "cmd": "render.status", "job": job }))["state"], json!("done"));

    // A job runs on while the session answers; cancel stops it.
    let r = ok(&mut s, json!({ "cmd": "render.range", "node": w, "first": 1, "last": 200 }));
    let job = r["job"].as_str().unwrap().to_owned();
    let target = slash(&dir.join("out.0200.png"));
    // A second producer cannot enter even the end of the active range.
    let collision = fails(&mut s, json!({"cmd":"render.frame","node":grade,"path":target}), "invalid_value");
    assert!(collision["error"]["message"].as_str().unwrap().contains("in progress"));
    ok(&mut s, json!({ "cmd": "render.cancel", "job": job }));
    s.wait_jobs();
    let st = ok(&mut s, json!({ "cmd": "render.status", "job": job }));
    assert_eq!(st["state"], json!("cancelled"), "{st}");
    assert!(st["frames_done"].as_u64().unwrap() < 200);
    ok(&mut s, json!({"cmd":"render.frame","node":grade,"path":target}));

    fails(&mut s, json!({ "cmd": "render.status", "job": "job_0099" }), "unknown_id");
    fails(&mut s, json!({ "cmd": "render.range", "node": grade }), "invalid_value");
    fails(&mut s, json!({ "cmd": "render.range", "node": w, "first": 3, "last": 1 }), "invalid_value");
}

/// A render that would lose files is refused before it writes any.
#[test]
fn a_render_never_writes_over_its_footage_or_itself() {
    let dir = temp_dir("range-keeps");
    let (mut s, read, grade) = comp(&dir);
    let plate = dir.join("plate.exr");
    let before = std::fs::read(&plate).unwrap();
    let w = ok(
        &mut s,
        json!({ "cmd": "node.add", "type": "protostar.write@1",
                "params": { "path": format!("{}/one.exr", slash(&dir)) }, "inputs": { "in": { "node": grade } } }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    // One file can't hold a range; it holds a frame.
    fails(&mut s, json!({ "cmd": "render.range", "node": w, "wait": true }), "invalid_value");
    assert!(!dir.join("one.exr").exists());
    ok(&mut s, json!({ "cmd": "render.range", "node": w, "first": 2, "last": 2, "wait": true }));
    assert!(dir.join("one.exr").is_file());
    // Nor does it write over what it reads, whatever the path's case.
    let set = |s: &mut Session, node: &str, path: String| {
        ok(s, json!({ "cmd": "param.set", "node": node, "param": "path", "value": path }));
    };
    set(&mut s, &w, format!("{}/PLATE.exr", slash(&dir)));
    fails(&mut s, json!({ "cmd": "render.range", "node": w, "first": 1, "last": 1 }), "invalid_value");
    fails(&mut s, json!({ "cmd": "render.frame", "node": w }), "invalid_value");
    // The same inside a group the footage feeds.
    ok(&mut s, json!({ "cmd": "group.create", "nodes": [grade, w] }));
    fails(&mut s, json!({ "cmd": "render.range", "node": w, "first": 1, "last": 1 }), "invalid_value");
    // A numbered Write that would land on a frame it reads.
    std::fs::copy(&plate, dir.join("seq.0003.exr")).unwrap();
    set(&mut s, &read, format!("{}/seq.0003.exr", slash(&dir)));
    set(&mut s, &w, format!("{}/seq.####.exr", slash(&dir)));
    fails(&mut s, json!({ "cmd": "render.range", "node": w }), "invalid_value");
    assert_eq!(std::fs::read(&plate).unwrap(), before);
    assert_eq!(std::fs::read(dir.join("seq.0003.exr")).unwrap(), before);
}

#[test]
fn preflight_protects_explicit_paths_aliases_and_the_entire_input_sequence() {
    let dir = temp_dir("output-plan");
    let (mut s, read, grade) = comp(&dir);
    let original = dir.join("plate.exr");
    let before = std::fs::read(&original).unwrap();
    let link = dir.join("alias.exr");
    std::fs::hard_link(&original, &link).unwrap();
    std::fs::create_dir(dir.join("work")).unwrap();
    for path in [&original, &link, &dir.join("work/../plate.exr")] {
        for node in [&read, &grade] {
            let out = fails(&mut s, json!({"cmd":"render.frame","node":node,"path":slash(path)}), "invalid_value");
            assert!(out["error"]["message"].as_str().unwrap().contains("footage"), "{out}");
            assert_eq!(std::fs::read(path).unwrap(), before);
        }
    }
    let path = |name: &str| slash(&dir.join(name));
    for file in ["ref.099.exr", "ref.100.exr"] {
        std::fs::copy(&original, dir.join(file)).unwrap();
    }
    ok(&mut s, json!({"cmd":"param.set","node":read,"param":"path","value":path("ref.###.exr")}));
    let w = ok(
        &mut s,
        json!({"cmd":"node.add","type":"protostar.write@1","params":{"path":path("ref.##.exr")},
        "inputs":{"in":{"node":grade}}}),
    )["id"]
        .clone();
    fails(&mut s, json!({"cmd":"render.range","node":w,"first":99,"last":100}), "invalid_value");
    assert!(!dir.join("ref.99.exr").exists());
    // A held or time-shifted frame can target a different member than it reads.
    fails(&mut s, json!({"cmd":"render.frame","node":grade,"frame":300,"path":path("ref.099.exr")}), "invalid_value");
    for file in ["ref.099.exr", "ref.100.exr"] {
        assert_eq!(std::fs::read(dir.join(file)).unwrap(), before);
    }
    // The same two patterns have disjoint output at frame 99 alone.
    let result = ok(&mut s, json!({"cmd":"render.range","node":w,"first":99,"last":99,"wait":true}));
    assert_eq!(result["state"], "done", "{result}");
    assert!(dir.join("ref.99.exr").exists());
}

#[test]
fn display_lut_is_protected_even_through_an_output_alias() {
    let dir = temp_dir("cube-alias");
    let (mut s, _, grade) = comp(&dir);
    let lut = dir.join("review.cube");
    let cube = b"LUT_1D_SIZE 2\n0 0 0\n1 1 1\n";
    std::fs::write(&lut, cube).unwrap();
    let output = dir.join("review.png");
    std::fs::hard_link(&lut, &output).unwrap();
    ok(
        &mut s,
        json!({"cmd":"comp.set_settings","colour":{"config":"builtin:aces-cg","working":"ACEScg","display_lut":{"path":slash(&lut)}}}),
    );
    let e = fails(&mut s, json!({"cmd":"render.frame","node":grade,"path":slash(&output)}), "invalid_value");
    assert!(e.to_string().contains("display LUT"), "{e}");
    assert_eq!(std::fs::read(&lut).unwrap(), cube);
}

#[test]
fn display_lut_survives_reopen_and_each_render_loads_one_fresh_snapshot() {
    let dir = temp_dir("cube");
    let (mut s, _, grade) = comp(&dir);
    let path = dir.join("display.cube");
    let cube = |rgb: &str| format!("LUT_1D_SIZE 2\n{rgb}\n{rgb}\n");
    std::fs::write(&path, cube("1 0 0")).unwrap();
    ok(
        &mut s,
        json!({"cmd":"comp.set_settings","colour":{"config":"builtin:aces-cg","working":"ACEScg","display_lut":{"path":slash(&path),"input":"ACEScg","interpolation":"linear"}}}),
    );
    let w = ok(
        &mut s,
        json!({"cmd":"node.add","type":"protostar.write@1",
        "params":{"path":slash(&dir.join("look.####.png")),"bake_lut":true},"inputs":{"in":{"node":grade}}}),
    )["id"]
        .clone();
    let saved = dir.join("look.comp");
    ok(&mut s, json!({"cmd":"session.save_as","path":saved}));
    drop(s);
    let (mut s, _) = Session::open(protostar_nodes::standard().0, &saved).unwrap();
    s.set_device(Device::Cpu);
    let request = json!({"cmd":"render.range","node":w,"wait":true});
    let output = dir.join("look.0001.png");
    assert_eq!(ok(&mut s, request.clone())["frames_done"], 3);
    let first = std::fs::read(&output).unwrap();
    assert_eq!(first, std::fs::read(dir.join("look.0003.png")).unwrap());
    std::fs::write(&path, cube("0 1 0")).unwrap();
    assert_eq!(ok(&mut s, request.clone())["frames_done"], 3);
    let green = std::fs::read(&output).unwrap();
    assert_ne!(first, green);
    std::fs::remove_file(&path).unwrap();
    let error = fails(&mut s, request, "render_error");
    assert!(error.to_string().contains("display.cube"));
    assert_eq!(green, std::fs::read(&output).unwrap());
    ok(&mut s, json!({"cmd":"param.set","node":w,"param":"path","value":slash(&dir.join("yt.mp4"))}));
    ok(&mut s, json!({"cmd":"param.set","node":w,"param":"youtube","value":true}));
    let e = fails(&mut s, json!({"cmd":"render.range","node":w,"wait":true}), "invalid_value");
    assert!(e.to_string().contains("YouTube SDR"), "{e}");
}

#[test]
fn incompatible_encoders_fail_without_replacing_anything() {
    let dir = temp_dir("encoder");
    let (mut s, _, grade) = comp(&dir);
    for (file, kind, codec) in [
        ("still.mov", "png", "auto"),
        ("bad.png", "movie", "auto"),
        ("wrong.mp4", "auto", "prores4444"),
        ("bad.####.exr", "jpeg", "auto"),
    ] {
        let path = dir.join(file);
        std::fs::write(&path, b"previous").unwrap();
        let w=ok(&mut s,json!({"cmd":"node.add","type":"protostar.write@1","params":{"path":slash(&path),"file_type":kind,"codec":codec},
            "inputs":{"in":{"node":grade}}}))["id"].clone();
        fails(&mut s, json!({"cmd":"render.range","node":w,"first":1,"last":4,"wait":true}), "invalid_value");
        assert_eq!(std::fs::read(path).unwrap(), b"previous");
    }
    let path = slash(&dir.join("good.####.png"));
    let w = ok(
        &mut s,
        json!({"cmd":"node.add","type":"protostar.write@1","params":{"path":path,"file_type":"png"},
        "inputs":{"in":{"node":grade}}}),
    )["id"]
        .clone();
    let result = ok(&mut s, json!({"cmd":"render.range","node":w,"first":1,"last":4,"wait":true}));
    assert_eq!(result["frames_done"], 4, "{result}");
    for f in 1..=4 {
        let file = std::fs::File::open(dir.join(format!("good.{f:04}.png"))).unwrap();
        let mut png = png::Decoder::new(std::io::BufReader::new(file)).read_info().unwrap();
        let img = png.next_frame(&mut vec![0; png.output_buffer_size().unwrap()]).unwrap();
        assert_eq!((img.width, img.height), (W as u32, H as u32));
    }
}

#[test]
fn a_failing_frame_fails_the_job() {
    let dir = temp_dir("range-fail");
    let (mut s, read, _) = comp(&dir);
    ok(&mut s, json!({ "cmd": "param.set", "node": read, "param": "path", "value": "Z:/no/such/plate.exr" }));
    let w = ok(
        &mut s,
        json!({ "cmd": "node.add", "type": "protostar.write@1",
                "params": { "path": format!("{}/x.####.exr", slash(&dir)) }, "inputs": { "in": { "node": read } } }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let r = ok(&mut s, json!({ "cmd": "render.range", "node": w, "wait": true }));
    assert_eq!(r["state"], json!("failed"), "{r}");
    assert!(r["error"].as_str().unwrap().starts_with("Frame 1:"), "{r}");
}

/// The same queries and renders on the GPU, when there is one: values
/// within half float's precision of the CPU's, and the results say so.
#[test]
fn the_gpu_answers_too() {
    if protostar_gpu::Gpu::open().is_err() {
        return;
    }
    let dir = temp_dir("gpu");
    let (mut s, _, grade) = comp(&dir);
    let sample = json!({ "cmd": "frame.sample", "node": grade, "points": [[3, 5], [40, 30]] });
    let cpu = ok(&mut s, sample.clone());
    assert_eq!(cpu["device"], json!("cpu"));
    s.set_device(Device::Gpu);
    let gpu = ok(&mut s, sample);
    assert_eq!(gpu["device"], json!("gpu"));
    for p in 0..2 {
        let (g, c) = (&gpu["layers"]["rgba"]["points"][p]["value"], &cpu["layers"]["rgba"]["points"][p]["value"]);
        for k in 0..4 {
            let (g, c) = (g[k].as_f64().unwrap(), c[k].as_f64().unwrap());
            assert!((g - c).abs() <= 1e-3 * c.abs().max(1.0), "point {p}: GPU {g}, CPU {c}");
        }
    }
    let again = ok(&mut s, json!({ "cmd": "frame.stats", "node": grade }));
    assert_eq!(again["device"], json!("gpu"));
    let path = slash(&dir.join("gpu.exr"));
    let r = ok(&mut s, json!({ "cmd": "render.frame", "node": grade, "path": path }));
    assert_eq!(r["device"], json!("gpu"));
    assert!(dir.join("gpu.exr").is_file());
}

#[test]
fn audio_is_reserved_and_missing_tracks_never_replace_a_take() {
    if !protostar_io::movie::available() {
        return;
    }
    let dir = temp_dir("audio-safety");
    let (mut s, _, grade) = comp(&dir);
    let audio = dir.join("original.mov");
    assert!(
        std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", "sine=frequency=330:duration=1", "-c:a", "pcm_s16le"])
            .arg(&audio)
            .status()
            .unwrap()
            .success()
    );
    let original = std::fs::read(&audio).unwrap();
    let path = dir.join("deliver.mp4");
    std::fs::write(&path, b"previous take").unwrap();
    let w = ok(
        &mut s,
        json!({"cmd":"node.add","type":"protostar.write@1",
        "params":{"path":slash(&path),"audio_path":slash(&audio),"audio_stream":2},
        "inputs":{"in":{"node":grade}}}),
    )["id"]
        .clone();
    let render = json!({"cmd":"render.range","node":w,"wait":true});
    let set =
        |s: &mut Session, key: &str, value: Json| ok(s, json!({"cmd":"param.set","node":w,"param":key,"value":value}));
    fails(&mut s, render.clone(), "invalid_value");
    set(&mut s, "audio_stream", json!(1));
    set(&mut s, "audio_offset", json!(3));
    fails(&mut s, render.clone(), "invalid_value");
    assert_eq!(std::fs::read(&path).unwrap(), b"previous take");
    set(&mut s, "audio_offset", json!(0));
    set(&mut s, "path", json!(slash(&audio)));
    fails(&mut s, render.clone(), "invalid_value");
    set(&mut s, "audio_mute", json!(true));
    fails(&mut s, render.clone(), "invalid_value");
    assert_eq!(std::fs::read(&audio).unwrap(), original);
    set(&mut s, "path", json!(slash(&path)));
    assert_eq!(ok(&mut s, render.clone())["state"], "done");
    assert!(protostar_io::movie::tracks(&path).unwrap().is_empty());
    set(&mut s, "audio_mute", json!(false));
    assert_eq!(ok(&mut s, render)["state"], "done");
    assert_eq!(protostar_io::movie::tracks(&path).unwrap().len(), 1);
}

/// A movie out of the comp, described, read back in and kept safe.
#[test]
fn a_movie_is_written_whole_and_read_back() {
    if !protostar_io::movie::available() {
        eprintln!("skipped: there is no ffmpeg here");
        return;
    }
    let dir = temp_dir("movie");
    let (mut s, _, grade) = comp(&dir);
    let path = format!("{}/out/shot.mp4", slash(&dir));
    let add = json!({ "cmd": "node.add", "type": "protostar.write@1",
                      "params": { "path": path, "quality": 100 }, "inputs": { "in": { "node": grade } } });
    let w = ok(&mut s, add)["id"].as_str().unwrap().to_owned();
    let r = ok(&mut s, json!({ "cmd": "render.range", "node": w, "wait": true }));
    assert_eq!((&r["state"], &r["frames_done"]), (&json!("done"), &json!(3)), "{r}");
    assert_eq!(std::fs::read_dir(dir.join("out")).unwrap().count(), 1, "the movie and nothing else");

    let info = ok(&mut s, json!({ "cmd": "footage.info", "path": path }));
    assert_eq!(info["frames"], json!({ "first": 1, "last": 3 }), "{info}");
    assert_eq!(info["format"], json!({ "width": W, "height": H }));
    assert_eq!((&info["kind"], &info["fps"]), (&json!("movie"), &json!([24, 1])), "{info}");
    assert!(info["colour_space"].as_str().unwrap().starts_with("sRGB"), "{info}");

    // Read back, its colours are the comp's, less what 8 bits and the
    // subsampled colour cost.
    let back = ok(&mut s, json!({ "cmd": "node.add", "type": "protostar.read@1", "params": { "path": path } }));
    let mut at = |node: &str| {
        let q = json!({ "cmd": "frame.sample", "node": node, "frame": 2, "points": [[20, 12]] });
        let r = ok(&mut s, q)["layers"]["rgba"]["points"][0]["value"].clone();
        (0..3).map(|c| r[c].as_f64().unwrap()).collect::<Vec<_>>()
    };
    let (want, got) = (at(&grade), at(back["id"].as_str().unwrap()));
    for (g, w) in got.iter().zip(&want) {
        assert!((g - w).abs() < 0.05, "{got:?} for {want:?}");
    }

    // One frame would take the place of the rest.
    let r = fails(&mut s, json!({ "cmd": "render.frame", "node": w, "frame": 2 }), "invalid_value");
    assert!(r["error"]["hint"].as_str().unwrap().contains("render.range"), "{r}");
    // A Write that reads the movie it would write.
    ok(&mut s, json!({ "cmd": "node.connect", "node": w, "input": "in", "source": back["id"] }));
    let r = fails(&mut s, json!({ "cmd": "render.range", "node": w }), "invalid_value");
    assert!(r["error"]["message"].as_str().unwrap().contains("over the footage"), "{r}");
    // Stopped, it leaves the movie that was there.
    ok(&mut s, json!({ "cmd": "node.connect", "node": w, "input": "in", "source": grade }));
    let job = ok(&mut s, json!({ "cmd": "render.range", "node": w, "first": 1, "last": 500 }))["job"].clone();
    ok(&mut s, json!({ "cmd": "render.cancel", "job": job }));
    s.wait_jobs();
    assert_eq!(ok(&mut s, json!({ "cmd": "footage.info", "path": path }))["frames"]["last"], json!(3));
    assert_eq!(std::fs::read_dir(dir.join("out")).unwrap().count(), 1);
    // A numbered movie makes no sense, and says so.
    ok(
        &mut s,
        json!({ "cmd": "param.set", "node": w, "param": "path", "value": format!("{}/m.####.mov", slash(&dir)) }),
    );
    let r = fails(&mut s, json!({ "cmd": "render.range", "node": w, "wait": true }), "invalid_value");
    assert!(r["error"]["message"].as_str().unwrap().contains("leave out the frame number"), "{r}");
    fails(&mut s, json!({ "cmd": "footage.info", "path": format!("{}/none.####.exr", slash(&dir)) }), "io_error");
}
