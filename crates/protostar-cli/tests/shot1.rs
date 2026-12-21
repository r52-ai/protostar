// SPDX-License-Identifier: MIT OR Apache-2.0
//! M4's exit: the shot 1 graph, built by hand through the CLI, gives a clean
//! key on the generated plate (`protostar_nodes::plate`).

use std::path::{Path, PathBuf};
use std::process::Command;

use protostar_io::exr::{ExrFile, Window};
use protostar_io::write::{ExrOptions, LayerData, compression_named, write_exr};
use protostar_nodes::plate::{self, HEIGHT, WIDTH};
use serde_json::{Value as Json, json};

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("protostar-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn slash(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// Runs `protostar` with `args` on `comp`, with the built-in nodes only, and
/// returns the envelope, which must say ok.
fn ok(comp: &Path, args: &[&str]) -> Json {
    let out = Command::new(env!("CARGO_BIN_EXE_protostar"))
        .args(args)
        .arg("--comp")
        .arg(comp)
        .env_remove("PROTOSTAR_NODE_PATH")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let v: Json = serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("{args:?}: not JSON ({e}): {text}\n{}", String::from_utf8_lossy(&out.stderr)));
    assert!(out.status.success() && v["ok"] == json!(true), "{args:?} gave {v:#}");
    v
}

fn add(comp: &Path, ty: &str, name: &str, params: &str) -> String {
    let v = ok(comp, &["node", "add", "--type", ty, "--name", name, "--params", params]);
    v["result"]["id"].as_str().unwrap().to_string()
}

fn connect(comp: &Path, node: &str, input: &str, source: &str, port: &str) {
    ok(comp, &["node", "connect", "--node", node, "--input", input, "--source", source, "--port", port]);
}

fn write(path: &Path, px: &[[f32; 4]]) {
    let channels: Vec<String> = ["r", "g", "b", "a"].map(String::from).to_vec();
    let layer = LayerData { name: "rgba", channels: &channels, px, half: true };
    let opts = ExrOptions {
        compression: compression_named("zip").unwrap(),
        text: vec![("oiio:ColorSpace".into(), "ACEScg".into())],
        fps: None,
    };
    let w = Window { x_min: 0, y_min: 0, x_max: WIDTH as i32 - 1, y_max: HEIGHT as i32 - 1 };
    write_exr(path, WIDTH as u32, HEIGHT as u32, w, &[layer], &opts).unwrap();
}

/// An EXR's rgba over the format, rows top first; black where its data
/// window doesn't reach.
fn read_exr(path: &Path) -> Vec<[f32; 4]> {
    let file = ExrFile::open(path).unwrap();
    let part = &file.parts().unwrap()[0];
    let w = part.data_window;
    let planes = file.decode(0, None).unwrap();
    let mut out = vec![[0.0; 4]; WIDTH * HEIGHT];
    for (ch, name) in ["R", "G", "B", "A"].iter().enumerate() {
        let Some(p) = planes.iter().find(|p| p.name == *name) else { continue };
        for y in w.y_min.max(0)..=w.y_max.min(HEIGHT as i32 - 1) {
            for x in w.x_min.max(0)..=w.x_max.min(WIDTH as i32 - 1) {
                let src = (y - w.y_min) as usize * w.width() + (x - w.x_min) as usize;
                out[y as usize * WIDTH + x as usize][ch] = p.samples[src];
            }
        }
    }
    out
}

/// Pixels at least `r` pixels from any pixel whose truth is not `which`:
/// the core (alpha 1) or the screen (alpha 0), away from the edge.
fn away_from_edge(alpha: &[f32], r: i32, which: f32) -> Vec<bool> {
    let pure: Vec<bool> = alpha.iter().map(|&a| (a - which).abs() < 1e-6).collect();
    let mut out = vec![false; alpha.len()];
    for y in 0..HEIGHT as i32 {
        for x in 0..WIDTH as i32 {
            out[y as usize * WIDTH + x as usize] = (-r..=r).all(|dy| {
                (-r..=r).all(|dx| {
                    let (u, v) = (x + dx, y + dy);
                    u < 0 || v < 0 || u >= WIDTH as i32 || v >= HEIGHT as i32 || pure[v as usize * WIDTH + u as usize]
                })
            });
        }
    }
    out
}

#[test]
fn the_shot_1_graph_built_through_the_cli_keys_the_generated_plate_cleanly() {
    let dir = temp_dir("shot1");
    let frames = [plate::FIRST, 1012];
    let truth: Vec<_> = frames.iter().map(|&f| plate::frame(f)).collect();
    for (f, t) in frames.iter().zip(&truth) {
        write(&dir.join(format!("plate.{f}.exr")), &t.plate);
    }
    let bg = plate::background();
    write(&dir.join("bg.exr"), &bg);

    let comp = dir.join("sh010_comp_v001.comp");
    ok(&comp, &["session", "new"]);
    ok(&comp, &["comp", "set-settings", "--frames", r#"{"first": 1001, "last": 1024}"#]);
    ok(&comp, &["comp", "set-settings", "--format", r#"{"width": 960, "height": 540, "aspect": 1.0}"#]);

    let read = add(&comp, "protostar.read@1", "Plate", &format!(r#"{{"path": "{}/plate.####.exr"}}"#, slash(&dir)));
    let back = add(&comp, "protostar.read@1", "Background", &format!(r#"{{"path": "{}/bg.exr"}}"#, slash(&dir)));

    // Pick the screen colour as an artist would: the mean of a patch of
    // screen near the subject, where the edges are.
    let pick = ok(&comp, &["frame", "sample", "--node", &read, "--box", "[200, 150, 240, 200]"]);
    let s = &pick["result"]["layers"]["rgba"]["box"]["mean"];
    let screen = format!("[{}, {}, {}, 1.0]", s[0], s[1], s[2]);

    // Clip black above what the uneven screen leaves (about 0.12 at its
    // darkest corners), clip white below the noise in the core.
    let key = add(
        &comp,
        "protostar.keyer@1",
        "Key",
        &format!(r#"{{"screen_colour": {screen}, "clip_black": 0.15, "clip_white": 0.7}}"#),
    );
    connect(&comp, &key, "in", &read, "out");
    let despill = add(&comp, "protostar.despill@1", "Despill", &format!(r#"{{"screen_colour": {screen}}}"#));
    connect(&comp, &despill, "in", &read, "out");
    let roto = add(&comp, "protostar.roto@1", "Garbage", "{}");
    ok(&comp, &["param", "set", "--node", &roto, "--param", "shapes", "--value", plate::garbage_shapes()]);
    connect(&comp, &roto, "in", &read, "out");
    let combine = add(&comp, "protostar.matte-op@1", "MatteCombine", r#"{"op": "max"}"#);
    connect(&comp, &combine, "a", &key, "matte");
    connect(&comp, &combine, "garbage", &roto, "matte");
    let choke = add(&comp, "protostar.erode@1", "Choke", r#"{"size": 0.0}"#);
    connect(&comp, &choke, "in", &combine, "out");
    let soften = add(&comp, "protostar.edge-blur@1", "EdgeSoften", r#"{"size": [2.0, 2.0]}"#);
    connect(&comp, &soften, "in", &choke, "out");
    let cut = add(&comp, "protostar.copy-matte@1", "CutOut", "{}");
    connect(&comp, &cut, "in", &despill, "out");
    connect(&comp, &cut, "matte", &soften, "out");
    let over = add(&comp, "protostar.merge@1", "OverBackground", r#"{"operation": "over"}"#);
    connect(&comp, &over, "a", &cut, "out");
    connect(&comp, &over, "b", &back, "out");
    let wrap = add(&comp, "protostar.light-wrap@1", "LightWrap", r#"{"amount": 0.2}"#);
    connect(&comp, &wrap, "in", &over, "out");
    connect(&comp, &wrap, "matte", &soften, "out");
    connect(&comp, &wrap, "background", &back, "out");
    let grain = add(&comp, "protostar.grain@1", "GrainMatch", r#"{"amount": 0.3}"#);
    connect(&comp, &grain, "in", &wrap, "out");
    ok(&comp, &["session", "save"]);

    for (k, &f) in frames.iter().enumerate() {
        let t = &truth[k];
        let render = |node: &str, name: &str| {
            let path = dir.join(format!("{name}.{f}.exr"));
            ok(&comp, &["render", "frame", "--node", node, "--frame", &f.to_string(), "--path", &slash(&path)]);
            read_exr(&path)
        };
        let keyed = render(&key, "key");
        let matte = render(&soften, "matte");
        let cut_out = render(&cut, "cut");
        let comped = render(&over, "over");
        let last = render(&grain, "final");

        let core = away_from_edge(&t.alpha, 2, 1.0);
        let screen = away_from_edge(&t.alpha, 3, 0.0);
        let want = t.over(&bg);
        let mut m = Measures::default();
        for i in 0..WIDTH * HEIGHT {
            let a = matte[i][3];
            if core[i] {
                m.core += 1;
                m.holes += usize::from(a < 0.98);
            } else if screen[i] {
                m.screen += 1;
                m.left += usize::from(a > 0.02);
                m.rig_keyed = m.rig_keyed.max(keyed[i][3]);
            } else {
                m.edge += 1;
                m.edge_error += f64::from((a - t.alpha[i]).abs());
            }
            if t.alpha[i] > 0.99 {
                // Green over the truth, on average: noise cancels, spill doesn't.
                m.solid += 1;
                m.spill_before += f64::from(t.plate[i][1] - t.fg[i][1]);
                m.spill_after += f64::from(cut_out[i][1] - t.fg[i][1]);
            }
            m.comp_error += f64::from((0..3).map(|c| (comped[i][c] - want[i][c]).abs()).fold(0.0, f32::max));
            m.finish += f64::from((0..3).map(|c| (last[i][c] - comped[i][c]).abs()).fold(0.0, f32::max));
            assert!(last[i].iter().all(|v| v.is_finite()), "frame {f}: pixel {i} isn't finite: {:?}", last[i]);
        }
        let n = (WIDTH * HEIGHT) as f64;
        let holes = m.holes as f64 / m.core as f64;
        let left = m.left as f64 / m.screen as f64;
        let edge = m.edge_error / m.edge as f64;
        let (spill_before, spill_after) = (m.spill_before / m.solid as f64, m.spill_after / m.solid as f64);
        let (comp_error, finish) = (m.comp_error / n, m.finish / n);
        println!(
            "frame {f}: core holes {holes:.5}, screen left {left:.5}, stand keyed alone {:.2}, edge error {edge:.4}, \
             spill {spill_before:.4} to {spill_after:.4}, comp error {comp_error:.5}, wrap and grain {finish:.4}",
            m.rig_keyed
        );
        // The core is solid: as the recipe's core-holes check, at most 0.2%
        // of it below 0.98.
        assert!(holes <= 0.002, "frame {f}: {holes} of the core has holes");
        // The screen is clean, markers and stand too, though the Keyer
        // alone keeps the stand: the garbage matte takes it away.
        assert!(left <= 0.002, "frame {f}: {left} of the screen is left");
        assert!(m.rig_keyed > 0.9, "frame {f}: the Keyer alone should keep the stand");
        // Edges, hair and the veil follow the truth: clip black thins them a
        // little and EdgeBlur softens them.
        assert!(edge <= 0.1, "frame {f}: edges are {edge} off");
        // Despill takes the spill out of the subject.
        assert!(spill_after <= 0.25 * spill_before, "frame {f}: spill {spill_before} only went to {spill_after}");
        // Over the background, the result is the truth's comp, on average.
        assert!(comp_error <= 0.01, "frame {f}: the comp is {comp_error} off");
        // LightWrap and Grain add a little, and no more.
        assert!(finish > 0.0 && finish <= 0.06, "frame {f}: light wrap and grain changed it by {finish}");
    }
}

/// What the exit check measures on one frame.
#[derive(Default)]
struct Measures {
    core: usize,
    holes: usize,
    screen: usize,
    left: usize,
    edge: usize,
    edge_error: f64,
    rig_keyed: f32,
    solid: usize,
    spill_before: f64,
    spill_after: f64,
    comp_error: f64,
    finish: f64,
}
