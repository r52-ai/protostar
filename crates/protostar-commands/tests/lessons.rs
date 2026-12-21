// SPDX-License-Identifier: MIT OR Apache-2.0
//! The lessons (ADR 0060): each opens, can't be passed without doing it,
//! is passed by its own solution, and names only what is there.

use protostar_commands::lessons::LESSONS;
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
fn every_lesson_is_failed_at_first_and_passed_by_its_solution() {
    let mut s = session();
    let listed = ok(&mut s, json!({"cmd": "lesson.list"}));
    assert_eq!(listed.as_array().unwrap().len(), LESSONS.len());
    let mut before: Vec<&str> = Vec::new();
    let mut wrong = Vec::new();
    for l in LESSONS {
        let p = l.plan().unwrap();
        assert!(p.after.iter().all(|a| before.contains(&a.as_str())), "{} comes after {:?}", l.id, p.after);
        before.push(l.id);
        let info = ok(&mut s, json!({"cmd": "lesson.open", "id": l.id}));
        assert_eq!((&info["unsaved"], &info["lesson"]["task"]), (&json!(false), &json!(p.task)));
        let start = ok(&mut s, json!({"cmd": "lesson.check", "id": l.id}));
        for r in &p.solution {
            ok(&mut s, r.clone());
        }
        let end = ok(&mut s, json!({"cmd": "lesson.check", "id": l.id}));
        println!("{}\n  start {start}\n  end   {end}", l.id);
        if start["done"] != json!(false) || end["done"] != json!(!p.checks.is_empty()) {
            wrong.push(l.id);
        }
        // Each request of the solution matters to some check.
        for (i, skipped) in p.solution.iter().enumerate().filter(|_| p.solution.len() > 1) {
            ok(&mut s, json!({"cmd": "lesson.open", "id": l.id}));
            for (_, r) in p.solution.iter().enumerate().filter(|(j, _)| *j != i) {
                s.handle(r.clone(), "ui");
            }
            let r = ok(&mut s, json!({"cmd": "lesson.check", "id": l.id}));
            if r["done"] == json!(true) {
                println!("  passes without {skipped}");
                wrong.push(l.id);
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// Every `](target)` of a text, and whether it is a picture.
fn links(text: &str) -> Vec<(bool, &str)> {
    let mut out = Vec::new();
    for (at, _) in text.match_indices("](") {
        let target = text[at + 2..].split(')').next().unwrap();
        let open = text[..at].rfind('[').unwrap();
        out.push((text[..open].ends_with('!'), target));
    }
    out
}

/// The anchors a text can be linked at: its `{#name}`s, and its headings as
/// GitHub names them.
fn anchors(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for h in text.lines().filter(|l| l.starts_with('#')) {
        let h = h.trim_start_matches('#').trim();
        match h.split_once(" {#") {
            Some((_, a)) => out.push(a.trim_end_matches('}').to_owned()),
            None => out.push(h.to_lowercase().replace(' ', "-")),
        }
    }
    out
}

#[test]
fn every_text_names_only_what_is_there() {
    let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let registry = protostar_nodes::registry_with(&[]).unwrap();
    let types: Vec<String> = registry.latest_all().map(|m| m.label.clone()).collect();
    let mut wrong = Vec::new();
    for l in LESSONS {
        let p = l.plan().unwrap();
        let mut say = |what: String| wrong.push(format!("{}: {what}", l.id));
        let folder = root.join("lessons").join(l.id);
        let text = l.markdown;
        if !text.starts_with(&format!("# {}\n", p.comp.label)) {
            say(format!("its title isn't {}", p.comp.label));
        }
        let mut at = 0;
        for part in ["{#ideas}", "{#try}", "{#aka}", "{#check}", "{#dev}"] {
            match text[at..].find(part) {
                Some(i) => at += i,
                None => say(format!("has no {part}, or it is out of order")),
            }
        }
        let words = text.split_whitespace().count();
        if words > 1500 {
            say(format!("has {words} words"));
        }
        let mut shown = Vec::new();
        for (picture, target) in links(text) {
            let (file, anchor) = target.split_once('#').unwrap_or((target, ""));
            let path = folder.join(file);
            if !path.is_file() {
                say(format!("links to {target}, which isn't there"));
            } else if !anchor.is_empty()
                && !anchors(&std::fs::read_to_string(&path).unwrap()).iter().any(|a| a == anchor)
            {
                say(format!("links to {target}, which has no such section"));
            }
            if picture {
                shown.push(file);
            }
        }
        let made: Vec<&str> = p.pictures.iter().map(|x| x["file"].as_str().unwrap()).collect();
        for f in &made {
            if !shown.contains(f) {
                say(format!("never shows {f}"));
            }
        }
        for f in shown.iter().filter(|f| !made.contains(f)) {
            say(format!("shows {f}, which nothing makes"));
        }
        // A name in backticks in "Try it", the task and the hints is a node
        // of its comp, a type, or plain code.
        let trying = &text[text.find("{#try}").unwrap()..text.find("{#aka}").unwrap()];
        let names = p.comp.nodes.as_array().unwrap().iter().filter_map(|n| n["name"].as_str()).collect::<Vec<_>>();
        for part in [trying, &p.task].into_iter().chain(p.hints.iter().map(String::as_str)) {
            for code in part.split('`').skip(1).step_by(2) {
                let like_a_name = code.starts_with(char::is_uppercase) && code.chars().all(char::is_alphanumeric);
                if like_a_name && !names.contains(&code) && !types.iter().any(|t| t == code) {
                    say(format!("speaks of {code}, which its comp doesn't have"));
                }
            }
        }
        for c in &p.checks {
            if !names.contains(&c.node.as_str()) {
                say(format!("checks {}, which its comp doesn't have", c.node));
            }
        }
        // Plain words: no sentence over 25.
        let prose = text.lines().filter(|l| !l.starts_with(['#', '|', '!'])).collect::<Vec<_>>().join(" ");
        let prose = prose.replace(" - ", ". ").replace("·", ".");
        for sentence in prose.split(['.', '?', ':', '!']) {
            let n = sentence.split_whitespace().count();
            if n > 25 {
                say(format!("a sentence of {n} words: {}", sentence.trim()));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
