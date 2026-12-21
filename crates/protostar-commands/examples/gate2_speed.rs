// SPDX-License-Identifier: MIT OR Apache-2.0
//! Gate 2, part 2 (phase-1.md, M6): a 4K EXR in an ACES view, timed
//! headless on the real engine, as M0's spike timed it on a sketch.
//!
//! Each comp is built through the command layer, as the app would build
//! it. A viewer update is the edit (`param.set`), the render left on the
//! GPU (`GpuExecutor::render_on_gpu`) over the region the viewer shows,
//! and the viewer pass into a viewer-sized image through the OCIO config's
//! default display and view (ADR 0010), waited for. Three kinds:
//!
//! - **New frame:** a frame nothing has decoded, so the file is read,
//!   decoded and uploaded (from the OS's file cache, as M0 measured). Each
//!   case reads a sequence of hard links to its file, so every new frame
//!   is a file Read hasn't seen.
//! - **Edit:** a parameter changed, the rest cached on the GPU.
//! - **View only:** exposure changed; nothing renders.
//! - **Stop:** a new frame stopped 20 ms in, as a newer change stops it
//!   (ADR 0042): the time from the stop to the render's return. Timed
//!   for the first viewer.
//! - **Playback:** 48 new frames played as fast as they come, read ahead
//!   (ADR 0043) with 1 to 4 frames rendered at once, each drawn into the
//!   HD viewer at fit: frames a second after the first, and the first
//!   frame's time.
//!
//! ```sh
//! cargo run -p protostar-commands --example gate2_speed --release -- [--runs N] [--out FILE.md]
//!     [--only TEXT] [--all-layers] [--proxy full|half|quarter]
//! ```
//!
//! The 4K files are M0's (`spikes/gate-2-speed/data`, made by its
//! `tools/make_exrs.py`, or the `gate-2-speed` test data set, in
//! `testdata/` or where `PROTOSTAR_TESTDATA` points); the shot 1 case needs the example plate
//! (`cargo run -p protostar-nodes --example example_plate --release`).
//! Cases whose files are missing are skipped. `WGPU_BACKEND` picks the
//! backend.

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use protostar_color::Colour;
use protostar_commands::Session;
use protostar_commands::recipes::builtin_folder;
use protostar_engine::{Engine, FrameJob, Play, Proxy, ReadAhead, Request, Stop};
use protostar_gpu::{Gpu, GpuExecutor, GpuImage, Look, Viewport};
use protostar_graph::Id;
use serde_json::{Value as Json, json};

const UHD: (u32, u32) = (3840, 2160);
/// Frames in each case's sequence: enough for every new-frame run.
const FRAMES: usize = 450;
/// The first frame playback uses: those before are the other timings'.
const PLAY_FROM: i64 = 1201;
/// Frames played, and frames read ahead.
const PLAY: i64 = 48;
const AHEAD: usize = 8;
/// Frames rendered at once, in turn.
const AT_ONCE: [usize; 4] = [1, 2, 3, 4];

/// A sequence of `FRAMES` frames from 1001 in a folder of its own, each a
/// hard link to `files`, in turn. A file that can't be linked to (on
/// another drive, such as the NAS) is copied into the folder once and the
/// frames link to the copy. Returns its `####` path.
fn sequence(name: &str, files: &[PathBuf]) -> PathBuf {
    let dir = std::env::temp_dir().join("protostar-gate2").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let probe = dir.join("probe.exr");
    let local: Vec<PathBuf> = files
        .iter()
        .enumerate()
        .map(|(k, f)| {
            if std::fs::hard_link(f, &probe).is_ok() {
                std::fs::remove_file(&probe).unwrap();
                f.clone()
            } else {
                let copy = dir.join(format!("source{k}.exr"));
                std::fs::copy(f, &copy).unwrap();
                copy
            }
        })
        .collect();
    for i in 0..FRAMES {
        let to = dir.join(format!("f.{}.exr", 1001 + i));
        let from = &local[i % local.len()];
        if std::fs::hard_link(from, &to).is_err() {
            std::fs::copy(from, &to).unwrap();
        }
    }
    dir.join("f.####.exr")
}

fn slash(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

fn ok(s: &mut Session, req: Json) -> Json {
    let v = s.handle(req.clone(), "ui");
    assert_eq!(v["ok"], json!(true), "{req} gave {v:#}");
    v["result"].clone()
}

fn add(s: &mut Session, ty: &str, name: &str, params: Json) -> Id {
    let id = ok(s, json!({"cmd": "node.add", "type": ty, "name": name, "params": params}))["id"].clone();
    serde_json::from_value(id).unwrap()
}

fn connect(s: &mut Session, node: Id, input: &str, source: Id, port: &str) {
    ok(s, json!({"cmd": "node.connect", "node": node, "input": input, "source": source, "port": port}));
}

/// A comp to time: what the viewer shows, and the edit made each run.
struct Case {
    name: String,
    session: Session,
    shown: Id,
    /// The node and parameter an edit changes, and the value for run `i`.
    edit: (Id, String, Box<dyn Fn(usize) -> Json>),
}

fn new_session(frames: (i64, i64)) -> Session {
    let (reg, _) = protostar_nodes::standard();
    let mut s = Session::new(reg);
    s.journal = false;
    ok(
        &mut s,
        json!({"cmd": "comp.set_settings", "frames": {"first": frames.0, "last": frames.1},
        "format": {"width": UHD.0, "height": UHD.1, "aspect": 1.0}}),
    );
    s
}

fn gain(i: usize) -> Json {
    let g = 1.0 + 0.001 * (i + 1) as f64;
    json!([g, g, g, 1.0])
}

/// Read, then `grades` Grades: each run edits the last.
fn graded(name: &str, file: &Path, grades: usize) -> Case {
    let mut s = new_session((1001, 1000 + FRAMES as i64));
    let seq =
        sequence(&format!("graded-{grades}-{}", file.file_stem().unwrap().to_string_lossy()), &[file.to_path_buf()]);
    let mut last = add(&mut s, "protostar.read@1", "Read", json!({"path": slash(&seq)}));
    for k in 0..grades {
        let g = add(&mut s, "protostar.grade@1", &format!("Grade{}", k + 1), json!({"gain": [1.1, 1.0, 0.9, 1.0]}));
        connect(&mut s, g, "in", last, "out");
        last = g;
    }
    Case { name: name.to_owned(), session: s, shown: last, edit: (last, "gain".into(), Box::new(gain)) }
}

/// Shot 1 at 4K: the example plate and background reformatted to UHD, the
/// garbage Roto drawn at UHD, and the green-screen recipe applied with its
/// first pass. Each run edits Clip black.
fn shot1(examples: &Path) -> Case {
    let mut s = new_session((1001, 1000 + FRAMES as i64));
    let frames: Vec<PathBuf> = (1001..=1024).map(|f| examples.join(format!("plate/sh_ex.{f}.exr"))).collect();
    let seq = sequence("shot1", &frames);
    let plate = add(&mut s, "protostar.read@1", "Plate", json!({"path": slash(&seq)}));
    let bg =
        add(&mut s, "protostar.read@1", "Background", json!({"path": slash(&examples.join("background/bg_ex.exr"))}));
    let to_uhd = json!({"width": UHD.0, "height": UHD.1});
    let plate_uhd = add(&mut s, "protostar.reformat@1", "PlateUHD", to_uhd.clone());
    connect(&mut s, plate_uhd, "in", plate, "out");
    let bg_uhd = add(&mut s, "protostar.reformat@1", "BackgroundUHD", to_uhd);
    connect(&mut s, bg_uhd, "in", bg, "out");
    let mut shapes: Json = serde_json::from_str(protostar_nodes::plate::garbage_shapes()).unwrap();
    for shape in shapes.as_array_mut().unwrap() {
        for p in shape["points"].as_array_mut().unwrap() {
            for v in p.as_array_mut().unwrap() {
                *v = json!(v.as_f64().unwrap() * 4.0);
            }
        }
        shape["feather"] = json!(shape["feather"].as_f64().unwrap() * 4.0);
    }
    let garbage = add(&mut s, "protostar.roto@1", "Garbage", json!({"shapes": shapes}));
    connect(&mut s, garbage, "in", plate_uhd, "out");
    let applied = ok(
        &mut s,
        json!({"cmd": "recipe.apply", "recipe": "protostar.green-screen-key", "first_pass": true,
            "slots": {"plate": plate_uhd, "background": bg_uhd, "garbage": {"node": garbage, "port": "matte"}}}),
    );
    let group: Id = serde_json::from_value(applied["group"].clone()).unwrap();
    let clip = s.comp().node(group).unwrap().params.get("clip_black").cloned();
    let base = clip.and_then(|v| serde_json::to_value(v).ok()).and_then(|v| v.as_f64()).unwrap_or(0.15);
    Case {
        name: "Shot 1's key, plate reformatted to UHD".into(),
        session: s,
        shown: group,
        edit: (group, "clip_black".into(), Box::new(move |i| json!(base + 0.0001 * (i + 1) as f64))),
    }
}

fn median_p95(mut v: Vec<f64>) -> (f64, f64) {
    v.sort_by(f64::total_cmp);
    let at = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    (at(0.5), at(0.95))
}

struct Row {
    case: String,
    viewer: String,
    new_frame: (f64, f64),
    edit_cmd: f64,
    edit: (f64, f64),
    view_only: (f64, f64),
    tiles: usize,
    /// The stop's median and p95 ms, and how many renders had finished
    /// before it.
    stop: Option<(f64, f64, usize)>,
}

fn time_case(
    case: &mut Case,
    engine: &Engine,
    exec: &GpuExecutor,
    runs: usize,
    cold_runs: usize,
    layers: Option<&[&str]>,
    proxy: Proxy,
) -> Vec<Row> {
    let colour = Colour::load(&case.session.comp().settings.colour.config).unwrap();
    let display = colour.default_display();
    let view = colour.default_view(&display);
    let viewers = [
        ("HD viewer, fit (½)", Viewport::fit(UHD.0, UHD.1, 1920, 1080)),
        ("UHD viewer, 1:1", Viewport::fit(UHD.0, UHD.1, UHD.0, UHD.1)),
        ("HD viewer, 1:1, centre", Viewport::centred(UHD.0, UHD.1, 1920, 1080, 1.0)),
    ];
    let mut rows = Vec::new();
    let (node, param, value) = (case.edit.0, case.edit.1.clone(), &case.edit.2);
    let mut edits = 0usize;
    let mut next_frame = case.session.comp().settings.frames.first as f64;
    for (n, (label, vp)) in viewers.into_iter().enumerate() {
        let vp = vp.at(proxy);
        let target = exec.viewer_image(vp.width, vp.height);
        let region = Some(vp.region());
        let mut pass = None;
        let mut update = |s: &Session, frame: f64| {
            let req = Request {
                comp: s.comp(),
                registry: s.registry(),
                colour: &colour,
                node: case.shown,
                output: "out",
                frame,
                region,
                layers,
                stop: None,
                proxy,
            };
            let image = exec.render_on_gpu(engine, &req).unwrap();
            let p = pass.get_or_insert_with(|| {
                exec.view_pass(&colour.view(&image.info.colour_space, &display, &view).unwrap()).unwrap()
            });
            exec.draw(&image, "rgba", p, Look::default(), &vp, &target).unwrap();
            exec.wait().unwrap();
            image
        };

        // New frame: one nothing has decoded or cached.
        let mut cold = Vec::new();
        let mut frame = next_frame;
        for _ in 0..cold_runs + 1 {
            frame = next_frame;
            next_frame += 1.0;
            let t = Instant::now();
            update(&case.session, frame);
            cold.push(t.elapsed().as_secs_f64() * 1e3);
        }
        cold.remove(0); // the first also builds pipelines

        // Stop: a new frame stopped 20 ms in.
        let stop = (n == 0).then(|| {
            let mut took = Vec::new();
            let mut finished = 0;
            for _ in 0..cold_runs {
                let stop = Stop::new();
                let req = Request {
                    comp: case.session.comp(),
                    registry: case.session.registry(),
                    colour: &colour,
                    node: case.shown,
                    output: "out",
                    frame: next_frame,
                    region,
                    layers,
                    stop: Some(&stop),
                    proxy,
                };
                next_frame += 1.0;
                let (was, ms) = std::thread::scope(|s| {
                    let h = s.spawn(|| {
                        let r = exec.render_on_gpu(engine, &req);
                        exec.wait().unwrap();
                        (r.is_err_and(|e| e.stopped), Instant::now())
                    });
                    std::thread::sleep(Duration::from_millis(20));
                    let at = Instant::now();
                    stop.stop();
                    let (was, done) = h.join().unwrap();
                    (was, done.saturating_duration_since(at).as_secs_f64() * 1e3)
                });
                if was {
                    took.push(ms);
                } else {
                    finished += 1;
                }
            }
            let (m, p) = if took.is_empty() { (0.0, 0.0) } else { median_p95(took) };
            (m, p, finished)
        });

        // Edit: one parameter, the rest cached.
        let mut edit = Vec::new();
        let mut cmd = Vec::new();
        let mut tiles = 0;
        for k in 0..runs + 10 {
            let t = Instant::now();
            ok(&mut case.session, json!({"cmd": "param.set", "node": node, "param": param, "value": value(edits)}));
            edits += 1;
            let c = t.elapsed().as_secs_f64() * 1e3;
            let image = update(&case.session, frame);
            if k >= 10 {
                cmd.push(c);
                edit.push(t.elapsed().as_secs_f64() * 1e3);
                tiles = image.stats.tiles_rendered;
            }
        }

        // View only: exposure, nothing renders.
        let req = Request {
            comp: case.session.comp(),
            registry: case.session.registry(),
            colour: &colour,
            node: case.shown,
            output: "out",
            frame,
            region,
            layers,
            stop: None,
            proxy,
        };
        let image = exec.render_on_gpu(engine, &req).unwrap();
        let p = exec.view_pass(&colour.view(&image.info.colour_space, &display, &view).unwrap()).unwrap();
        let mut view_only = Vec::new();
        for k in 0..runs + 10 {
            let t = Instant::now();
            let look = Look { exposure: 0.01 * k as f32, ..Look::default() };
            exec.draw(&image, "rgba", &p, look, &vp, &target).unwrap();
            exec.wait().unwrap();
            if k >= 10 {
                view_only.push(t.elapsed().as_secs_f64() * 1e3);
            }
        }

        rows.push(Row {
            case: case.name.clone(),
            viewer: label.to_owned(),
            new_frame: median_p95(cold),
            edit_cmd: median_p95(cmd).0,
            edit: median_p95(edit),
            view_only: median_p95(view_only),
            tiles,
            stop,
        });
        eprintln!("  {label}: done");
    }
    rows
}

/// Playback of `case` at the HD viewer, fit: for each of [`AT_ONCE`],
/// frames a second after the first, and the first frame's ms.
fn time_playback(
    case: &Case,
    engine: &Arc<Engine>,
    exec: &Arc<GpuExecutor>,
    layers: Option<&[&str]>,
    proxy: Proxy,
) -> Vec<(f64, f64)> {
    let colour = Arc::new(Colour::load(&case.session.comp().settings.colour.config).unwrap());
    let display = colour.default_display();
    let view = colour.default_view(&display);
    let vp = Viewport::fit(UHD.0, UHD.1, 1920, 1080).at(proxy);
    let target = exec.viewer_image(vp.width, vp.height);
    let region = Some(vp.region());
    let comp = Arc::new(case.session.comp().clone());
    let registry = Arc::new(case.session.registry().clone());
    let layers: Option<Arc<Vec<String>>> = layers.map(|l| Arc::new(l.iter().map(|s| (*s).to_owned()).collect()));
    let node = case.shown;
    let mut pass = None;
    let mut out = Vec::new();
    let mut from = PLAY_FROM;
    for at_once in AT_ONCE {
        let (tx, rx) = mpsc::channel();
        let ahead = ReadAhead::new(at_once, move || {
            let _ = tx.send(());
        });
        let job: FrameJob<protostar_engine::Result<GpuImage>> = {
            let (engine, exec, comp, registry, colour, layers) = (
                Arc::clone(engine),
                Arc::clone(exec),
                Arc::clone(&comp),
                Arc::clone(&registry),
                Arc::clone(&colour),
                layers.clone(),
            );
            Arc::new(move |frame, stop: &Stop| {
                let names: Option<Vec<&str>> = layers.as_ref().map(|l| l.iter().map(String::as_str).collect());
                let req = Request {
                    comp: &comp,
                    registry: &registry,
                    colour: &colour,
                    node,
                    output: "out",
                    frame: frame as f64,
                    region,
                    layers: names.as_deref(),
                    stop: Some(stop),
                    proxy,
                };
                exec.render_on_gpu(&engine, &req)
            })
        };
        let start = Instant::now();
        // The range runs past the frames played, so reading ahead near
        // the end doesn't loop back to frames already decoded.
        ahead.play(Play { first: from, last: from + PLAY - 1 + AHEAD as i64, from, step: 1, ahead: AHEAD }, job);
        let mut first = 0.0;
        for (k, frame) in (from..from + PLAY).enumerate() {
            let image = loop {
                if let Some(image) = ahead.take(frame) {
                    break image.unwrap();
                }
                let _ = rx.recv_timeout(Duration::from_millis(5));
            };
            let p = pass.get_or_insert_with(|| {
                exec.view_pass(&colour.view(&image.info.colour_space, &display, &view).unwrap()).unwrap()
            });
            exec.draw(&image, "rgba", p, Look::default(), &vp, &target).unwrap();
            exec.wait().unwrap();
            if k == 0 {
                first = start.elapsed().as_secs_f64();
            }
        }
        let rest = start.elapsed().as_secs_f64() - first;
        out.push(((PLAY - 1) as f64 / rest, first * 1e3));
        ahead.stop();
        from += PLAY + AHEAD as i64;
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let runs: usize = arg("--runs").map_or(50, |v| v.parse().expect("--runs N"));
    let cold_runs: usize = arg("--cold-runs").map_or(10, |v| v.parse().expect("--cold-runs N"));
    let out = arg("--out").map(PathBuf::from);
    // The viewer asks for the layer it shows, as the app's does; M6 asked
    // for every layer, which `--all-layers` does again.
    let layers: Option<&[&str]> = if args.iter().any(|a| a == "--all-layers") { None } else { Some(&["rgba"]) };
    // `--proxy half|quarter` renders at a proxy scale (ADR 0044), the
    // viewers showing the same picture.
    let proxy = match arg("--proxy").as_deref() {
        None | Some("full") => Proxy::Full,
        Some("half") => Proxy::Half,
        Some("quarter") => Proxy::Quarter,
        Some(other) => panic!("--proxy full, half or quarter, not {other}"),
    };
    // `--only TEXT` times only the cases whose names hold it.
    let only = arg("--only");

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // M0's files: where the spike made them, else the test data's set.
    let testdata = std::env::var_os("PROTOSTAR_TESTDATA").map_or_else(|| root.join("testdata"), PathBuf::from);
    let data = [root.join("spikes/gate-2-speed/data"), testdata.join("gate-2-speed")]
        .into_iter()
        .find(|d| d.join("plate_4k_zip.exr").is_file())
        .unwrap_or_else(|| root.join("spikes/gate-2-speed/data"));
    let examples = builtin_folder("green-screen-key").join("examples");

    let gpu = Gpu::open().expect("a GPU");
    let header = format!("{} · {}", gpu.name, gpu.backend);
    eprintln!("{header}");
    let exec = Arc::new(protostar_nodes::gpu::executor(gpu));
    let engine = Arc::new(protostar_nodes::standard().1);

    let mut cases: Vec<Case> = Vec::new();
    let plate = data.join("plate_4k_zip.exr");
    let render = data.join("render_4k_piz.exr");
    let parts = data.join("render_4k_multipart_zip.exr");
    if plate.is_file() {
        cases.push(graded("Plate, ZIP, RGB half: Read, Grade", &plate, 1));
        cases.push(graded("Plate, ZIP: Read, 10 Grades", &plate, 10));
    } else {
        eprintln!("skipped: no {}", plate.display());
    }
    if render.is_file() {
        cases.push(graded("Render, PIZ, 23 channels: Read, Grade", &render, 1));
    } else {
        eprintln!("skipped: no {}", render.display());
    }
    if parts.is_file() {
        cases.push(graded("Render, ZIP, 23 channels in 8 parts: Read, Grade", &parts, 1));
    } else {
        eprintln!("skipped: no {}", parts.display());
    }
    if examples.join("plate/sh_ex.1001.exr").is_file() {
        cases.push(shot1(&examples));
    } else {
        eprintln!("skipped: no example plate");
    }
    if let Some(only) = &only {
        cases.retain(|c| c.name.contains(only.as_str()));
    }

    let needed = 3 * (cold_runs + 1) + cold_runs;
    let before = (PLAY_FROM - 1001) as usize;
    assert!(needed <= before, "--cold-runs {cold_runs} needs {needed} frames, more than {before}");
    assert!(before + AT_ONCE.len() * (PLAY as usize + AHEAD) <= FRAMES);
    let mut rows = Vec::new();
    let mut plays = Vec::new();
    for case in &mut cases {
        eprintln!("{}", case.name);
        rows.extend(time_case(case, &engine, &exec, runs, cold_runs, layers, proxy));
        plays.push((case.name.clone(), time_playback(case, &engine, &exec, layers, proxy)));
        eprintln!("  playback: done");
    }

    let mut asked = layers.map_or_else(|| "every layer".to_owned(), |l| l.join(", "));
    match proxy {
        Proxy::Full => {}
        Proxy::Half => asked.push_str(", at proxy ½"),
        Proxy::Quarter => asked.push_str(", at proxy ¼"),
    }
    let mut md = format!("### {header}, the viewer asking for {asked}\n\n");
    md.push_str("| Comp | Viewer | Tiles an edit renders | New frame ms (median / p95) | Edit ms (median / p95) | of which param.set ms | View only ms (median / p95) | Stop ms (median / p95) |\n");
    md.push_str("|---|---|---|---|---|---|---|---|\n");
    for r in &rows {
        md.push_str(&format!(
            "| {} | {} | {} | {:.1} / {:.1} | {:.2} / {:.2} | {:.2} | {:.2} / {:.2} | {} |\n",
            r.case,
            r.viewer,
            r.tiles,
            r.new_frame.0,
            r.new_frame.1,
            r.edit.0,
            r.edit.1,
            r.edit_cmd,
            r.view_only.0,
            r.view_only.1,
            match r.stop {
                None => "".to_owned(),
                Some((m, p, 0)) => format!("{m:.1} / {p:.1}"),
                Some((m, p, done)) => format!("{m:.1} / {p:.1} ({done} finished first)"),
            }
        ));
    }
    md.push_str(&format!(
        "\nMedian and 95th percentile: edits and view changes of {runs} runs after 10 warm-up runs, new frames of {cold_runs}. \
         Each is wall-clock time from the change to the viewer image finished on the GPU; \
         a stop, from the stop to the render's return, of {cold_runs} new frames stopped 20 ms in.\n"
    ));
    md.push_str(&format!(
        "\n#### Playback, read ahead, HD viewer at fit\n\nFrames a second after the first, and the first frame's ms, \
         of {PLAY} new frames played as fast as they come, {AHEAD} read ahead, by frames rendered at once.\n\n| Comp |"
    ));
    for n in AT_ONCE {
        md.push_str(&format!(" {n} at once |"));
    }
    md.push_str(&format!("\n|---|{}\n", "---|".repeat(AT_ONCE.len())));
    for (name, p) in &plays {
        md.push_str(&format!("| {name} |"));
        for (fps, first) in p {
            md.push_str(&format!(" {fps:.1} fps ({first:.0} ms) |"));
        }
        md.push('\n');
    }
    println!("{md}");
    if let Some(out) = out {
        let mut all = std::fs::read_to_string(&out).unwrap_or_default();
        all.push_str(&md);
        all.push('\n');
        std::fs::write(&out, all).unwrap();
    }
}
