// SPDX-License-Identifier: MIT OR Apache-2.0
//! M11's exit (phase-2.md): in the app, the artist asks the assistant to key
//! the example plate. It applies the recipe, runs the checks and proposes a
//! fix as a change set, and the artist accepts it. The model is a stand-in
//! that plays a sensible one, reading what the app's tools really answer.

mod common;

use common::claude::{Claude, ask, call, end, results, text};
use egui_kittest::kittest::Queryable;
use protostar_app::Options;
use protostar_app::assistant::Said;
use protostar_app::layout::Pane;
use protostar_commands::Session;
use serde_json::{Value as Json, json};

/// The node called `name` in a `graph.describe` result.
fn id_of(graph: &Json, name: &str) -> String {
    fn find(v: &Json, name: &str) -> Option<String> {
        match v {
            Json::Object(o) if v["name"] == json!(name) && o.contains_key("id") => v["id"].as_str().map(str::to_owned),
            Json::Object(o) => o.values().find_map(|w| find(w, name)),
            Json::Array(a) => a.iter().find_map(|w| find(w, name)),
            _ => None,
        }
    }
    find(graph, name).unwrap_or_else(|| panic!("no {name} in {graph:#}"))
}

/// A plausible assistant: it lays out the recipe on the footage, then, when
/// told to go on, turns the knob the first failing check names until the
/// checks pass.
fn keyer() -> impl FnMut(usize, &Json) -> common::claude::Reply + Send {
    let mut group = String::new();
    let mut white = 1.0;
    let mut step = 0;
    move |n, body| {
        step += 1;
        let id = format!("toolu_{n}");
        match step {
            1 => ask(vec![text("I'll look at the comp first."), call(&id, "graph_describe", json!({}))]),
            2 => {
                let g = results(body)[0].clone();
                ask(vec![
                    call(&format!("{id}a"), "changeset_begin", json!({"label": "Lay out the key"})),
                    call(
                        &format!("{id}b"),
                        "recipe_apply",
                        json!({"recipe": "protostar.green-screen-key", "first_pass": true, "pos": [400.0, 0.0],
                        "slots": {"plate": id_of(&g, "Plate"), "background": id_of(&g, "Background"),
                            "garbage": {"node": id_of(&g, "Garbage"), "port": "matte"}},
                        "knobs": {"clip_white": white}}),
                    ),
                ])
            }
            3 => {
                group = results(body)[1]["result"]["group"].as_str().unwrap().to_owned();
                end("I've laid out the **green screen recipe** on your plate, background and garbage matte. \
                     It pulls a matte with the `Keyer`, takes the green off and puts the subject over the background. \
                     Look at the matte next.")
            }
            4 => ask(vec![call(&id, "checks_run", json!({"group": group}))]),
            _ => {
                let last = results(body).pop().unwrap();
                if last["changeset"].is_string() {
                    return ask(vec![call(&id, "checks_run", json!({"group": group, "changeset": last["changeset"]}))]);
                }
                let checks = last["result"]["checks"].as_array().unwrap_or_else(|| panic!("{last:#}")).clone();
                let bad = checks.iter().find(|c| c["pass"] == json!(false) && c["severity"] == json!("error"));
                let Some(bad) = bad else {
                    return end("The core of the matte is solid now: I lowered **Clip white**, as the check advised.");
                };
                assert_eq!(bad["fix"]["knob"], json!("clip_white"), "{bad:#}");
                white -= 2.0 * bad["fix"]["step"].as_f64().unwrap();
                ask(vec![call(&id, "param_set", json!({"node": group, "param": "clip_white", "value": white}))])
            }
        }
    }
}

#[test]
fn the_assistant_keys_the_example_and_the_artist_accepts_its_fix() {
    let dir = common::temp("exit-assistant");
    let comp = common::footage(&dir);
    let claude = Claude::start(keyer());
    let options = Options { comp: Some(comp.clone()), assistant: claude.service(), ..Options::default() };
    let Some(mut h) = common::app(options, [1600.0, 1000.0]) else { return };

    h.state_mut().show_pane(Pane::Assistant);
    common::steps(&mut h, 2);
    h.get_by_label("Assistant").click();
    common::steps(&mut h, 2);
    common::write(&mut h, "Key the plate over the background.");

    // Nothing is sent until the artist agrees to the call and its cost.
    assert!(h.query_by_label("Send this to Claude Opus 5.5?").is_some());
    assert!(h.query_by_label_contains("at most $").is_some());
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(claude.got().is_empty(), "sent without asking");
    common::shoot(&mut h, "assistant_asks");
    for n in 1..=3 {
        common::until(&mut h, "the question", |h| h.query_by_label("Send").is_some());
        assert_eq!(claude.got().len(), n - 1, "each call is asked about");
        h.get_by_label("Send").click();
        h.step();
        common::until(&mut h, "the reply", |h| h.query_by_label("Send").is_some() || !h.state().assistant.busy());
    }

    // The layout waits as a proposal; the comp has no group yet.
    assert!(h.state().session().comp().graph.groups().is_empty());
    assert_eq!(h.state().session().changesets().count(), 1);
    common::settle(&mut h);
    common::shoot(&mut h, "assistant_proposes");
    h.get_by_role_and_label(egui::accesskit::Role::Button, "Apply").click();
    common::steps(&mut h, 3);
    assert!(!h.state().session().comp().graph.groups().is_empty(), "accepted into the comp");

    // The next step: this time the artist allows the message's calls.
    h.get_by_label("Next step").click();
    common::until(&mut h, "the question", |h| h.query_by_label("Allow up to $1.00").is_some());
    h.get_by_label("Allow up to $1.00").click();
    common::steps(&mut h, 2);
    assert!(h.state().assistant.question().is_none(), "{:?}", h.state().assistant.question());
    common::until(&mut h, "the fix", |h| !h.state().assistant.busy());
    assert!(!h.state().assistant.unanswered(), "{:#?}", h.state().assistant.said.last());

    // A failure in the first run goes to its frame and region, with a click.
    let runs: Vec<_> = h
        .state()
        .assistant
        .said
        .iter()
        .filter_map(|s| if let Said::Checks(c) = s { Some(c.clone()) } else { None })
        .collect();
    assert!(runs.len() >= 2 && runs[0].failing("error") > 0 && runs.last().unwrap().failing("error") == 0, "{runs:#?}");
    let bad = runs[0].checks.iter().find(|c| !c.pass && c.severity == "error").unwrap();
    common::shoot(&mut h, "assistant_fix");
    let label = format!("✗ {}", bad.label);
    h.get_all_by_label_contains(&label).next().unwrap().click();
    common::steps(&mut h, 3);
    common::settle(&mut h);
    assert_eq!(Some(h.state().frame), bad.frame);
    assert!(h.state().viewer.zoom.is_some(), "gone to the region");
    common::shoot(&mut h, "assistant_failure");
    // The viewer had nothing to show it on, so the group went in its slot.
    assert!(h.state().viewer.has_image(0));

    // The fix is a change set of one knob, and the artist accepts it.
    let set = h.state().session().changesets().next().unwrap().id.to_owned();
    assert!(h.query_by_label_contains("GrainMatch").is_none(), "only what changed is listed in {set}");
    h.get_by_role_and_label(egui::accesskit::Role::Button, "Apply").click();
    common::steps(&mut h, 3);
    assert_eq!(h.state().session().changesets().count(), 0);
    let log: Vec<(String, String)> =
        h.state().session().log().0.iter().map(|e| (e.label.clone(), e.sender.clone())).collect();
    assert_eq!(log[0], ("Lay out the key".into(), "mcp:assistant".into()));
    let theirs = log.iter().filter(|l| l.1 == "mcp:assistant").count();
    assert_eq!(theirs, 2, "each accepted proposal is one undo step: {log:?}");
    common::settle(&mut h);
    common::shoot(&mut h, "assistant_accepted");

    // The keyed comp passes its recipe's checks, opened on its own.
    let saved = dir.join("keyed.comp");
    let (reg, _) = protostar_nodes::standard();
    std::fs::write(&saved, h.state().session().comp().to_text()).unwrap();
    let (mut s, _) = Session::open(reg, &saved).unwrap();
    let group = s.comp().graph.groups()[0].0;
    let r = s.handle(json!({"cmd": "checks.run", "group": group}), "cli");
    assert_eq!(r["result"]["passed"], json!(true), "{r:#}");

    // What was sent: the conversation only grew, and the key went only in
    // its header.
    let got = claude.got();
    for pair in got.windows(2) {
        let (a, b) = (&pair[0].body, &pair[1].body);
        assert_eq!((&a["system"], &a["tools"]), (&b["system"], &b["tools"]));
        let (a, b) = (a["messages"].as_array().unwrap(), b["messages"].as_array().unwrap());
        assert!(b.len() > a.len() && b[..a.len()] == a[..], "earlier messages never change");
    }
    assert!(got.iter().all(|g| g.headers.iter().any(|h| h == "x-api-key: test-key")));
    assert!(got.iter().all(|g| !g.body.to_string().contains("test-key")));
    let second = got.iter().find(|g| g.body.to_string().contains("Go on to the next step.")).unwrap();
    assert!(second.body.to_string().contains("The artist accepted “Lay out the key”."));
}
