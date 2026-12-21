// SPDX-License-Identifier: MIT OR Apache-2.0
//! `docs/expressions.md` tells the truth: every example in it is worked out
//! in the comp it describes, every message is the one given, and every
//! function and name is there.

use protostar_commands::Session;
use protostar_graph::expr::FUNCTIONS;
use protostar_graph::links::VARIABLES;
use serde_json::{Value as Json, json};

const DOC: &str = include_str!("../../../docs/expressions.md");

fn ok(s: &mut Session, req: Json) -> Json {
    let v = s.handle(req.clone(), "test");
    assert_eq!(v["ok"], json!(true), "{req} gave {v:#}");
    v["result"].clone()
}

fn add(s: &mut Session, ty: &str, name: &str, graph: &Json, params: Json) -> Json {
    let mut req = json!({"cmd": "node.add", "type": format!("protostar.{ty}@1"), "name": name, "params": params});
    if !graph.is_null() {
        req["graph"] = graph.clone();
    }
    ok(s, req)["id"].clone()
}

/// The comp the page describes, and the nodes that hold the examples: a
/// Transform, a Grade and a Merge at the top, then the same in the group.
fn comp() -> (Session, [[Json; 3]; 2]) {
    let (reg, _) = protostar_nodes::standard();
    let mut s = Session::with_seed(reg, 12);
    s.journal = false;
    let top = Json::Null;
    ok(
        &mut s,
        json!({"cmd": "comp.set_settings", "format": {"width": 1920, "height": 1080, "aspect": 1.0},
        "fps": [24, 1], "frames": {"first": 1001, "last": 1100}}),
    );
    add(&mut s, "grade", "Grade1", &top, json!({"gain": [1.2, 1.0, 0.8, 1.0], "mix": 0.5}));
    let shift = add(&mut s, "transform", "Move1", &top, json!({"translate": [100.0, 50.0]}));
    for (frame, value) in [(1001, 0.0), (1025, 24.0)] {
        ok(&mut s, json!({"cmd": "key.set", "node": shift, "param": "rotate", "frame": frame, "value": value}));
    }
    add(&mut s, "merge", "Merge1", &top, json!({"operation": "over"}));
    let g = add(&mut s, "group", "Group1", &top, json!({}));
    let blur = add(&mut s, "edge-blur", "Blur1", &g, json!({"size": [4.0, 4.0]}));
    ok(
        &mut s,
        json!({"cmd": "group.add_knob", "group": g, "name": "softness", "targets": [{"node": blur, "param": "size"}]}),
    );
    let holders = [top, g]
        .map(|at| ["transform", "grade", "merge"].map(|ty| add(&mut s, ty, &format!("Holder_{ty}"), &at, json!({}))));
    (s, holders)
}

/// The cells of a table's row.
fn cells(line: &str) -> Vec<String> {
    let line = line.replace("\\|", "\u{1}");
    line.trim_matches('|').split('|').map(|c| c.trim().replace('\u{1}', "|")).collect()
}

/// The text of a cell that is nothing but code.
fn code(cell: &str) -> Option<&str> {
    cell.strip_prefix('`')?.strip_suffix('`').filter(|c| !c.contains('`'))
}

/// Each row of the tables whose header has `column`, with its header.
fn rows(column: &str) -> Vec<(Vec<String>, Vec<String>)> {
    let mut out = Vec::new();
    let mut header: Option<Vec<String>> = None;
    for line in DOC.lines() {
        if !line.starts_with('|') {
            header = None;
        } else if let Some(h) = &header {
            if h.iter().any(|c| c == column) && !line.starts_with("|---") {
                out.push((h.clone(), cells(line)));
            }
        } else {
            header = Some(cells(line));
        }
    }
    out
}

#[test]
fn every_example_gives_what_the_page_says() {
    let (mut s, holders) = comp();
    let mut wrong = Vec::new();
    let mut count = 0;
    for (result, input) in [("Gives", 0), ("Gives here", 0), ("At 1013", 1)] {
        for (header, row) in rows(result) {
            let text = code(&row[input]).unwrap_or_else(|| panic!("{row:?} has no expression"));
            let says = &row[header.iter().position(|h| h == result).unwrap()];
            let want: Vec<f64> = says.split(", ").filter_map(|n| n.parse().ok()).collect();
            let inside = text.contains("parent.") || text.starts_with("Blur1.");
            let [shift, grade, _] = &holders[usize::from(inside)];
            let (node, param) = match want.len() {
                2 => (shift, "translate"),
                4 => (grade, "gain"),
                _ => (shift, "rotate"),
            };
            let set = s.handle(json!({"cmd": "param.set_expr", "node": node, "param": param, "expr": text}), "test");
            let at = ok(&mut s, json!({"cmd": "param.get", "node": node, "param": param, "frame": 1013}))["at"].clone();
            let got: Vec<f64> = match &at {
                Json::Array(a) => a.iter().filter_map(Json::as_f64).collect(),
                v => v.as_f64().into_iter().collect(),
            };
            let same = got.len() == want.len() && got.iter().zip(&want).all(|(a, b)| (a - b).abs() < 6e-5);
            if set["ok"] != json!(true) || !same {
                wrong.push(format!("{text}: the page says {says}, and it gives {at} {}", set["error"]["message"]));
            }
            count += 1;
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(count > 80, "only {count} examples were found");
}

#[test]
fn every_message_is_the_one_given() {
    let (mut s, holders) = comp();
    let rows = rows("Message");
    assert!(rows.len() > 10);
    for (_, row) in rows {
        let text = code(&row[0]).unwrap();
        let req = json!({"cmd": "param.set_expr", "node": holders[0][0], "param": "rotate", "expr": text});
        let out = s.handle(req, "test");
        assert_eq!(out["ok"], json!(false), "{text} was taken");
        let message = out["error"]["message"].as_str().unwrap();
        assert!(message.contains(&row[1]), "{text}: the page says {:?}, and it says {message:?}", row[1]);
    }
}

#[test]
fn nothing_in_the_language_is_left_out() {
    let examples: String = ["Gives", "At 1013"].iter().flat_map(|c| rows(c)).map(|(_, r)| r.join(" ")).collect();
    for (name, _, _, _) in FUNCTIONS {
        assert!(examples.contains(&format!("{name}(")), "{name} has no example");
    }
    let names: Vec<String> = rows("Gives here").into_iter().map(|(_, r)| r[0].replace('`', "")).collect();
    assert_eq!(names, VARIABLES.map(|v| v.0));
}

/// What the page says a parameter does with a result.
#[test]
fn results_fit_their_parameters() {
    let (mut s, holders) = comp();
    let [shift, grade, merge] = &holders[0];
    // What can't be keyed takes no expression.
    let req = json!({"cmd": "param.set_expr", "node": merge, "param": "operation", "expr": "Merge1.operation"});
    assert_eq!(s.handle(req, "test")["error"]["code"], json!("not_animatable"));
    for (node, param, text, want) in [
        (shift, "translate", "3", json!([3.0, 3.0])),
        (grade, "gain", "[1, 2, 3]", json!([1.0, 2.0, 3.0, 1.0])),
        (grade, "mix", "1.4", json!(1.0)),
    ] {
        ok(&mut s, json!({"cmd": "param.set_expr", "node": node, "param": param, "expr": text}));
        let got = ok(&mut s, json!({"cmd": "param.get", "node": node, "param": param, "frame": 1013}));
        assert_eq!(got["at"], want, "{param} = {text}");
    }
    let one = s.handle(json!({"cmd": "param.set_expr", "node": grade, "param": "gain", "expr": "2"}), "test");
    assert_eq!(one["error"]["code"], json!("invalid_value"), "{one:#}");
}
