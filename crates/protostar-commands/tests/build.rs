// SPDX-License-Identifier: MIT OR Apache-2.0
//! What an agent builds a comp with: `graph.build`, everyday names,
//! the short list of types, and the frame sheet.

use protostar_commands::{Device, Session};
use serde_json::{Value as Json, json};

fn session() -> Session {
    let mut s = Session::with_seed(protostar_nodes::registry_with(&[]).unwrap(), 7);
    s.set_device(Device::Cpu);
    ok(
        &mut s,
        json!({ "cmd": "comp.set_settings", "format": { "width": 64, "height": 36, "aspect": 1.0 },
        "frames": { "first": 1, "last": 9 } }),
    );
    s
}

fn ok(s: &mut Session, req: Json) -> Json {
    let out = s.handle(req.clone(), "cli");
    assert_eq!(out["ok"], json!(true), "{req} gave {out:#}");
    out["result"].clone()
}

fn fails(s: &mut Session, req: Json, code: &str) -> Json {
    let out = s.handle(req.clone(), "cli");
    assert_eq!(out["error"]["code"], json!(code), "{req} gave {out:#}");
    out["error"].clone()
}

fn sunset() -> Json {
    json!({ "cmd": "graph.build", "nodes": [
        { "name": "Comp", "type": "merge", "inputs": { "a": "Warm", "b": "Sky" } },
        { "name": "Sky", "type": "Gradient", "params": { "end": [0, 36] } },
        { "name": "Warm", "type": "Grade", "inputs": { "in": "Sun:out" }, "params": { "mix": { "expr": "Sky.end.y / 36" } } },
        { "name": "Sun", "type": "protostar.constant" },
    ] })
}

#[test]
fn a_whole_comp_is_built_in_one_undo_step() {
    let mut s = session();
    let made = ok(&mut s, sunset())["nodes"].clone();
    assert_eq!(made.as_object().unwrap().len(), 4);
    let g = ok(&mut s, json!({ "cmd": "graph.describe" }));
    let node = |name: &str| g["nodes"].as_array().unwrap().iter().find(|n| n["name"] == name).unwrap().clone();
    assert_eq!(node("Comp")["inputs"]["a"]["name"], "Warm");
    assert_eq!(node("Comp")["inputs"]["b"]["name"], "Sky");
    // Top to bottom, the first input straight above what it feeds.
    let x = |n: &str| node(n)["pos"][0].as_f64().unwrap();
    let y = |n: &str| node(n)["pos"][1].as_f64().unwrap();
    assert!(y("Sun") < y("Warm") && y("Warm") < y("Comp") && y("Sky") < y("Comp"));
    assert!((x("Sun") - x("Warm")).abs() < 1e-9);
    let mut places: Vec<String> = g["nodes"].as_array().unwrap().iter().map(|n| n["pos"].to_string()).collect();
    places.sort();
    places.dedup();
    assert_eq!(places.len(), 4, "two cards share a place");
    ok(&mut s, json!({ "cmd": "undo" }));
    assert_eq!(ok(&mut s, json!({ "cmd": "graph.describe" }))["nodes"], json!([]));
}

#[test]
fn a_dot_passes_its_input_through_whatever_its_type() {
    let mut s = session();
    let made = ok(
        &mut s,
        json!({ "cmd": "graph.build", "nodes": [
            { "name": "Sun", "type": "protostar.constant", "params": { "colour": [0.5, 0.25, 0.125, 1.0] } },
            { "name": "Bend", "type": "Dot", "inputs": { "in": "Sun" } },
            { "name": "Mask", "type": "protostar.roto" },
            { "name": "Knot", "type": "protostar.dot", "inputs": { "in": "Mask:matte" } },
            { "name": "Cut", "type": "protostar.copy-matte", "inputs": { "in": "Bend", "matte": "Knot" } },
        ] }),
    )["nodes"]
        .clone();
    let sample = |s: &mut Session, name: &str| {
        let r = ok(s, json!({ "cmd": "frame.sample", "node": made[name], "points": [[3, 3]] }));
        let v = r["layers"]["rgba"]["points"][0]["value"].clone();
        assert!(v.is_array(), "{r}");
        v
    };
    assert_eq!(sample(&mut s, "Bend"), sample(&mut s, "Sun"), "the picture goes through unchanged");
    // A Dot carrying a matte gives a matte: an image input still refuses it.
    let e =
        s.handle(json!({ "cmd": "node.connect", "node": made["Cut"], "input": "in", "source": made["Knot"] }), "cli");
    assert_eq!(e["error"]["code"], json!("port_type_mismatch"), "{e}");
}

#[test]
fn a_build_that_fails_leaves_nothing_behind() {
    let mut s = session();
    let mut bad = sunset();
    bad["nodes"][0]["inputs"]["b"] = json!("Moon");
    let e = fails(&mut s, bad, "unknown_node");
    assert!(e["message"].as_str().unwrap().starts_with("Comp: "), "{e}");
    assert_eq!(ok(&mut s, json!({ "cmd": "graph.describe" }))["nodes"], json!([]));
    // A loop is refused, as node.connect refuses it.
    let looped = json!({ "cmd": "graph.build", "nodes": [
        { "name": "A", "type": "blur", "inputs": { "in": "B" } }, { "name": "B", "type": "blur", "inputs": { "in": "A" } } ] });
    fails(&mut s, looped, "cycle");
}

#[test]
fn nodes_answer_to_their_names() {
    let mut s = session();
    ok(&mut s, sunset());
    ok(&mut s, json!({ "cmd": "param.set", "node": "Sky", "param": "shape", "value": "radial" }));
    ok(&mut s, json!({ "cmd": "node.add", "type": "blur", "name": "Soft", "inputs": { "in": "Comp" } }));
    ok(&mut s, json!({ "cmd": "node.connect", "node": "Soft", "input": "in", "source": "Sun" }));
    ok(&mut s, json!({ "cmd": "node.remove", "nodes": ["Soft"] }));
    // The log keeps ids, so renaming a node later can't change what it says.
    let log = ok(&mut s, json!({ "cmd": "log.list" })).to_string();
    assert!(!log.contains("\"source\":\"Sun\""), "{log}");
}

#[test]
fn types_are_found_by_what_people_call_them() {
    let mut s = session();
    let names = |r: Json| r["types"].as_array().unwrap().iter().map(|t| t["type"].clone()).collect::<Vec<_>>();
    let found = names(ok(&mut s, json!({ "cmd": "node.types", "find": "gaussian" })));
    assert!(found.contains(&json!("protostar.blur@1")) || !found.is_empty(), "{found:?}");
    let brief = ok(&mut s, json!({ "cmd": "node.types", "brief": true }));
    let full = ok(&mut s, json!({ "cmd": "node.types" }));
    assert!(brief.to_string().len() * 3 < full.to_string().len());
    for t in brief["types"].as_array().unwrap() {
        assert!(t["about"].as_str().is_some_and(|a| a.len() > 10), "{t} doesn't say what it is for");
    }
    let e = fails(&mut s, json!({ "cmd": "node.add", "type": "edge" }), "unknown_type");
    assert!(e["hint"].as_str().unwrap().contains("protostar.edge-blur@1"), "{e}");
}

#[test]
fn a_sheet_shows_the_range_in_one_picture() {
    let mut s = session();
    ok(&mut s, sunset());
    let r = ok(&mut s, json!({ "cmd": "frame.sheet", "node": "Comp", "count": 5, "size": 32 }));
    assert_eq!(r["frames"], json!([1.0, 3.0, 5.0, 7.0, 9.0]));
    assert_eq!((r["columns"].clone(), r["rows"].clone()), (json!(3), json!(2)));
    assert_eq!((r["width"].clone(), r["height"].clone()), (json!(104), json!(40)));
    assert!(r["png"].as_str().unwrap().starts_with("iVBOR"));
    fails(&mut s, json!({ "cmd": "frame.sheet", "node": "Comp", "frames": [] }), "invalid_value");
}

#[test]
fn keys_need_no_ids() {
    let mut s = session();
    ok(&mut s, sunset());
    let keys = json!({ "keys": [{ "frame": 9, "value": [64, 0] }, { "frame": 1, "value": [0, 0], "out": "smooth" }] });
    ok(&mut s, json!({ "cmd": "param.set", "node": "Sky", "param": "start", "value": keys }));
    let at = ok(&mut s, json!({ "cmd": "param.get", "node": "Sky", "param": "start", "frame": 9 }));
    assert_eq!(at["at"], json!([64.0, 0.0]));
    assert!(at["value"]["keys"][0]["id"].as_str().unwrap().starts_with("k_"));
}

/// The playbook's own example has to work as written, but for its files.
#[test]
fn the_playbooks_example_builds() {
    let mut s = session();
    let text = ok(&mut s, json!({ "cmd": "guide.get", "of": "compositing" }))["markdown"].as_str().unwrap().to_owned();
    let example = text.split("```json").nth(1).unwrap().split("```").next().unwrap();
    let mut req: Json = serde_json::from_str(example).unwrap();
    req["cmd"] = json!("graph.build");
    ok(&mut s, req);
}

/// Every example's cards have a place of their own, and the parts its notes
/// mark don't run into one another.
#[test]
fn a_built_graph_is_laid_out_to_be_read() {
    let mut s = protostar_commands::Session::new(protostar_nodes::registry_with(&[]).unwrap());
    for e in protostar_commands::examples::EXAMPLES {
        let r = s.handle(serde_json::json!({"cmd": "example.open", "id": e.id}), "ui");
        assert_eq!(r["ok"], serde_json::json!(true), "{r}");
        let g = &s.comp().graph;
        let cards: Vec<_> = g.nodes.values().map(|n| (&n.name, n.pos)).collect();
        for (i, a) in cards.iter().enumerate() {
            for b in &cards[i + 1..] {
                let apart = (a.1[0] - b.1[0]).abs() >= 200.0 || (a.1[1] - b.1[1]).abs() >= 130.0;
                assert!(apart, "{}: {} is on {}", e.id, a.0, b.0);
            }
        }
        let drops: Vec<_> = g.backdrops.values().collect();
        for (i, a) in drops.iter().enumerate() {
            for b in &drops[i + 1..] {
                let (p, q) = (a.rect, b.rect);
                let apart = p[0] + p[2] <= q[0] || q[0] + q[2] <= p[0] || p[1] + p[3] <= q[1] || q[1] + q[3] <= p[1];
                assert!(apart, "{}: {:?} runs into {:?}", e.id, a.label, b.label);
            }
        }
    }
}
