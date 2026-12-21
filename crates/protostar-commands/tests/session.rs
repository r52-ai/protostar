// SPDX-License-Identifier: MIT OR Apache-2.0
//! The session: the envelope, undo and redo, transactions, change sets, the
//! journal, and a test for every error code the API lists.

use std::path::{Path, PathBuf};

use protostar_commands::{CATALOG, Session, schema};
use protostar_graph::{ErrorCode, Registry};
use serde_json::{Value as Json, json};

fn registry() -> Registry {
    let mut r = Registry::new();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/nodes");
    r.register_dir(&dir).unwrap();
    r
}

fn session() -> Session {
    Session::with_seed(registry(), 7)
}

/// Sends a request that must succeed.
fn ok(s: &mut Session, req: Json) -> Json {
    let out = s.handle(req.clone(), "cli");
    assert_eq!(out["ok"], json!(true), "{req} gave {out:#}");
    out
}

/// Sends a request that must fail with `code`.
fn fails(s: &mut Session, req: Json, code: &str) -> Json {
    fails_as(s, req, code, "cli")
}

fn fails_as(s: &mut Session, req: Json, code: &str, sender: &str) -> Json {
    let out = s.handle(req.clone(), sender);
    assert_eq!(out["ok"], json!(false), "{req} succeeded: {out:#}");
    assert_eq!(out["error"]["code"], json!(code), "{req} gave {out:#}");
    assert!(!out["error"]["message"].as_str().unwrap_or("").is_empty());
    out
}

fn add(s: &mut Session, ty: &str) -> String {
    let out = ok(s, json!({ "cmd": "node.add", "type": ty }));
    out["result"]["id"].as_str().unwrap_or_else(|| panic!("no node id in {out}")).to_string()
}

fn gamma(s: &mut Session, node: &str) -> Json {
    ok(s, json!({ "cmd": "param.get", "node": node, "param": "gamma" }))["result"]["at"].clone()
}

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("protostar-commands-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn a_command_answers_with_a_diff_names_and_an_undo_id() {
    let mut s = session();
    let out = ok(&mut s, json!({ "cmd": "node.add", "type": "test.grade@1" }));
    let id = out["result"]["id"].as_str().unwrap();
    assert_eq!(out["rev"], json!(1));
    assert_eq!(out["undo"], json!("u_0001"));
    assert_eq!(out["names"][id], json!("Grade1"));
    let diff = out["diff"].as_array().unwrap();
    assert!(diff.iter().any(|op| op["op"] == "add" && op["path"] == format!("/graph/nodes/{id}")), "{out:#}");
}

#[test]
fn a_command_that_changes_nothing_is_not_logged() {
    let mut s = session();
    let g = add(&mut s, "test.grade@1");
    let out = ok(&mut s, json!({ "cmd": "node.rename", "node": g, "name": "Grade1" }));
    assert_eq!(out["diff"], json!([]));
    assert_eq!(out["undo"], Json::Null);
    assert_eq!(out["rev"], json!(1));
}

#[test]
fn undo_and_redo_walk_the_log() {
    let mut s = session();
    let g = add(&mut s, "test.grade@1");
    ok(&mut s, json!({ "cmd": "param.set", "node": g, "param": "gamma", "value": 2.0 }));
    assert_eq!(gamma(&mut s, &g), json!(2.0));
    ok(&mut s, json!({ "cmd": "undo" }));
    assert_eq!(gamma(&mut s, &g), json!(1.0));
    ok(&mut s, json!({ "cmd": "redo" }));
    assert_eq!(gamma(&mut s, &g), json!(2.0));
    let log = ok(&mut s, json!({ "cmd": "log.list" }));
    let labels: Vec<&str> =
        log["result"]["entries"].as_array().unwrap().iter().map(|e| e["label"].as_str().unwrap()).collect();
    assert_eq!(labels, ["Add Grade1", "Set Grade1.gamma"]);

    // A new command clears the redo stack.
    ok(&mut s, json!({ "cmd": "undo" }));
    ok(&mut s, json!({ "cmd": "param.set", "node": g, "param": "gamma", "value": 3.0 }));
    fails(&mut s, json!({ "cmd": "redo" }), "invalid_value");

    // Undo back to empty.
    ok(&mut s, json!({ "cmd": "undo" }));
    ok(&mut s, json!({ "cmd": "undo" }));
    assert!(s.comp().graph.nodes.is_empty());
    fails(&mut s, json!({ "cmd": "undo" }), "invalid_value");
}

#[test]
fn a_transaction_is_one_log_entry() {
    let mut s = session();
    ok(&mut s, json!({ "cmd": "txn.begin", "label": "Build the chain" }));
    let r = add(&mut s, "test.read@1");
    let g = add(&mut s, "test.grade@1");
    ok(&mut s, json!({ "cmd": "node.connect", "node": g, "input": "in", "source": r }));
    fails(&mut s, json!({ "cmd": "undo" }), "invalid_value");
    let out = ok(&mut s, json!({ "cmd": "txn.commit" }));
    assert_eq!(out["result"]["undo"], json!("u_0001"));
    let log = ok(&mut s, json!({ "cmd": "log.list" }));
    assert_eq!(log["result"]["entries"].as_array().unwrap().len(), 1);
    assert_eq!(log["result"]["entries"][0]["label"], json!("Build the chain"));
    ok(&mut s, json!({ "cmd": "undo" }));
    assert!(s.comp().graph.nodes.is_empty());
}

#[test]
fn an_aborted_transaction_leaves_the_comp_as_it_was() {
    let mut s = session();
    let g = add(&mut s, "test.grade@1");
    ok(&mut s, json!({ "cmd": "txn.begin" }));
    ok(&mut s, json!({ "cmd": "param.set", "node": g, "param": "gamma", "value": 2.0 }));
    add(&mut s, "test.read@1");
    ok(&mut s, json!({ "cmd": "txn.abort" }));
    assert_eq!(s.comp().graph.nodes.len(), 1);
    assert_eq!(gamma(&mut s, &g), json!(1.0));
}

#[test]
fn a_change_set_lands_only_when_accepted() {
    let mut s = session();
    let g = add(&mut s, "test.grade@1");
    let cs = ok(&mut s, json!({ "cmd": "changeset.begin", "label": "Warmer" }))["result"]["changeset"].clone();
    let out = ok(&mut s, json!({ "cmd": "param.set", "node": g, "param": "gamma", "value": 2.0, "changeset": cs }));
    assert_eq!(out["changeset"], cs);
    assert_eq!(gamma(&mut s, &g), json!(1.0));
    let staged = ok(&mut s, json!({ "cmd": "param.get", "node": g, "param": "gamma", "changeset": cs }));
    assert_eq!(staged["result"]["at"], json!(2.0));

    // The artist's unrelated change doesn't conflict.
    let r = add(&mut s, "test.read@1");
    ok(&mut s, json!({ "cmd": "changeset.accept", "changeset": cs }));
    assert_eq!(gamma(&mut s, &g), json!(2.0));
    assert!(s.comp().node(r.parse().unwrap()).is_some());
    let log = ok(&mut s, json!({ "cmd": "log.list" }));
    assert_eq!(log["result"]["entries"][2]["label"], json!("Warmer"));
    ok(&mut s, json!({ "cmd": "undo" }));
    assert_eq!(gamma(&mut s, &g), json!(1.0));
}

#[test]
fn a_change_set_is_previewed_while_it_is_open() {
    let mut s = session();
    let g = add(&mut s, "test.grade@1");
    let cs = ok(&mut s, json!({ "cmd": "changeset.begin", "label": "Warmer" }))["result"]["changeset"].clone();
    ok(&mut s, json!({ "cmd": "param.set", "node": g, "param": "gamma", "value": 2.0, "changeset": cs }));
    let (doc, log) = (s.comp().document(), s.log().0.len());
    assert!(s.previewed().is_none());
    ok(&mut s, json!({ "cmd": "changeset.preview", "changeset": cs }));
    let staged = s.previewed().expect("previewed").staged.clone();
    assert_eq!(serde_json::to_value(&staged.node(g.parse().unwrap()).unwrap().params["gamma"]).unwrap()["const"], 2.0);
    assert_eq!((s.comp().document(), s.log().0.len()), (doc, log), "looking changes nothing");
    ok(&mut s, json!({ "cmd": "changeset.preview", "changeset": cs, "on": false }));
    assert!(s.previewed().is_none());
    ok(&mut s, json!({ "cmd": "changeset.preview", "changeset": cs }));
    ok(&mut s, json!({ "cmd": "changeset.accept", "changeset": cs }));
    assert!(s.previewed().is_none(), "accepted, there is nothing to compare");
    fails(&mut s, json!({ "cmd": "changeset.preview", "changeset": cs }), "unknown_id");
}

#[test]
fn reset_placement_is_undoable_and_cannot_be_combined_with_a_shift() {
    let mut s = session();
    let read = add(&mut s, "test.read@1");
    let initial = s.comp().document();
    ok(&mut s, json!({"cmd":"node.set_time","node":read,"in":1001,"out":1120,"offset":1000}));
    let placed = s.comp().document();
    fails(&mut s, json!({"cmd":"node.set_time","node":read,"clear":true,"offset":1}), "invalid_value");
    assert_eq!(s.comp().document(), placed);
    ok(&mut s, json!({"cmd":"node.set_time","node":read,"clear":true}));
    assert_eq!(s.comp().document(), initial);
    ok(&mut s, json!({"cmd":"undo"}));
    assert_eq!(s.comp().document(), placed);
}

#[test]
fn log_entries_have_their_time() {
    let mut s = Session::new(registry());
    s.journal = false;
    add(&mut s, "test.grade@1");
    let log = ok(&mut s, json!({ "cmd": "log.list" }));
    assert!(log["result"]["entries"][0]["time"].as_u64().unwrap() > 1_700_000_000);
    // A seeded session, whose files must come out the same, has none.
    let mut s = session();
    add(&mut s, "test.grade@1");
    let log = ok(&mut s, json!({ "cmd": "log.list" }));
    assert_eq!(log["result"]["entries"][0]["time"], Json::Null);
}

#[test]
fn a_rejected_change_set_is_gone() {
    let mut s = session();
    let g = add(&mut s, "test.grade@1");
    let cs = ok(&mut s, json!({ "cmd": "changeset.begin", "label": "Try" }))["result"]["changeset"].clone();
    ok(&mut s, json!({ "cmd": "param.set", "node": g, "param": "gamma", "value": 2.0, "changeset": cs }));
    ok(&mut s, json!({ "cmd": "changeset.reject", "changeset": cs }));
    assert_eq!(gamma(&mut s, &g), json!(1.0));
    fails(&mut s, json!({ "cmd": "changeset.accept", "changeset": cs }), "unknown_id");
}

#[test]
fn mcp_clients_edit_a_change_set_unless_the_artist_says_just_do_it() {
    let mut s = session();
    let out = s.handle(json!({ "cmd": "node.add", "type": "test.grade@1" }), "mcp:claude");
    assert_eq!(out["ok"], json!(true), "{out}");
    let cs = out["changeset"].clone();
    assert_eq!(cs, json!("cs_0001"));
    assert!(s.comp().graph.nodes.is_empty());
    // The client's next command goes to the same change set.
    let out = s.handle(json!({ "cmd": "node.add", "type": "test.read@1" }), "mcp:claude");
    assert_eq!(out["changeset"], cs);
    let info = ok(&mut s, json!({ "cmd": "session.info" }));
    assert_eq!(info["result"]["changesets"][0]["sender"], json!("mcp:claude"));
    assert_eq!(info["result"]["changesets"][0]["label"], json!("claude"));
    ok(&mut s, json!({ "cmd": "changeset.accept", "changeset": cs }));
    assert_eq!(s.comp().graph.nodes.len(), 2);

    s.just_do_it = true;
    let out = s.handle(json!({ "cmd": "node.add", "type": "test.grade@1" }), "mcp:claude");
    assert_eq!(out["changeset"], Json::Null);
    assert_eq!(s.comp().graph.nodes.len(), 3);
}

#[test]
fn staged_ids_never_meet_the_comps() {
    let mut s = session();
    let cs = ok(&mut s, json!({ "cmd": "changeset.begin", "label": "Agent" }))["result"]["changeset"].clone();
    let staged =
        ok(&mut s, json!({ "cmd": "node.add", "type": "test.grade@1", "changeset": cs }))["result"]["id"].clone();
    let direct = add(&mut s, "test.grade@1");
    assert_ne!(staged, json!(direct));
    // Both names are Grade1, so accepting refuses with the clash named.
    let out = s.handle(json!({ "cmd": "changeset.accept", "changeset": cs }), "cli");
    assert_eq!(out["ok"], json!(false), "{out}");
}

#[test]
fn save_reopen_and_recover_from_the_journal() {
    let dir = temp_dir("journal");
    let path = dir.join("shot1.comp");
    let mut s = session();
    let g = add(&mut s, "test.grade@1");
    ok(&mut s, json!({ "cmd": "session.save_as", "path": path }));
    assert!(path.is_file());
    let info = ok(&mut s, json!({ "cmd": "session.info" }));
    assert_eq!(info["result"]["unsaved"], json!(false));
    assert_eq!(info["result"]["shot"], json!(dir.file_name().unwrap().to_string_lossy()));

    // Two edits after the save, one undone: then the process "crashes".
    ok(&mut s, json!({ "cmd": "param.set", "node": g, "param": "gamma", "value": 2.0 }));
    ok(&mut s, json!({ "cmd": "node.rename", "node": g, "name": "Warm" }));
    ok(&mut s, json!({ "cmd": "undo" }));
    drop(s);

    let (mut s, warnings) = Session::open(registry(), &path).unwrap();
    assert!(warnings.iter().any(|w| w.contains("Recovered 1 edit")), "{warnings:?}");
    assert_eq!(gamma(&mut s, &g), json!(2.0));
    assert_eq!(s.comp().node(g.parse().unwrap()).unwrap().name, "Grade1");
    ok(&mut s, json!({ "cmd": "redo" }));
    assert_eq!(s.comp().node(g.parse().unwrap()).unwrap().name, "Warm");
    ok(&mut s, json!({ "cmd": "session.save" }));
    assert!(!protostar_graph::file::journal_path(&path).exists());

    // A journal from another save is ignored, with a warning.
    std::fs::write(protostar_graph::file::journal_path(&path), "{\"journal\":1,\"base\":\"0\"}\n").unwrap();
    let (s, warnings) = Session::open(registry(), &path).unwrap();
    assert!(warnings.iter().any(|w| w.contains("another save")), "{warnings:?}");
    assert_eq!(s.comp().node(g.parse().unwrap()).unwrap().name, "Warm");

    let v = Session::open(registry(), &path).unwrap().0.handle(json!({ "cmd": "session.save_version" }), "cli");
    assert!(v["result"]["path"].as_str().unwrap().ends_with("shot1_v001.comp"), "{v}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Roto's shapes go in as JSON, come back with every field filled in,
/// refuse what isn't a shape, and survive saving and opening.
#[test]
fn shapes_are_set_as_json_and_saved() {
    let dir = temp_dir("shapes");
    let path = dir.join("roto.comp");
    let mut s = session();
    let r = add(&mut s, "test.roto@1");
    let shapes = json!([{ "name": "garbage", "points": [[10, 10], [90, 10, -5, 0, 5, 0], [90, 60]], "feather": 3 }]);
    ok(&mut s, json!({ "cmd": "param.set", "node": r, "param": "shapes", "value": shapes }));
    let got = ok(&mut s, json!({ "cmd": "param.get", "node": r, "param": "shapes" }))["result"]["at"].clone();
    assert_eq!(got[0]["points"][1], json!([90.0, 10.0, -5.0, 0.0, 5.0, 0.0]));
    assert_eq!(got[0]["feather_type"], json!("linear"));
    assert_eq!(got[0]["opacity"], json!(1.0));
    let bad = fails(
        &mut s,
        json!({ "cmd": "param.set", "node": r, "param": "shapes", "value": [{ "points": [[1, 1]] }] }),
        "invalid_value",
    );
    assert!(bad["error"]["message"].as_str().unwrap().contains("at least 2 points"), "{bad}");
    ok(&mut s, json!({ "cmd": "session.save_as", "path": path }));
    let (mut s, _) = Session::open(registry(), &path).unwrap();
    let back = ok(&mut s, json!({ "cmd": "param.get", "node": r, "param": "shapes" }))["result"]["at"].clone();
    assert_eq!(back, got);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn graph_describe_and_node_get() {
    let mut s = session();
    let r = add(&mut s, "test.read@1");
    let g = add(&mut s, "test.grade@1");
    ok(&mut s, json!({ "cmd": "node.connect", "node": g, "input": "in", "source": r }));
    let d = ok(&mut s, json!({ "cmd": "graph.describe" }));
    let nodes = d["result"]["nodes"].as_array().unwrap();
    let grade = nodes.iter().find(|n| n["id"] == json!(g)).unwrap();
    assert_eq!(grade["inputs"]["in"]["name"], json!("Read1"));
    let n = ok(&mut s, json!({ "cmd": "node.get", "node": g }));
    assert_eq!(n["result"]["ports"]["inputs"][0]["name"], json!("in"));
    let t = ok(&mut s, json!({ "cmd": "node.types" }));
    assert!(t["result"]["types"].as_array().unwrap().iter().any(|t| t["type"] == json!("test.grade@1")));
}

#[test]
fn the_schema_covers_every_request() {
    let s = schema();
    let requests = s["requests"].as_object().unwrap();
    assert_eq!(requests.len(), CATALOG.len());
    for e in CATALOG {
        let r = &requests[e.name];
        assert!(r["description"].is_string(), "{}", e.name);
        assert!(r.get("type").is_some() || r.get("properties").is_some(), "{} has no shape: {r}", e.name);
    }
    assert!(requests["param.set"]["properties"]["value"].is_object());
}

// One test per error code, in the order of the API's table.

#[test]
fn error_unknown_node() {
    let mut s = session();
    fails(&mut s, json!({ "cmd": "node.rename", "node": "n_000001", "name": "X" }), "unknown_node");
}

#[test]
fn error_unknown_param() {
    let mut s = session();
    let g = add(&mut s, "test.grade@1");
    fails(&mut s, json!({ "cmd": "param.set", "node": g, "param": "nope", "value": 1.0 }), "unknown_param");
}

#[test]
fn error_unknown_type() {
    let mut s = session();
    fails(&mut s, json!({ "cmd": "node.add", "type": "test.nope@1" }), "unknown_type");
}

#[test]
fn error_port_type_mismatch() {
    let mut s = session();
    let k = add(&mut s, "test.keyer@1");
    let g = add(&mut s, "test.grade@1");
    let out = fails(
        &mut s,
        json!({ "cmd": "node.connect", "node": g, "input": "in", "source": k, "port": "matte" }),
        "port_type_mismatch",
    );
    assert!(out["error"]["path"].as_str().unwrap().ends_with("/inputs/in"), "{out}");
}

#[test]
fn a_node_added_with_feeds_goes_into_the_wire() {
    let mut s = session();
    let (a, k) = (add(&mut s, "test.grade@1"), add(&mut s, "test.keyer@1"));
    ok(&mut s, json!({ "cmd": "node.connect", "node": k, "input": "in", "source": a }));
    let rev = s.rev();
    let out = ok(
        &mut s,
        json!({ "cmd": "node.add", "type": "test.grade@1", "inputs": { "in": { "node": a } },
                "feeds": [{ "node": k, "input": "in" }] }),
    );
    let mid = out["result"]["id"].as_str().unwrap().to_string();
    let source = |s: &Session, node: &str, input: &str| {
        let id = serde_json::from_value(json!(node)).unwrap();
        s.comp().node(id).unwrap().inputs.get(input).cloned().flatten().map(|x| x.node.to_string())
    };
    assert_eq!(source(&s, &k, "in"), Some(mid.clone()));
    assert_eq!(source(&s, &mid, "in"), Some(a.clone()));
    assert_eq!(s.rev(), rev + 1, "one step");
    // A feed that would make a loop refuses the whole add.
    fails(
        &mut s,
        json!({ "cmd": "node.add", "type": "test.grade@1", "inputs": { "in": { "node": k } },
                          "feeds": [{ "node": a, "input": "in" }] }),
        "cycle",
    );
    assert_eq!(s.rev(), rev + 1);
}

#[test]
fn swap_inputs_swaps_the_first_two_in_one_step() {
    let mut s = session();
    let (a, b, k) = (add(&mut s, "test.grade@1"), add(&mut s, "test.grade@1"), add(&mut s, "test.keyer@1"));
    ok(&mut s, json!({ "cmd": "node.connect", "node": k, "input": "in", "source": a }));
    ok(&mut s, json!({ "cmd": "node.connect", "node": k, "input": "clean_plate", "source": b }));
    let inputs = |s: &Session| {
        let id = serde_json::from_value(json!(k)).unwrap();
        let n = s.comp().node(id).unwrap();
        let src = |i: &str| n.inputs.get(i).cloned().flatten().map(|x| x.node.to_string());
        (src("in"), src("clean_plate"))
    };
    let rev = s.rev();
    ok(&mut s, json!({ "cmd": "node.swap_inputs", "nodes": [k] }));
    assert_eq!(inputs(&s), (Some(b.clone()), Some(a.clone())));
    assert_eq!(s.rev(), rev + 1, "one step");
    ok(&mut s, json!({ "cmd": "undo" }));
    assert_eq!(inputs(&s), (Some(a.clone()), Some(b.clone())));
    // An empty input swaps too: the connection moves to the other side.
    ok(&mut s, json!({ "cmd": "node.disconnect", "node": k, "input": "clean_plate" }));
    ok(&mut s, json!({ "cmd": "node.swap_inputs", "nodes": [k], "inputs": ["clean_plate", "in"] }));
    assert_eq!(inputs(&s), (None, Some(a.clone())));
    // A node with no inputs has nothing to swap; the comp is left alone.
    let r = add(&mut s, "test.read@1");
    let rev = s.rev();
    fails(&mut s, json!({ "cmd": "node.swap_inputs", "nodes": [k, r] }), "invalid_value");
    assert_eq!(s.rev(), rev);
    assert_eq!(inputs(&s), (None, Some(a)));
}

#[test]
fn error_cycle() {
    let mut s = session();
    let a = add(&mut s, "test.grade@1");
    let b = add(&mut s, "test.grade@1");
    ok(&mut s, json!({ "cmd": "node.connect", "node": b, "input": "in", "source": a }));
    fails(&mut s, json!({ "cmd": "node.connect", "node": a, "input": "in", "source": b }), "cycle");
    // Refused whole: the comp is as it was.
    assert_eq!(s.rev(), 3);
}

#[test]
fn error_invalid_value() {
    let mut s = session();
    let g = add(&mut s, "test.grade@1");
    fails(&mut s, json!({ "cmd": "param.set", "node": g, "param": "gamma", "value": -1.0 }), "invalid_value");
    fails(&mut s, json!({ "cmd": "node.explode" }), "invalid_value");
    fails(&mut s, json!({ "cmd": "node.add" }), "invalid_value");
    fails(&mut s, json!({ "cmd": "node.add", "type": "test.grade@1", "colour": 1 }), "invalid_value");
}

#[test]
fn error_expr_parse_says_which_character() {
    let mut s = session();
    let g = add(&mut s, "test.grade@1");
    let set = |expr: &str| json!({ "cmd": "param.set_expr", "node": g, "param": "gamma", "expr": expr });
    let out = fails(&mut s, set("frame / (10"), "expr_parse");
    assert_eq!(out["error"]["path"], json!(format!("/graph/nodes/{g}/params/gamma/expr/9")));
    fails(&mut s, set("Nobody.gamma"), "unknown_node");
    fails(&mut s, set("self.nothing"), "unknown_param");
    fails(&mut s, set("self.gamma + 1"), "cycle");
    fails(&mut s, set("[1, 2]"), "invalid_value");
    assert_eq!(gamma(&mut s, &g), json!(1.0), "a refused expression changes nothing");
}

#[test]
fn an_expression_is_set_baked_keyed_and_undone() {
    let mut s = session();
    let a = add(&mut s, "test.grade@1");
    let b = add(&mut s, "test.grade@1");
    let get = |s: &mut Session, frame: f64| {
        ok(s, json!({ "cmd": "param.get", "node": b, "param": "gamma", "frame": frame }))["result"].clone()
    };
    ok(&mut s, json!({ "cmd": "param.set", "node": a, "param": "gamma", "value": 2.0 }));
    ok(&mut s, json!({ "cmd": "param.set_expr", "node": b, "param": "gamma", "expr": "Grade1.gamma * frame / 10" }));
    let got = get(&mut s, 20.0);
    assert_eq!((&got["value"], &got["at"]), (&json!({"expr": "Grade1.gamma * frame / 10"}), &json!(4.0)));

    // Renaming rewrites it in the same undo step.
    ok(&mut s, json!({ "cmd": "node.rename", "node": a, "name": "Warm" }));
    assert_eq!(get(&mut s, 20.0)["value"], json!({"expr": "Warm.gamma * frame / 10"}));
    ok(&mut s, json!({ "cmd": "undo" }));
    assert_eq!(get(&mut s, 20.0)["value"], json!({"expr": "Grade1.gamma * frame / 10"}));

    // Removing what it reads warns; the value is null and says why.
    let out = ok(&mut s, json!({ "cmd": "node.remove", "nodes": [a] }));
    assert!(out["warnings"].to_string().contains("Grade2.gamma"), "{out:#}");
    let got = get(&mut s, 20.0);
    assert!(got["at"].is_null() && got["errors"].to_string().contains("Grade1"), "{got:#}");
    ok(&mut s, json!({ "cmd": "undo" }));

    ok(&mut s, json!({ "cmd": "param.remove_animation", "node": b, "param": "gamma", "frame": 30 }));
    assert_eq!(get(&mut s, 1.0)["value"], json!({"const": 6.0}));
}

#[test]
fn error_name_taken() {
    let mut s = session();
    add(&mut s, "test.grade@1");
    let b = add(&mut s, "test.grade@1");
    fails(&mut s, json!({ "cmd": "node.rename", "node": b, "name": "Grade1" }), "name_taken");
}

#[test]
fn error_stale_rev() {
    let mut s = session();
    let g = add(&mut s, "test.grade@1");
    ok(&mut s, json!({ "cmd": "param.set", "node": g, "param": "gamma", "value": 2.0, "base_rev": 1 }));
    fails(&mut s, json!({ "cmd": "param.set", "node": g, "param": "gamma", "value": 3.0, "base_rev": 1 }), "stale_rev");
}

#[test]
fn error_changeset_conflict() {
    let mut s = session();
    let g = add(&mut s, "test.grade@1");
    let cs = ok(&mut s, json!({ "cmd": "changeset.begin", "label": "Agent" }))["result"]["changeset"].clone();
    ok(&mut s, json!({ "cmd": "param.set", "node": g, "param": "gamma", "value": 2.0, "changeset": cs }));
    ok(&mut s, json!({ "cmd": "param.set", "node": g, "param": "gamma", "value": 0.5 }));
    let out = fails(&mut s, json!({ "cmd": "changeset.accept", "changeset": cs }), "changeset_conflict");
    assert!(out["error"]["message"].as_str().unwrap().contains("/params/gamma"), "{out}");
    assert_eq!(gamma(&mut s, &g), json!(0.5));
}

#[test]
fn error_not_animatable() {
    let mut s = session();
    let r = add(&mut s, "test.read@1");
    fails(
        &mut s,
        json!({ "cmd": "key.set", "node": r, "param": "first", "frame": 1001, "value": 1 }),
        "not_animatable",
    );
}

#[test]
fn error_unknown_id() {
    let mut s = session();
    fails(&mut s, json!({ "cmd": "key.remove", "keys": ["k_000001"] }), "unknown_id");
    fails(&mut s, json!({ "cmd": "changeset.reject", "changeset": "cs_0009" }), "unknown_id");
}

#[test]
fn error_no_transaction() {
    let mut s = session();
    fails(&mut s, json!({ "cmd": "txn.commit" }), "no_transaction");
    fails(&mut s, json!({ "cmd": "txn.abort" }), "no_transaction");
}

#[test]
fn error_io_error() {
    let mut s = session();
    fails(&mut s, json!({ "cmd": "session.open", "path": "Z:/no/such/folder/a.comp" }), "io_error");
}

/// An MCP client's call that writes outside the comp, refused until the
/// artist allows it; the same call from the CLI goes through.
#[test]
fn error_not_allowed() {
    let mut s = session();
    let path = std::env::temp_dir().join(format!("protostar-not-allowed-{}.comp", std::process::id()));
    let save = json!({ "cmd": "session.save_as", "path": path.to_string_lossy().replace('\\', "/") });
    let out = s.handle(save.clone(), "mcp:agent");
    assert_eq!(out["error"]["code"], json!("not_allowed"), "{out}");
    s.allow_writes = Some(true);
    assert_eq!(s.handle(save, "mcp:agent")["ok"], json!(true));
    std::fs::remove_file(&path).ok();
}

#[test]
fn every_error_code_has_a_test() {
    let src = include_str!("session.rs");
    for code in ErrorCode::ALL {
        let name = format!("fn error_{}", code.as_str());
        assert!(src.contains(&name), "no test named error_{}*", code.as_str());
    }
}

#[test]
fn every_command_runs_and_undoes() {
    let mut s = session();
    let first = s.comp().document();
    ok(&mut s, json!({ "cmd": "comp.set_settings", "fps": [25, 1], "frames": { "first": 1001, "last": 1100 } }));
    ok(&mut s, json!({ "cmd": "comp.set_variable", "name": "SHOT", "value": "sh010" }));
    let r = add(&mut s, "test.read@1");
    let g = ok(
        &mut s,
        json!({
            "cmd": "node.add", "type": "test.grade@1", "name": "Warm",
            "params": { "gamma": 1.2 }, "inputs": { "in": { "node": r } }, "pos": [0, 100],
        }),
    )["result"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let k = add(&mut s, "test.keyer@1");
    ok(&mut s, json!({ "cmd": "node.connect", "node": k, "input": "in", "source": g }));
    ok(&mut s, json!({ "cmd": "node.disconnect", "node": k, "input": "in" }));
    ok(&mut s, json!({ "cmd": "node.move", "nodes": [k], "delta": [10, 10] }));
    ok(&mut s, json!({ "cmd": "node.set_disabled", "nodes": [k], "disabled": true }));
    ok(&mut s, json!({ "cmd": "node.set_time", "node": k, "in": 1001, "out": 1050, "offset": 2 }));
    ok(&mut s, json!({ "cmd": "param.animate", "node": g, "param": "gamma", "frame": 1001 }));
    let key = ok(&mut s, json!({ "cmd": "key.set", "node": g, "param": "gamma", "frame": 1050, "value": 2.0 }))["result"]
        ["key"]
        .clone();
    assert!(key.is_string(), "key.set gave no key id");
    ok(&mut s, json!({ "cmd": "param.set", "node": g, "param": "gamma", "value": 1.5, "frame": 1020 }));
    ok(&mut s, json!({ "cmd": "key.move", "keys": [key], "delta": 5 }));
    ok(&mut s, json!({ "cmd": "key.scale", "keys": [key], "pivot": 1001, "factor": 0.5 }));
    ok(&mut s, json!({ "cmd": "key.set_interp", "keys": [key], "in": "linear", "out": "linear" }));
    ok(&mut s, json!({ "cmd": "key.remove", "keys": [key] }));
    ok(&mut s, json!({ "cmd": "param.remove_animation", "node": g, "param": "gamma", "frame": 1001 }));
    ok(&mut s, json!({ "cmd": "param.split_dimensions", "node": g, "param": "gain", "split": true }));
    ok(&mut s, json!({ "cmd": "param.split_dimensions", "node": g, "param": "gain", "split": false }));
    let copies = ok(&mut s, json!({ "cmd": "node.duplicate", "nodes": [g] }));
    let copy = copies["result"]["copies"][&g].as_str().unwrap().to_string();
    ok(&mut s, json!({ "cmd": "node.remove", "nodes": [copy], "bridge": true }));
    ok(&mut s, json!({ "cmd": "node.rename", "node": k, "name": "Key" }));
    let grp = ok(&mut s, json!({ "cmd": "group.create", "nodes": [g], "name": "Look" }))["result"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    ok(
        &mut s,
        json!({ "cmd": "group.add_knob", "group": grp, "name": "warmth",
        "targets": [{ "node": g, "param": "gamma" }] }),
    );
    ok(&mut s, json!({ "cmd": "group.ungroup", "group": grp }));
    let b = ok(&mut s, json!({ "cmd": "backdrop.add", "label": "Key", "rect": [0, 0, 400, 300], "colour": "#334455" }))
        ["result"]["id"]
        .clone();
    ok(&mut s, json!({ "cmd": "backdrop.set", "backdrop": b, "label": "Keying" }));
    ok(&mut s, json!({ "cmd": "backdrop.remove", "backdrop": b }));
    ok(&mut s, json!({ "cmd": "viewer.set_slot", "slot": "1", "node": g }));
    ok(&mut s, json!({ "cmd": "viewer.set_wipe", "a": "1", "b": "2", "on": true }));
    ok(&mut s, json!({ "cmd": "viewer.set_update", "mode": "manual" }));
    ok(&mut s, json!({ "cmd": "viewer.update" }));

    // Undo every entry: the comp is as it began.
    while s.handle(json!({ "cmd": "undo" }), "cli")["ok"] == json!(true) {}
    assert_eq!(s.comp().document(), first);
}

#[test]
fn error_render_error() {
    let mut s = Session::with_seed(protostar_nodes::standard().0, 7);
    let g = add(&mut s, "protostar.grade@1");
    let out = fails(&mut s, json!({ "cmd": "frame.sample", "node": g, "points": [[0, 0]] }), "render_error");
    assert!(out["error"]["message"].as_str().unwrap().contains("Grade1"), "{out}");
}
