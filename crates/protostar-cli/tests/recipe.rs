// SPDX-License-Identifier: MIT OR Apache-2.0
//! The green-screen recipe on its example (recipe-format.md, examples/):
//! applied with its first pass, its checks run, and its frames compared
//! with `expected/`. Needs the example media, which is generated
//! (`cargo run -p protostar-nodes --example example_plate --release`); the
//! test says so and skips without it.

use std::path::{Path, PathBuf};

use protostar_commands::Session;
use protostar_commands::recipes::builtin_folder;
use serde_json::{Value as Json, json};

fn examples() -> Option<PathBuf> {
    let d = builtin_folder("green-screen-key").join("examples");
    if d.join("plate/sh_ex.1001.exr").is_file() && d.join("background/bg_ex.exr").is_file() {
        Some(d)
    } else {
        eprintln!(
            "skipped: no example media in {}; run cargo run -p protostar-nodes --example example_plate --release",
            d.display()
        );
        None
    }
}

fn slash(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

fn ok(s: &mut Session, req: Json) -> Json {
    let v = s.handle(req.clone(), "test");
    assert_eq!(v["ok"], json!(true), "{req} gave {v:#}");
    v
}

/// A session with the example's plate, background and garbage matte, and
/// the recipe applied to them with its first pass.
pub fn applied(dir: &Path) -> (Session, String) {
    let (reg, _) = protostar_nodes::standard();
    let mut s = Session::new(reg);
    s.journal = false;
    if let Ok(d) = std::env::var("PROTOSTAR_DEVICE") {
        s.set_device(d.parse().unwrap());
    }
    ok(
        &mut s,
        json!({"cmd": "comp.set_settings", "frames": {"first": 1001, "last": 1024},
        "format": {"width": 960, "height": 540, "aspect": 1.0}}),
    );
    let add = |s: &mut Session, ty: &str, name: &str, params: Json| -> String {
        let v = ok(s, json!({"cmd": "node.add", "type": ty, "name": name, "params": params}));
        v["result"]["id"].as_str().unwrap().to_string()
    };
    let plate = add(&mut s, "protostar.read@1", "Plate", json!({"path": slash(&dir.join("plate/sh_ex.####.exr"))}));
    let bg = add(&mut s, "protostar.read@1", "Background", json!({"path": slash(&dir.join("background/bg_ex.exr"))}));
    let shapes: Json = serde_json::from_str(protostar_nodes::plate::garbage_shapes()).unwrap();
    let garbage = add(&mut s, "protostar.roto@1", "Garbage", json!({"shapes": shapes}));
    ok(&mut s, json!({"cmd": "node.connect", "node": garbage, "input": "in", "source": plate}));
    let v = ok(
        &mut s,
        json!({"cmd": "recipe.apply", "recipe": "protostar.green-screen-key", "first_pass": true,
            "slots": {"plate": plate, "background": bg, "garbage": {"node": garbage, "port": "matte"}}}),
    );
    println!("applied: {}", v["result"]);
    (s, v["result"]["group"].as_str().unwrap().to_string())
}

#[test]
fn the_recipe_keys_its_example_and_passes_its_checks() {
    let Some(dir) = examples() else { return };
    let (mut s, group) = applied(&dir);
    let checks = ok(&mut s, json!({"cmd": "checks.run", "group": group}));
    for c in checks["result"]["checks"].as_array().unwrap() {
        println!("{} {} value {} pass {} frame {}", c["severity"], c["id"], c["value"], c["pass"], c["frame"]);
    }
    assert_eq!(checks["result"]["passed"], json!(true), "{:#}", checks["result"]);
}

#[test]
fn the_checks_catch_a_dirty_key_and_name_the_knob_to_turn() {
    let Some(dir) = examples() else { return };
    let (mut s, group) = applied(&dir);
    // Knobs set through the group, as an agent turns them.
    ok(&mut s, json!({"cmd": "param.set", "node": group, "param": "clip_black", "value": 0.0}));
    ok(&mut s, json!({"cmd": "param.set", "node": group, "param": "clip_white", "value": 1.0}));
    let got = ok(&mut s, json!({"cmd": "param.get", "node": group, "param": "clip_black"}));
    assert_eq!(got["result"]["at"], json!(0.0));
    let checks = ok(&mut s, json!({"cmd": "checks.run", "group": group, "frames": [1001]}));
    let r = &checks["result"];
    assert_eq!(r["passed"], json!(false));
    let check = |id: &str| r["checks"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap().clone();
    let (screen, core) = (check("screen-left"), check("core-holes"));
    println!("screen-left {} core-holes {}", screen["value"], core["value"]);
    assert_eq!(screen["pass"], json!(false));
    assert_eq!(screen["fix"]["knob"], json!("clip_black"));
    assert_eq!(screen["fix"]["direction"], json!("up"));
    assert!(screen["region"].is_array(), "where the screen is left: {screen}");
    assert_eq!(core["pass"], json!(false));
    assert_eq!(core["fix"]["knob"], json!("clip_white"));
}

/// An EXR's channels, by name.
fn read_exr(path: &Path) -> std::collections::BTreeMap<String, Vec<f32>> {
    let f = protostar_io::exr::ExrFile::open(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    f.decode(0, None).unwrap().into_iter().map(|p| (p.name, p.samples)).collect()
}

/// The recipe's output at the expected frames matches `expected/`, within
/// half float's rounding and the GPU's. `PROTOSTAR_BLESS=1` writes them.
#[test]
fn the_recipe_renders_its_expected_frames() {
    let Some(dir) = examples() else { return };
    let (mut s, group) = applied(&dir);
    let expected = dir.join("expected");
    let bless = std::env::var_os("PROTOSTAR_BLESS").is_some();
    let tmp = std::env::temp_dir().join(format!("protostar-recipe-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    for f in [1001, 1012] {
        let want = expected.join(format!("result.{f}.exr"));
        let path = if bless { want.clone() } else { tmp.join(format!("result.{f}.exr")) };
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        ok(&mut s, json!({"cmd": "render.frame", "node": group, "frame": f, "path": slash(&path)}));
        if bless {
            continue;
        }
        assert!(want.is_file(), "no expected frame {}: write them with PROTOSTAR_BLESS=1", want.display());
        let (got, want) = (read_exr(&path), read_exr(&want));
        assert_eq!(got.keys().collect::<Vec<_>>(), want.keys().collect::<Vec<_>>());
        let mut worst = 0.0f32;
        for (ch, g) in &got {
            for (a, b) in g.iter().zip(&want[ch]) {
                worst = worst.max((a - b).abs() / b.abs().max(1.0));
            }
        }
        println!("frame {f}: worst difference {worst}");
        assert!(worst <= 4e-3, "frame {f} is {worst} from expected/");
    }
}

/// A group saved as a recipe loads back and applies again, with its knobs
/// and looks; a saved recipe from outside is listed as not reviewed.
#[test]
fn a_group_saved_as_a_recipe_applies_again() {
    let Some(dir) = examples() else { return };
    let (mut s, group) = applied(&dir);
    let folder = std::env::temp_dir().join(format!("protostar-saved-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let saved = ok(
        &mut s,
        json!({"cmd": "recipe.save", "group": group, "id": "test.saved-key",
        "label": "Saved key", "folder": slash(&folder.join("saved-key"))}),
    );
    println!("{}", saved["result"]);
    s.set_recipe_paths(vec![folder.clone()]);
    let list = ok(&mut s, json!({"cmd": "recipe.list"}));
    let mine = list["result"]["recipes"].as_array().unwrap().iter().find(|r| r["id"] == "test.saved-key").cloned();
    let mine = mine.unwrap_or_else(|| panic!("not listed: {:#}", list["result"]));
    assert_eq!(mine["reviewed"], json!(false), "{mine}");
    assert!(mine["knobs"].as_array().unwrap().iter().any(|k| k["name"] == "clip_black"), "{mine}");
    let inputs = ok(&mut s, json!({"cmd": "node.get", "node": group}));
    let src = |slot: &str| inputs["result"]["inputs"][slot]["node"].clone();
    let again = ok(
        &mut s,
        json!({"cmd": "recipe.apply", "recipe": "test.saved-key", "look": "soft-hair",
        "slots": {"plate": src("plate"), "background": src("background")}}),
    );
    let g2 = again["result"]["group"].as_str().unwrap();
    let soft = ok(&mut s, json!({"cmd": "param.get", "node": g2, "param": "edge_softness"}));
    assert_eq!(soft["result"]["at"], json!(4.0));
}
