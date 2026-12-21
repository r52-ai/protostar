// SPDX-License-Identifier: MIT OR Apache-2.0
//! Gate 2, part 1, over MCP (phase-1.md, M5): `protostar mcp` as a client
//! starts it, over stdio. The client opens a comp holding the example plate,
//! background and garbage matte, applies protostar.green-screen-key with its
//! first pass, runs its checks and renders frames that match `expected/`.
//! Needs the example media; skips without it.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use protostar_commands::Session;
use protostar_commands::recipes::builtin_folder;
use serde_json::{Value as Json, json};

fn examples() -> Option<PathBuf> {
    let d = builtin_folder("green-screen-key").join("examples");
    if d.join("plate/sh_ex.1001.exr").is_file() && d.join("background/bg_ex.exr").is_file() {
        Some(d)
    } else {
        eprintln!("skipped: no example media; run cargo run -p protostar-nodes --example example_plate --release");
        None
    }
}

fn slash(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// An MCP client on a `protostar mcp` process.
struct Client {
    child: Child,
    to: ChildStdin,
    from: BufReader<ChildStdout>,
    next: u64,
}

impl Client {
    fn start(flags: &[&str]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_protostar"))
            .arg("mcp")
            .args(flags)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("start protostar mcp");
        let to = child.stdin.take().unwrap();
        let from = BufReader::new(child.stdout.take().unwrap());
        let mut c = Client { child, to, from, next: 1 };
        let init = c.rpc(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "gate", "version": "1"}}),
        );
        assert_eq!(init["serverInfo"]["name"], json!("protostar"));
        c.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        c
    }

    fn send(&mut self, msg: Json) {
        writeln!(self.to, "{msg}").unwrap();
        self.to.flush().unwrap();
    }

    fn rpc(&mut self, method: &str, params: Json) -> Json {
        let id = self.next;
        self.next += 1;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let mut line = String::new();
        self.from.read_line(&mut line).unwrap();
        let reply: Json = serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line}"));
        assert_eq!(reply["id"], json!(id));
        assert!(reply.get("error").is_none(), "{method} gave {reply:#}");
        reply["result"].clone()
    }

    /// Calls a tool and returns the request's result; it must succeed.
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

/// The artist's shot: the plate, the background and a garbage matte, saved.
fn shot(dir: &Path, comp: &Path) -> (String, String, String) {
    let (reg, _) = protostar_nodes::standard();
    let mut s = Session::new(reg);
    s.journal = false;
    let mut ok = |req: Json| {
        let v = s.handle(req.clone(), "ui");
        assert_eq!(v["ok"], json!(true), "{req} gave {v:#}");
        v["result"].clone()
    };
    ok(json!({"cmd": "comp.set_settings", "frames": {"first": 1001, "last": 1024},
        "format": {"width": 960, "height": 540, "aspect": 1.0}}));
    let mut add = |ty: &str, name: &str, params: Json| -> String {
        ok(json!({"cmd": "node.add", "type": ty, "name": name, "params": params}))["id"].as_str().unwrap().to_string()
    };
    let plate = add("protostar.read@1", "Plate", json!({"path": slash(&dir.join("plate/sh_ex.####.exr"))}));
    let bg = add("protostar.read@1", "Background", json!({"path": slash(&dir.join("background/bg_ex.exr"))}));
    let shapes: Json = serde_json::from_str(protostar_nodes::plate::garbage_shapes()).unwrap();
    let garbage = add("protostar.roto@1", "Garbage", json!({"shapes": shapes}));
    ok(json!({"cmd": "node.connect", "node": garbage, "input": "in", "source": plate}));
    ok(json!({"cmd": "session.save_as", "path": slash(comp)}));
    (plate, bg, garbage)
}

fn read_exr(path: &Path) -> std::collections::BTreeMap<String, Vec<f32>> {
    let f = protostar_io::exr::ExrFile::open(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    f.decode(0, None).unwrap().into_iter().map(|p| (p.name, p.samples)).collect()
}

#[test]
fn an_mcp_client_keys_the_example_and_renders_its_expected_frames() {
    let Some(dir) = examples() else { return };
    let tmp = std::env::temp_dir().join(format!("protostar-mcp-gate-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let comp = tmp.join("gate.comp");
    let (plate, bg, garbage) = shot(&dir, &comp);

    // Headless with no artist to ask: commands apply, files may be written.
    let mut c = Client::start(&["--just-do-it"]);
    let tools = c.rpc("tools/list", json!({}));
    assert!(tools["tools"].as_array().unwrap().iter().any(|t| t["name"] == "recipe_apply"));
    c.tool("session_open", json!({"path": slash(&comp)}));

    let recipes = c.tool("recipe_list", json!({}));
    assert!(recipes.to_string().contains("protostar.green-screen-key"), "{recipes}");
    let guide = c.tool("guide_get", json!({"of": "protostar.green-screen-key", "section": "matte"}));
    assert!(guide["markdown"].as_str().unwrap().len() > 100);

    let applied = c.tool(
        "recipe_apply",
        json!({"recipe": "protostar.green-screen-key", "first_pass": true,
            "slots": {"plate": plate, "background": bg, "garbage": {"node": garbage, "port": "matte"}}}),
    );
    let group = applied["group"].as_str().unwrap().to_string();
    println!("applied: {applied}");

    let checks = c.tool("checks_run", json!({"group": group}));
    for k in checks["checks"].as_array().unwrap() {
        println!("{} {} value {} pass {}", k["severity"], k["id"], k["value"], k["pass"]);
    }
    assert_eq!(checks["passed"], json!(true), "{checks:#}");

    // It can see the matte it made.
    let r = c.rpc(
        "tools/call",
        json!({"name": "frame_thumbnail", "arguments": {"node": group, "port": "matte", "frame": 1012, "size": 128}}),
    );
    assert_eq!(r["content"][1]["type"], json!("image"));

    for f in [1001, 1012] {
        let path = tmp.join(format!("result.{f}.exr"));
        c.tool("render_frame", json!({"node": group, "frame": f, "path": slash(&path)}));
        let (got, want) = (read_exr(&path), read_exr(&dir.join(format!("expected/result.{f}.exr"))));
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
    c.tool("session_save", json!({}));
    c.close();

    // Without the flags the same client's edits wait for an artist.
    let mut c = Client::start(&["--headless"]);
    c.tool("session_open", json!({"path": slash(&comp)}));
    let r = c.rpc("tools/call", json!({"name": "session_save", "arguments": {}}));
    assert_eq!(r["isError"], json!(true));
    assert!(r["content"][0]["text"].as_str().unwrap().contains("not_allowed"));
    c.close();
    std::fs::remove_dir_all(&tmp).ok();
}

/// With no options and the app running, `protostar mcp` is a way through to
/// the app; here something else answers in the app's place.
#[test]
fn with_no_options_a_client_reaches_the_running_app() {
    use protostar_mcp::control::{Listener, admit};
    let file = std::env::temp_dir().join(format!("protostar-mcp-attach-{}.json", std::process::id()));
    let app = Listener::open(&file).unwrap();
    let (socket, address) = (app.socket().unwrap(), app.address().clone());
    std::thread::spawn(move || {
        let mut c = admit(socket.accept().unwrap().0, &address).unwrap();
        let mut line = String::new();
        while c.read_line(&mut line).unwrap_or(0) > 0 {
            let id = serde_json::from_str::<Json>(&line).unwrap()["id"].clone();
            writeln!(c.get_mut(), "{}", json!({"jsonrpc": "2.0", "id": id, "result": {"app": "here"}})).unwrap();
            line.clear();
        }
    });
    let mut child = Command::new(env!("CARGO_BIN_EXE_protostar"))
        .arg("mcp")
        .env("PROTOSTAR_CONTROL", &file)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut c =
        Client { to: child.stdin.take().unwrap(), from: BufReader::new(child.stdout.take().unwrap()), child, next: 1 };
    assert_eq!(c.rpc("ping", json!({}))["app"], json!("here"));
    c.close();
}
