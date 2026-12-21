// SPDX-License-Identifier: MIT OR Apache-2.0
//! Shots 2 and 3 on their examples (phase-2.md, M13): the CG over plate and
//! finishing look recipes, applied over MCP as a client does it, headless:
//! first pass, knobs, checks, and frames compared with `expected/`.
//!
//! Needs the example media, which is generated (`cargo run -p
//! protostar-nodes --example example_shots --release`); each test says so
//! and skips without it. `PROTOSTAR_BLESS=1` writes `expected/`.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use protostar_commands::Session;
use protostar_commands::recipes::builtin_folder;
use serde_json::{Value as Json, json};

/// A recipe and the footage for its slots.
struct Shot {
    folder: &'static str,
    slots: &'static [(&'static str, &'static str, i64)],
    knobs: fn() -> Json,
    look: Option<&'static str>,
}

const CG: Shot = Shot {
    folder: "cg-over-plate",
    slots: &[("cg", "cg/car_ex.####.exr", 1), ("plate", "plate/road_ex.####.exr", 1001)],
    // A blue car in focus, with the posts near and far going soft.
    knobs: || {
        json!({"object_names": "body", "object_colour": [0.15, 1.6, 8.0, 1.0],
            "defocus": 5.0, "focus_distance": 9.2})
    },
    look: None,
};

const LOOK: Shot = Shot {
    folder: "finishing-look",
    slots: &[("plate", "plate/night_ex.####.exr", 1001)],
    knobs: || json!({}),
    look: Some("aura"),
};

fn slash(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

impl Shot {
    fn examples(&self) -> Option<PathBuf> {
        let d = builtin_folder(self.folder).join("examples");
        if self.slots.iter().all(|(_, p, first)| d.join(p.replace("####", &format!("{first:04}"))).is_file()) {
            return Some(d);
        }
        eprintln!("skipped: no example media; run cargo run -p protostar-nodes --example example_shots --release");
        None
    }

    fn id(&self) -> String {
        format!("protostar.{}", self.folder)
    }

    /// A session with a Read for each slot, and `recipe.apply`'s slots.
    fn session(&self, dir: &Path) -> (Session, Json) {
        let (reg, _) = protostar_nodes::standard();
        let mut s = Session::new(reg);
        s.journal = false;
        if let Ok(d) = std::env::var("PROTOSTAR_DEVICE") {
            s.set_device(d.parse().unwrap());
        }
        ok(
            &mut s,
            json!({"cmd": "comp.set_settings", "frames": {"first": 1001, "last": 1010},
                "format": {"width": 960, "height": 540, "aspect": 1.0}}),
        );
        let mut slots = json!({});
        for (slot, path, _) in self.slots {
            let read = json!({"cmd": "node.add", "type": "protostar.read@1", "name": format!("Read_{slot}"),
                "params": {"path": slash(&dir.join(path))}});
            slots[slot] = ok(&mut s, read)["id"].clone();
        }
        (s, slots)
    }

    fn apply(&self, slots: &Json) -> Json {
        let mut req = json!({"recipe": self.id(), "first_pass": true, "slots": slots, "knobs": (self.knobs)()});
        if let Some(l) = self.look {
            req["look"] = json!(l);
        }
        req
    }

    /// The recipe applied in a session of this process.
    fn applied(&self, dir: &Path) -> (Session, Json, String) {
        let (mut s, slots) = self.session(dir);
        let mut req = self.apply(&slots);
        req["cmd"] = json!("recipe.apply");
        let group = ok(&mut s, req)["group"].as_str().unwrap().to_string();
        (s, slots, group)
    }
}

fn ok(s: &mut Session, req: Json) -> Json {
    let v = s.handle(req.clone(), "test");
    assert_eq!(v["ok"], json!(true), "{req} gave {v:#}");
    v["result"].clone()
}

fn knob(s: &mut Session, group: &str, name: &str) -> Json {
    ok(s, json!({"cmd": "param.get", "node": group, "param": name}))["at"].clone()
}

fn check(checks: &Json, id: &str) -> Json {
    let list = checks["checks"].as_array().unwrap();
    list.iter().find(|c| c["id"] == id).unwrap_or_else(|| panic!("no check {id}")).clone()
}

/// An MCP client on a `protostar mcp --just-do-it` process.
struct Client {
    child: Child,
    to: ChildStdin,
    from: BufReader<ChildStdout>,
    next: u64,
}

impl Client {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_protostar"))
            .args(["mcp", "--just-do-it"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("start protostar mcp");
        let to = child.stdin.take().unwrap();
        let from = BufReader::new(child.stdout.take().unwrap());
        let mut c = Client { child, to, from, next: 1 };
        let hello = json!({"protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "shots", "version": "1"}});
        c.rpc("initialize", hello);
        c.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        c
    }

    fn send(&mut self, msg: &Json) {
        writeln!(self.to, "{msg}").unwrap();
        self.to.flush().unwrap();
    }

    fn rpc(&mut self, method: &str, params: Json) -> Json {
        let id = self.next;
        self.next += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let mut line = String::new();
        self.from.read_line(&mut line).unwrap();
        let reply: Json = serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line}"));
        assert!(reply.get("error").is_none(), "{method} gave {reply:#}");
        reply["result"].clone()
    }

    fn tool(&mut self, name: &str, args: Json) -> Json {
        let r = self.rpc("tools/call", json!({"name": name, "arguments": args}));
        let env: Json = serde_json::from_str(r["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(env["ok"], json!(true), "{name} {args} gave {env:#}");
        env["result"].clone()
    }

    fn close(mut self) {
        drop(self.to);
        assert!(self.child.wait().unwrap().success());
    }
}

fn read_exr(path: &Path) -> std::collections::BTreeMap<String, Vec<f32>> {
    let f = protostar_io::exr::ExrFile::open(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    f.decode(0, None).unwrap().into_iter().map(|p| (p.name, p.samples)).collect()
}

/// The exit test of M13 for one recipe.
fn renders_over_mcp(shot: &Shot) {
    let Some(dir) = shot.examples() else { return };
    let tmp = std::env::temp_dir().join(format!("protostar-{}-{}", shot.folder, std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let comp = tmp.join("shot.comp");
    let (mut s, slots) = shot.session(&dir);
    ok(&mut s, json!({"cmd": "session.save_as", "path": slash(&comp)}));
    drop(s);

    let mut c = Client::start();
    c.tool("session_open", json!({"path": slash(&comp)}));
    let applied = c.tool("recipe_apply", shot.apply(&slots));
    println!("applied: {applied}");
    let group = applied["group"].as_str().unwrap().to_string();
    let checks = c.tool("checks_run", json!({"group": group}));
    for k in checks["checks"].as_array().unwrap() {
        println!("{} {} value {} pass {}", k["severity"], k["id"], k["value"], k["pass"]);
    }
    for k in checks["checks"].as_array().unwrap() {
        assert_eq!(k["pass"], json!(true), "{k:#}");
    }

    let bless = std::env::var_os("PROTOSTAR_BLESS").is_some();
    for f in [1001, 1006] {
        let want = dir.join(format!("expected/result.{f}.exr"));
        std::fs::create_dir_all(want.parent().unwrap()).unwrap();
        let path = if bless { want.clone() } else { tmp.join(format!("result.{f}.exr")) };
        c.tool("render_frame", json!({"node": group, "frame": f, "path": slash(&path)}));
        if bless {
            continue;
        }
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
    c.close();
    std::fs::remove_dir_all(&tmp).ok();
}

#[test]
fn an_mcp_client_puts_the_car_on_the_road() {
    renders_over_mcp(&CG);
}

#[test]
fn an_mcp_client_gives_the_night_street_its_look() {
    renders_over_mcp(&LOOK);
}

/// The first pass finds the render's layers and frames, and measures the
/// plate.
#[test]
fn the_first_pass_reads_the_render_and_the_plate() {
    let Some(dir) = CG.examples() else { return };
    let (mut s, _, group) = CG.applied(&dir);
    assert_eq!(knob(&mut s, &group, "slip"), json!(1000));
    for (k, want) in [
        ("key_layer", "light_key"),
        ("fill_layer", "light_fill"),
        ("rim_layer", "light_rim"),
        ("depth_layer", "depth"),
        ("shadow_layer", "shadow"),
    ] {
        assert_eq!(knob(&mut s, &group, k), json!(want), "{k}");
    }
    let black = knob(&mut s, &group, "black_level");
    println!("black level {black}, grain {}", knob(&mut s, &group, "grain_match"));
    let black = black.as_f64().or_else(|| black[0].as_f64()).unwrap();
    assert!((0.004..0.03).contains(&black), "{black}: the generator lifts its black by 0.012");
}

/// A render left at its own frames is missing from the shot, and the check
/// says so rather than failing to run.
#[test]
fn the_checks_say_when_the_render_has_no_frames_there() {
    let Some(dir) = CG.examples() else { return };
    let (mut s, _, group) = CG.applied(&dir);
    ok(&mut s, json!({"cmd": "param.set", "node": group, "param": "slip", "value": 1003}));
    let checks = ok(&mut s, json!({"cmd": "checks.run", "group": group, "frames": [1005]}));
    let c = check(&checks, "cg-frames");
    assert_eq!((c["value"].clone(), c["pass"].clone()), (json!(3.0), json!(false)), "{c}");
    assert_eq!(c["frame"], json!(1001.0));
    assert_eq!(check(&checks, "plate-frames")["pass"], json!(true));
}

/// With its lights at 1 and nothing else changed, the lights add up to the
/// renderer's beauty.
#[test]
fn the_lights_add_up_to_the_beauty() {
    let Some(dir) = CG.examples() else { return };
    let (mut s, slots, group) = CG.applied(&dir);
    let sum = {
        let g = s.comp().node(group.parse().unwrap()).unwrap();
        let inner = &g.graph.as_ref().unwrap().nodes;
        json!(inner.iter().find(|(_, n)| n.recipe_key.as_deref() == Some("add_rim")).unwrap().0)
    };
    for at in [[400, 300], [520, 280], [470, 240], [600, 330]] {
        let mut read = |node: &Json, frame: i64| -> Vec<f64> {
            let v = ok(&mut s, json!({"cmd": "frame.sample", "node": node, "frame": frame, "points": [at]}));
            let px = v["layers"]["rgba"]["points"][0]["value"].clone();
            let all: Vec<&Json> =
                px.as_array().map_or_else(|| px.as_object().unwrap().values().collect(), |a| a.iter().collect());
            all.into_iter().map(|v| v.as_f64().unwrap()).collect()
        };
        let (whole, parts) = (read(&slots["cg"], 4), read(&sum, 1004));
        assert!(!whole.is_empty(), "nothing sampled");
        for (a, b) in whole.iter().zip(&parts) {
            assert!((a - b).abs() < 2e-3, "{at:?}: {whole:?} and {parts:?}");
        }
    }
}

/// A sample on the car names what is under it, from the Cryptomatte.
#[test]
fn a_sample_names_the_objects_under_it() {
    let Some(dir) = CG.examples() else { return };
    let (mut s, slots) = CG.session(&dir);
    let v = ok(
        &mut s,
        json!({"cmd": "frame.sample", "node": slots["cg"], "frame": 4, "points": [[430, 320], [10, 10]],
            "layers": ["CryptoObject00", "CryptoObject01"]}),
    );
    println!("{}", v["cryptomatte"]);
    assert_eq!(v["cryptomatte"][0]["CryptoObject"][0]["name"], json!("body"), "{v:#}");
    assert_eq!(v["cryptomatte"][1]["CryptoObject"], json!([]), "nothing in the sky");
}

/// Every look of the finishing recipe sets the same knobs, so one leaves
/// nothing of another behind, and each changes the picture.
#[test]
fn the_four_looks_differ_and_leave_nothing_behind() {
    let Some(dir) = LOOK.examples() else { return };
    let tmp = std::env::temp_dir().join(format!("protostar-looks-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let mut seen: Vec<Vec<f32>> = Vec::new();
    for look in ["aura", "soft", "hot", "anamorphic"] {
        let (mut s, slots) = LOOK.session(&dir);
        let group =
            ok(&mut s, json!({"cmd": "recipe.apply", "recipe": LOOK.id(), "look": look, "slots": slots}))["group"]
                .clone();
        let path = tmp.join(format!("{look}.exr"));
        ok(&mut s, json!({"cmd": "render.frame", "node": group, "frame": 1001, "path": slash(&path)}));
        let red = read_exr(&path).remove("R").expect("a red channel");
        let differs = |o: &Vec<f32>| o.iter().zip(&red).any(|(a, b)| (a - b).abs() > 0.05);
        assert!(seen.iter().all(differs), "{look} looks like another");
        seen.push(red);
    }
    let (reg, _) = protostar_nodes::standard();
    let lib = protostar_commands::recipes::Library::load(&reg, &[]);
    let (recipe, _) = lib.get(&LOOK.id()).expect("the recipe");
    let sets: Vec<Vec<&String>> =
        recipe.looks.iter().map(|(_, l)| l.set.iter().map(|(k, _)| k).filter(|k| *k != "tint").collect()).collect();
    assert!(sets.windows(2).all(|w| w[0] == w[1]), "{sets:?}");
    std::fs::remove_dir_all(&tmp).ok();
}
