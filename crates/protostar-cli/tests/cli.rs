// SPDX-License-Identifier: MIT OR Apache-2.0
//! M2's exit: a comp built, changed, undone, saved and reopened from the CLI
//! alone.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value as Json, json};

fn nodes() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../protostar-commands/tests/nodes")
}

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("protostar-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Runs `protostar` with `args` and the test node types; the envelope and
/// whether it exited 0.
fn protostar(comp: &Path, args: &[&str]) -> (Json, bool) {
    let out = Command::new(env!("CARGO_BIN_EXE_protostar"))
        .args(args)
        .arg("--comp")
        .arg(comp)
        .arg("--node-path")
        .arg(nodes())
        .env_remove("PROTOSTAR_NODE_PATH")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let v: Json = serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("{args:?}: not JSON ({e}): {text}\n{}", String::from_utf8_lossy(&out.stderr)));
    assert_eq!(out.status.success(), v["ok"] == json!(true), "{args:?}: exit status and envelope disagree: {v}");
    (v, out.status.success())
}

fn ok(comp: &Path, args: &[&str]) -> Json {
    let (v, good) = protostar(comp, args);
    assert!(good, "{args:?} gave {v:#}");
    v
}

fn id(v: &Json) -> String {
    v["result"]["id"].as_str().unwrap_or_else(|| panic!("no id in {v}")).to_string()
}

#[test]
fn build_change_undo_save_and_reopen_from_the_cli() {
    let dir = temp_dir("exit");
    let comp = dir.join("sh010_comp_v001.comp");

    ok(&comp, &["session", "new"]);
    assert!(comp.is_file());

    let read =
        id(&ok(&comp, &["node", "add", "--type", "test.read@1", "--params", r#"{"path": "plates/sh010.####.exr"}"#]));
    let grade = id(&ok(&comp, &["node", "add", "--type", "test.grade@1", "--pos", "[0, 120]"]));
    ok(&comp, &["node", "connect", "--node", &grade, "--input", "in", "--source", &read]);
    ok(&comp, &["param", "set", "--node", &grade, "--param", "gamma", "--value", "1.4"]);
    let renamed = ok(&comp, &["node", "rename", "--node", &grade, "--name", "Warm"]);
    assert_eq!(renamed["names"][&grade], json!("Warm"));

    // Undo and redo across separate calls: the log lives in the journal.
    let undone = ok(&comp, &["undo"]);
    assert_eq!(undone["result"]["label"], json!("Rename Grade1 to Warm"));
    ok(&comp, &["undo"]);
    let g = ok(&comp, &["param", "get", "--node", &grade, "--param", "gamma"]);
    assert_eq!(g["result"]["at"], json!(1.0));
    ok(&comp, &["redo"]);

    let info = ok(&comp, &["session", "info"]);
    assert_eq!(info["result"]["unsaved"], json!(true));
    assert_eq!(info["result"]["redo"], json!(1));

    ok(&comp, &["session", "save"]);
    let info = ok(&comp, &["session", "info"]);
    assert_eq!(info["result"]["unsaved"], json!(false));

    // Reopened from the file alone.
    let text = std::fs::read_to_string(&comp).unwrap();
    assert!(text.contains("\"Grade1\"") && text.contains("1.4"), "{text}");
    let d = ok(&comp, &["graph", "describe"]);
    let nodes = d["result"]["nodes"].as_array().unwrap();
    let g = nodes.iter().find(|n| n["id"] == json!(grade)).unwrap();
    assert_eq!(g["inputs"]["in"]["name"], json!("Read1"));
    let gamma = ok(&comp, &["param", "get", "--node", &grade, "--param", "gamma"]);
    assert_eq!(gamma["result"]["at"], json!(1.4));

    // Versioning.
    let v = ok(&comp, &["session", "save-version"]);
    assert!(v["result"]["path"].as_str().unwrap().ends_with("sh010_comp_v002.comp"), "{v}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn refusals_are_envelopes_with_exit_status_1() {
    let dir = temp_dir("refusals");
    let comp = dir.join("a.comp");
    ok(&comp, &["session", "new"]);
    let (v, good) = protostar(&comp, &["node", "add", "--type", "test.nope@1"]);
    assert!(!good);
    assert_eq!(v["error"]["code"], json!("unknown_type"));
    let (v, _) = protostar(&comp, &["txn", "begin"]);
    assert!(v["error"]["hint"].as_str().unwrap().contains("protostar run"));
    let (v, _) = protostar(&dir.join("missing.comp"), &["graph", "describe"]);
    assert_eq!(v["error"]["code"], json!("io_error"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn run_takes_json_lines() {
    use std::io::Write;
    let dir = temp_dir("run");
    let comp = dir.join("b.comp");
    let mut child = Command::new(env!("CARGO_BIN_EXE_protostar"))
        .args(["run", "--comp"])
        .arg(&comp)
        .arg("--node-path")
        .arg(nodes())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let requests = [
        json!({ "cmd": "txn.begin", "label": "Two nodes" }),
        json!({ "cmd": "node.add", "type": "test.read@1" }),
        json!({ "cmd": "node.add", "type": "test.grade@1" }),
        json!({ "cmd": "txn.commit" }),
        json!({ "cmd": "session.save" }),
    ];
    let mut stdin = child.stdin.take().unwrap();
    for r in &requests {
        writeln!(stdin, "{r}").unwrap();
    }
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    let lines: Vec<Json> =
        String::from_utf8_lossy(&out.stdout).lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.len(), requests.len());
    assert!(lines.iter().all(|l| l["ok"] == json!(true)), "{lines:#?}");
    assert_eq!(lines[3]["result"]["undo"], json!("u_0001"));
    let text = std::fs::read_to_string(&comp).unwrap();
    assert!(text.contains("Grade1") && text.contains("Read1"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn schema_and_help() {
    let out = Command::new(env!("CARGO_BIN_EXE_protostar")).arg("schema").output().unwrap();
    let s: Json = serde_json::from_slice(&out.stdout).unwrap();
    assert!(s["requests"]["node.add"]["properties"]["type"].is_object());
    let out = Command::new(env!("CARGO_BIN_EXE_protostar")).args(["help", "node", "add"]).output().unwrap();
    assert!(out.status.success());
    let out = Command::new(env!("CARGO_BIN_EXE_protostar")).args(["help", "node.add"]).output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("--type"));
}

/// The built-in nodes are there without --node-path, and a one-off
/// `render range` waits for its frames before the process ends.
#[test]
fn render_from_the_cli() {
    use protostar_io::exr::Window;
    use protostar_io::write::{ExrOptions, LayerData, compression_named, write_exr};

    let dir = temp_dir("render");
    let slash = |p: &Path| p.to_string_lossy().replace('\\', "/");
    let plate = dir.join("plate.exr");
    let channels: Vec<String> = ["r", "g", "b", "a"].map(String::from).to_vec();
    let px = vec![[0.25f32, 0.5, 0.75, 1.0]; 32 * 16];
    let layer = LayerData { name: "rgba", channels: &channels, px: &px, half: false };
    let opts = ExrOptions {
        compression: compression_named("zip").unwrap(),
        text: vec![("oiio:ColorSpace".into(), "ACEScg".into())],
        fps: None,
    };
    write_exr(&plate, 32, 16, Window { x_min: 0, y_min: 0, x_max: 31, y_max: 15 }, &[layer], &opts).unwrap();

    let comp = dir.join("sh010_comp_v001.comp");
    ok(&comp, &["session", "new"]);
    ok(&comp, &["comp", "set-settings", "--frames", r#"{"first": 1, "last": 4}"#]);
    let read = id(&ok(
        &comp,
        &["node", "add", "--type", "protostar.read@1", "--params", &format!(r#"{{"path": "{}"}}"#, slash(&plate))],
    ));
    let write = id(&ok(
        &comp,
        &[
            "node",
            "add",
            "--type",
            "protostar.write@1",
            "--params",
            &format!(r#"{{"path": "{}/out.####.exr"}}"#, slash(&dir)),
        ],
    ));
    ok(&comp, &["node", "connect", "--node", &write, "--input", "in", "--source", &read]);

    let s = ok(&comp, &["frame", "sample", "--node", &read, "--points", "[[3, 4]]"]);
    assert_eq!(s["result"]["layers"]["rgba"]["points"][0]["value"], json!([0.25, 0.5, 0.75, 1.0]));

    let r = ok(&comp, &["render", "range", "--node", &write]);
    assert_eq!(r["result"]["state"], json!("done"), "{r}");
    for f in 1..=4 {
        assert!(dir.join(format!("out.{f:04}.exr")).is_file(), "frame {f}");
    }
}

#[test]
fn an_example_is_listed_and_saved_as_a_comp() {
    let out = Command::new(env!("CARGO_BIN_EXE_protostar")).args(["example", "list"]).output().unwrap();
    let v: Json = serde_json::from_slice(&out.stdout).unwrap();
    assert!(v["result"].as_array().unwrap().len() >= 3, "{v}");
    let comp = temp_dir("example").join("title.comp");
    ok(&comp, &["example", "open", "--id", "title-over-a-plate"]);
    let graph = ok(&comp, &["graph", "describe"]);
    assert!(graph.to_string().contains("GOLDEN HOUR") || graph.to_string().contains("\"Title\""), "{graph}");
}

#[test]
fn a_lesson_is_tried_installed_and_done_from_the_cli() {
    let dir = temp_dir("lesson");
    let library = dir.join("library");
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../design/ux/lesson-library/neon.pslesson");
    let file = file.to_string_lossy().into_owned();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_protostar"))
            .args(args)
            .args(["--device", "cpu"])
            .env("PROTOSTAR_LESSON_PATH", &library)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        serde_json::from_str::<Json>(&text)
            .unwrap_or_else(|e| panic!("{args:?}: {e}: {text}\n{}", String::from_utf8_lossy(&out.stderr)))
    };
    let count = || run(&["lesson", "list"])["result"].as_array().unwrap().len();
    assert_eq!(count(), 14);
    let tried = run(&["lesson", "validate", "--path", &file]);
    assert_eq!(tried["result"]["ok"], json!(true), "{tried}");
    let digest = tried["result"]["lesson"]["digest"].as_str().unwrap().to_owned();
    let out = run(&["lesson", "install", "--path", &file, "--digest", &digest]);
    assert_eq!(out["result"]["change"], json!("installed"), "{out}");
    assert_eq!(count(), 15);

    let id = tried["result"]["lesson"]["id"].as_str().unwrap().to_owned();
    let comp = dir.join("neon.comp").to_string_lossy().into_owned();
    let out = run(&["lesson", "open", "--id", &id, "--comp", &comp]);
    assert_eq!(out["result"]["lesson"]["version"], json!("1.0.0"), "{out}");
    let done = || run(&["lesson", "check", "--id", &id, "--comp", &comp])["result"]["done"].clone();
    assert_eq!(done(), json!(false));
    run(&["param", "set", "--node", "SignGlow", "--param", "gain", "--value", "1", "--comp", &comp]);
    assert_eq!(done(), json!(true));
    assert_eq!(run(&["lesson", "remove", "--id", &id])["ok"], json!(true));
    assert_eq!(count(), 14);

    // A session for something else to drive has to be told.
    for (args, want) in [(&["run"][..], json!(false)), (&["run", "--allow-lessons"][..], json!(true))] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_protostar"))
            .args(args)
            .env("PROTOSTAR_LESSON_PATH", &library)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let ask = json!({"cmd": "lesson.inspect", "path": file});
        std::io::Write::write_all(&mut child.stdin.take().unwrap(), format!("{ask}\n").as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        let out: Json = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(out["ok"], want, "{args:?}: {out}");
    }
}
