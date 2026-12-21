// SPDX-License-Identifier: MIT OR Apache-2.0
//! The example comps open and render, and comps without a name are kept
//! (ADR 0057).

use std::path::{Path, PathBuf};

use protostar_commands::examples::EXAMPLES;
use protostar_commands::{Device, Session};
use serde_json::{Value as Json, json};

fn session() -> Session {
    let mut s = Session::new(protostar_nodes::registry_with(&[]).unwrap());
    s.set_device(Device::Cpu);
    s
}

fn ok(s: &mut Session, r: Json) -> Json {
    let reply = s.handle(r.clone(), "ui");
    assert_eq!(reply["ok"], json!(true), "{r}: {reply}");
    reply["result"].clone()
}

#[test]
fn every_example_opens_renders_and_explains_itself() {
    let mut s = session();
    let listed = ok(&mut s, json!({"cmd": "example.list"}));
    assert_eq!(listed.as_array().unwrap().len(), EXAMPLES.len());
    for e in EXAMPLES {
        let info = ok(&mut s, json!({"cmd": "example.open", "id": e.id}));
        assert_eq!(info["unsaved"], json!(false), "{}: nothing is lost by leaving it", e.id);
        assert_eq!(info["undo"], json!(0));
        let c = e.content().unwrap();
        assert_eq!((&info["example"]["label"], &info["example"]["frame"]), (&json!(c.label), &json!(c.frame)));
        let named = |n: &String| s.comp().graph.nodes.values().any(|x| x.name == *n);
        assert!(c.notes.iter().flat_map(|n| &n.nodes).all(named), "{}", e.id);
        assert_eq!(s.comp().graph.backdrops.len(), c.notes.len());
        for node in &c.view {
            let r = ok(
                &mut s,
                json!({"cmd": "frame.stats", "node": node, "frame": info["example"]["frame"], "region": [800, 400, 1100, 600]}),
            );
            let text = r.to_string();
            assert!(!text.contains("null"), "{} {node}: {text}", e.id);
        }
        // The guide talks about nodes that are there.
        let guide = ok(&mut s, json!({"cmd": "guide.get", "of": e.id}))["markdown"].as_str().unwrap().to_owned();
        assert!(guide.contains(&format!("# {}", c.label)) && guide.contains("**The idea:**"), "{}", e.id);
        for word in guide.split('`').skip(1).step_by(2) {
            assert!(s.comp().graph.nodes.values().any(|n| n.name == word), "{}'s guide names {word}", e.id);
        }
    }
    let r = s.handle(json!({"cmd": "example.open", "id": "none-such"}), "ui");
    assert_eq!(r["error"]["hint"], json!("example.list lists them."));
}

fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("protostar-keep-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn files(d: &Path) -> usize {
    std::fs::read_dir(d).map_or(0, |r| r.flatten().count())
}

#[test]
fn a_comp_without_a_name_is_kept_until_it_is_saved() {
    let dir = folder("kept");
    let mut s = session();
    s.keep_unsaved_in(Some(dir.clone()));
    assert_eq!(files(&dir), 0, "an empty comp isn't kept");
    ok(&mut s, json!({"cmd": "node.add", "type": "text", "name": "Title"}));
    ok(&mut s, json!({"cmd": "param.set", "node": "Title", "param": "text", "value": "Lost?"}));
    assert_eq!(files(&dir), 1, "one copy, written over");
    assert!(s.never_saved().is_empty(), "the open comp isn't offered to itself");
    // Gone, as after a crash: another session has it.
    drop(s);
    let mut s = session();
    s.keep_unsaved_in(Some(dir.clone()));
    let kept = s.never_saved();
    assert_eq!(kept.len(), 1);
    let info = ok(&mut s, json!({"cmd": "session.open", "path": kept[0].path}));
    assert_eq!((&info["path"], &info["unsaved"]), (&json!(null), &json!(true)));
    let title = s.comp().graph.nodes.values().next().unwrap().params["text"].clone();
    assert!(serde_json::to_string(&title).unwrap().contains("Lost?"));
    assert_eq!(files(&dir), 1, "carried on, not copied");
    // A new comp leaves it behind, and a save clears only its own.
    ok(&mut s, json!({"cmd": "session.new"}));
    assert_eq!(s.never_saved().len(), 1);
    ok(&mut s, json!({"cmd": "node.add", "type": "shape"}));
    assert_eq!(files(&dir), 2);
    let home = dir.join("saved").join("a.comp");
    std::fs::create_dir_all(home.parent().unwrap()).unwrap();
    ok(&mut s, json!({"cmd": "session.save_as", "path": home}));
    assert_eq!(s.never_saved().len(), 1);
    ok(&mut s, json!({"cmd": "node.add", "type": "shape"}));
    assert_eq!(s.never_saved().len(), 1, "a comp with a path has its journal");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn undoing_everything_leaves_nothing_behind() {
    let dir = folder("undone");
    let mut s = session();
    s.keep_unsaved_in(Some(dir.clone()));
    ok(&mut s, json!({"cmd": "node.add", "type": "shape"}));
    ok(&mut s, json!({"cmd": "undo"}));
    assert_eq!(files(&dir), 0);
    ok(&mut s, json!({"cmd": "redo"}));
    assert_eq!(files(&dir), 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_wrong_name_is_answered_plainly() {
    let mut s = session();
    let r = s.handle(json!({"cmd": "node.get", "node": "Titel"}), "ui");
    assert_eq!(r["error"]["message"], json!("There is no node called Titel."));
    ok(&mut s, json!({"cmd": "node.add", "type": "shape", "name": "S"}));
    ok(&mut s, json!({"cmd": "node.add", "type": "erode", "name": "E"}));
    let r = s.handle(json!({"cmd": "node.connect", "node": "E", "input": "in", "source": "S"}), "ui");
    assert!(r["error"]["hint"].as_str().unwrap_or_default().contains("Shuffle"), "{r}");
}
