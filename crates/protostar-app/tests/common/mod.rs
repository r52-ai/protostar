// SPDX-License-Identifier: MIT OR Apache-2.0
//! What the app's tests share: the app in a kittest harness on the
//! engine's own GPU device, and shot 1's example comp.

#![allow(dead_code)]

pub mod claude;

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use eframe::egui_wgpu::{WgpuSetup, WgpuSetupExisting};
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use protostar_app::{App, Options};
use protostar_commands::Session;
use protostar_gpu::Gpu;
use protostar_graph::{Graph, Id};
use serde_json::{Value as Json, json};

pub fn slash(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// A fresh folder for one test.
pub fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("protostar-app-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The app in a harness of `size` points, on the engine's device; `None`
/// with no GPU, and the test is skipped. It is in Studio, which most tests
/// were written in and artists may have kept; `tests/workspaces.rs` has the
/// layouts it starts in. `PROTOSTAR_APP_LAYOUT` runs them in another.
pub fn app(options: Options, size: [f32; 2]) -> Option<Harness<'static, App>> {
    let mut h = started(options, size)?;
    let layout = std::env::var("PROTOSTAR_APP_LAYOUT").unwrap_or_else(|_| "Studio".into());
    h.state_mut().use_layout(&layout);
    settle(&mut h);
    Some(h)
}

/// The app as it starts, in the layout a first run or its file gives.
pub fn started(options: Options, size: [f32; 2]) -> Option<Harness<'static, App>> {
    let Ok(gpu) = Gpu::open() else {
        eprintln!("skipped: no GPU");
        return None;
    };
    let setup = WgpuSetupExisting {
        instance: gpu.instance.clone(),
        adapter: gpu.adapter.clone(),
        device: gpu.device.clone(),
        queue: gpu.queue.clone(),
    };
    let exec = Arc::new(protostar_nodes::gpu::executor(gpu));
    let mut h = Harness::builder()
        .with_size(egui::vec2(size[0], size[1]))
        .wgpu_setup(WgpuSetup::Existing(setup))
        .build_eframe(move |cc| {
            let mut app = App::new(cc, exec, options);
            app.file_dialogs = false;
            app
        });
    settle(&mut h);
    Some(h)
}

/// Steps the harness until the viewer shows what it was last asked for.
pub fn settle(h: &mut Harness<'static, App>) {
    let start = Instant::now();
    loop {
        h.step();
        if h.state().viewer.settled() || (h.state().viewer.error.is_some() && !h.state().viewer.busy()) {
            // One more step draws the frame that arrived.
            h.step();
            return;
        }
        if !h.state().viewer.busy() && h.state().viewer.error.is_none() && start.elapsed() > Duration::from_secs(1) {
            // Nothing to render: an empty slot.
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(60), "the viewer didn't settle");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn ok(s: &mut Session, req: Json) -> Json {
    let v = s.handle(req.clone(), "cli");
    assert_eq!(v["ok"], json!(true), "{req} gave {v:#}");
    v["result"].clone()
}

/// Shot 1's example media, made once per test run: the generated plate
/// (ADR 0027) and background, as `example_plate` writes them.
pub fn media() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        use protostar_io::exr::Window;
        use protostar_io::write::{ExrOptions, LayerData, compression_named, write_exr};
        use protostar_nodes::plate::{self, HEIGHT, WIDTH};
        let out = temp("media");
        let write = |path: &Path, px: &[[f32; 4]]| {
            let channels: Vec<String> = ["r", "g", "b", "a"].map(String::from).to_vec();
            let layer = LayerData { name: "rgba", channels: &channels, px, half: true };
            let opts = ExrOptions {
                compression: compression_named("zip").unwrap(),
                text: vec![("oiio:ColorSpace".into(), "ACEScg".into())],
                fps: None,
            };
            let w = Window { x_min: 0, y_min: 0, x_max: WIDTH as i32 - 1, y_max: HEIGHT as i32 - 1 };
            write_exr(path, WIDTH as u32, HEIGHT as u32, w, &[layer], &opts).unwrap();
        };
        std::fs::create_dir_all(out.join("plate")).unwrap();
        std::fs::create_dir_all(out.join("background")).unwrap();
        for f in plate::FIRST..=plate::LAST {
            write(&out.join(format!("plate/sh_ex.{f:04}.exr")), &plate::frame(f).plate);
        }
        write(&out.join("background/bg_ex.exr"), &plate::background());
        out
    })
}

/// Shot 1's example comp, saved in `dir` as `sh_ex_v001.comp`: the plate,
/// the background and a garbage Roto, and the green-screen recipe applied
/// to them with its first pass, as the recipe's own test builds it. Built
/// once per test run, then copied.
pub fn shot1(dir: &Path) -> PathBuf {
    static TEXT: OnceLock<Vec<u8>> = OnceLock::new();
    let text = TEXT.get_or_init(|| std::fs::read(build_shot1(&temp("shot1"))).unwrap());
    let path = dir.join("sh_ex_v001.comp");
    std::fs::write(&path, text).unwrap();
    path
}

/// Shot 1 before anything is keyed: the plate, the background and the
/// garbage Roto, saved in `dir`.
pub fn footage(dir: &Path) -> PathBuf {
    let (mut s, _) = with_footage();
    let path = dir.join("sh_ex_v001.comp");
    ok(&mut s, json!({"cmd": "session.save_as", "path": slash(&path)}));
    path
}

/// A session holding the footage, and its nodes: plate, background and
/// garbage.
fn with_footage() -> (Session, [String; 3]) {
    let media = media();
    let (reg, _) = protostar_nodes::standard();
    let mut s = Session::new(reg);
    s.journal = false;
    ok(
        &mut s,
        json!({"cmd": "comp.set_settings", "frames": {"first": 1001, "last": 1024},
        "format": {"width": 960, "height": 540, "aspect": 1.0}}),
    );
    let add = |s: &mut Session, ty: &str, name: &str, params: Json, pos: [f64; 2]| -> String {
        ok(s, json!({"cmd": "node.add", "type": ty, "name": name, "params": params, "pos": pos}))["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let plate = add(
        &mut s,
        "protostar.read@1",
        "Plate",
        json!({"path": slash(&media.join("plate/sh_ex.####.exr"))}),
        [0.0, 0.0],
    );
    let bg = add(
        &mut s,
        "protostar.read@1",
        "Background",
        json!({"path": slash(&media.join("background/bg_ex.exr"))}),
        [0.0, 200.0],
    );
    let shapes: Json = serde_json::from_str(protostar_nodes::plate::garbage_shapes()).unwrap();
    let garbage = add(&mut s, "protostar.roto@1", "Garbage", json!({"shapes": shapes}), [200.0, -150.0]);
    ok(&mut s, json!({"cmd": "node.connect", "node": garbage, "input": "in", "source": plate}));
    (s, [plate, bg, garbage])
}

fn build_shot1(dir: &Path) -> PathBuf {
    let (mut s, [plate, bg, garbage]) = with_footage();
    ok(
        &mut s,
        json!({"cmd": "recipe.apply", "recipe": "protostar.green-screen-key", "first_pass": true, "pos": [400.0, 0.0],
            "slots": {"plate": plate, "background": bg, "garbage": {"node": garbage, "port": "matte"}}}),
    );
    let path = dir.join("sh_ex_v001.comp");
    ok(&mut s, json!({"cmd": "session.save_as", "path": slash(&path)}));
    path
}

/// Steps the harness until `done`, for as long as a render or a call takes.
pub fn until(h: &mut Harness<'static, App>, what: &str, mut done: impl FnMut(&mut Harness<'static, App>) -> bool) {
    let start = Instant::now();
    while !done(h) {
        let said = h.state().assistant.said.iter().rev().take(6);
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "waited too long for {what}: {:#?}",
            said.collect::<Vec<_>>()
        );
        std::thread::sleep(Duration::from_millis(5));
        h.step();
    }
    steps(h, 2);
}

/// Steps the harness `n` times.
pub fn steps(h: &mut Harness<'static, App>, n: usize) {
    for _ in 0..n {
        h.step();
    }
}

/// The node called `name`, at any level; the first if several are.
pub fn node_id(h: &Harness<'static, App>, name: &str) -> Id {
    fn find(g: &Graph, name: &str) -> Option<Id> {
        let here = g.nodes.iter().find(|(_, n)| n.name == name).map(|(id, _)| *id);
        here.or_else(|| g.nodes.values().filter_map(|n| n.graph.as_ref()).find_map(|g| find(g, name)))
    }
    find(&h.state().session().comp().graph, name).unwrap_or_else(|| panic!("no node {name}"))
}

/// Clicks a node's card in the graph.
pub fn click_card(h: &mut Harness<'static, App>, name: &str) {
    h.get_by_role_and_label(Role::Button, name).click();
    steps(h, 2);
}

/// Drags from one place to another, in points.
pub fn drag(h: &mut Harness<'static, App>, from: egui::Pos2, to: egui::Pos2) {
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    for t in [0.2, 0.6, 1.0] {
        h.hover_at(from + (to - from) * t);
        h.step();
    }
    h.drop_at(to);
    steps(h, 2);
}

/// Drags a wire from one port to another, each named `Node.port`.
pub fn connect(h: &mut Harness<'static, App>, from: &str, to: &str) {
    let (a, b) = (h.get_by_label(from).rect().center(), h.get_by_label(to).rect().center());
    drag(h, a, b);
}

/// Moves the pointer over the viewer, so its keys win over the graph's:
/// over the graph, R adds a Read; over the viewer, it shows red (ADR 0061).
pub fn over_viewer(h: &mut Harness<'static, App>) {
    let at = match h.state().viewer.image_rect {
        Some(r) => r.center(),
        None => h.state().graph.rect.map_or(egui::pos2(400.0, 200.0), |g| g.center_top() - egui::vec2(0.0, 200.0)),
    };
    h.hover_at(at);
    steps(h, 2);
}

/// Clicks the pane tab called `name`, not the node shelf's tab of that
/// name, which sits just above the graph.
pub fn pane_tab(h: &mut Harness<'static, App>, name: &str) {
    let view = h.state().graph.rect.unwrap();
    let shelf = egui::Rect::from_min_max(
        egui::pos2(view.left(), view.top() - protostar_app::graph::SHELF_HEIGHT),
        egui::pos2(view.right(), view.top()),
    );
    let tab = h.get_all_by_label(name).find(|n| !shelf.contains(n.rect().center())).expect(name);
    tab.click();
}

/// Types `text` into the field called `name`, over what it holds, and
/// presses Enter.
pub fn type_into(h: &mut Harness<'static, App>, name: &str, text: &str) {
    // A menu can share the name (File): the field is the lower one.
    let field =
        h.get_all_by_role_and_label(Role::Button, name).max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()));
    field.unwrap().click();
    steps(h, 3);
    h.get_by_role_and_label(Role::TextInput, name).type_text(text);
    h.step();
    h.key_press(egui::Key::Enter);
    steps(h, 3);
}

pub fn shoot(h: &mut Harness<'static, App>, name: &str) {
    if let Some(dir) = std::env::var_os("PROTOSTAR_APP_SHOTS") {
        let img = h.render().expect("render");
        img.save(Path::new(&dir).join(format!("{name}.png"))).unwrap();
    }
}

/// Writes to the assistant and presses Enter.
pub fn write(h: &mut Harness<'static, App>, text: &str) {
    h.get_by_role_and_label(Role::MultilineTextInput, "Message").click();
    steps(h, 2);
    h.get_by_role_and_label(Role::MultilineTextInput, "Message").type_text(text);
    h.step();
    h.key_press(egui::Key::Enter);
    steps(h, 2);
}

/// The size of [`multilayer`]'s picture.
pub const LAYERED: [u32; 2] = [320, 180];

/// A render with its lights in layers of their own, and its depth.
pub fn multilayer(dir: &Path) -> PathBuf {
    const W: u32 = LAYERED[0];
    const H: u32 = LAYERED[1];
    use protostar_io::exr::Window;
    use protostar_io::write::{ExrOptions, LayerData, compression_named, write_exr};
    let disc = |cx: f32, cy: f32, r: f32, c: [f32; 4]| -> Vec<[f32; 4]> {
        let px = (0..W * H).map(|i| {
            let (x, y) = ((i % W) as f32 - cx, (i / W) as f32 - cy);
            let k = (1.0 - (x * x + y * y).sqrt() / r).clamp(0.0, 1.0);
            c.map(|c| c * k)
        });
        px.collect()
    };
    let rgba: Vec<String> = ["r", "g", "b", "a"].map(String::from).to_vec();
    let z = vec!["z".to_owned()];
    let (all, key, rim, depth) = (
        disc(150.0, 90.0, 80.0, [0.8, 0.7, 0.6, 1.0]),
        disc(120.0, 70.0, 60.0, [0.9, 0.7, 0.4, 0.0]),
        disc(190.0, 100.0, 50.0, [0.1, 0.3, 0.9, 0.0]),
        disc(160.0, 90.0, 90.0, [5.0, 0.0, 0.0, 0.0]),
    );
    let layers = [
        LayerData { name: "rgba", channels: &rgba, px: &all, half: true },
        LayerData { name: "key", channels: &rgba, px: &key, half: true },
        LayerData { name: "rim", channels: &rgba, px: &rim, half: true },
        LayerData { name: "depth", channels: &z, px: &depth, half: false },
    ];
    let opts = ExrOptions {
        compression: compression_named("zip").unwrap(),
        text: vec![("oiio:ColorSpace".into(), "ACEScg".into())],
        fps: None,
    };
    let path = dir.join("cg_beauty.exr");
    let w = Window { x_min: 0, y_min: 0, x_max: W as i32 - 1, y_max: H as i32 - 1 };
    write_exr(&path, W, H, w, &layers, &opts).unwrap();
    path
}
