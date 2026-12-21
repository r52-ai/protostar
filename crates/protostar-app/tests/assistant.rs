// SPDX-License-Identifier: MIT OR Apache-2.0
//! The assistant and the app's other clients (ui-design.md, Assistant;
//! command-api.md, Change sets and MCP specifics): what is asked before it
//! is done, what Stop leaves, how the two modes differ, and an agent from
//! outside working on the open comp. The model is a stand-in on this
//! machine.

mod common;

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::Path;

use common::claude::{Claude, Reply, ask, call, end, results, text};
use common::{steps, until, write};
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use protostar_app::assistant::{Said, Service, Went};
use protostar_app::layout::Pane;
use protostar_app::{App, Options};
use protostar_mcp::control;
use serde_json::{Value as Json, json};

const GRADE: &str = "protostar.grade@1";

/// The app with the Assistant tab open, on `service`.
fn open(service: Service, comp: Option<&Path>, control: Option<&Path>) -> Option<Harness<'static, App>> {
    let options = Options {
        comp: comp.map(Path::to_path_buf),
        assistant: service,
        control: control.map(Path::to_path_buf),
        ..Options::default()
    };
    let mut h = common::app(options, [1600.0, 1000.0])?;
    h.state_mut().show_pane(Pane::Assistant);
    steps(&mut h, 2);
    h.get_by_label("Assistant").click();
    steps(&mut h, 3);
    Some(h)
}

/// Sends a message, allowing all its calls, and waits for the turn to end.
fn turn(h: &mut Harness<'static, App>, message: &str) {
    write(h, message);
    until(h, "the question", |h| h.state().assistant.question().is_some());
    h.get_by_label_contains("Allow up to").click();
    steps(h, 2);
    until(h, "the turn", |h| !h.state().assistant.busy());
}

/// The text of the message the model got last, system messages aside.
fn told(c: &Claude) -> String {
    let got = c.got();
    let messages = got.last().unwrap().body["messages"].as_array().unwrap().clone();
    messages.iter().rev().find(|m| m["role"] == "user").unwrap().to_string()
}

fn names(h: &Harness<'static, App>) -> Vec<String> {
    h.state().session().comp().graph.nodes.values().map(|n| n.name.clone()).collect()
}

fn troubles(h: &Harness<'static, App>) -> Vec<String> {
    let said = h.state().assistant.said.iter();
    said.filter_map(|s| if let Said::Trouble(f) = s { Some(f.text.clone()) } else { None }).collect()
}

/// Picks what becomes of agents' edits, from the header's menu.
fn policy(h: &mut Harness<'static, App>, name: &str) {
    h.get_by_role_and_label(Role::ComboBox, "AI edits").click();
    steps(h, 3);
    h.get_by_role_and_label(Role::RadioButton, name).click();
    steps(h, 3);
}

#[test]
fn just_do_it_applies_the_turn_as_one_undo_step() {
    let claude = Claude::start(|n, _| match n {
        1 => ask(vec![
            call("a", "node_add", json!({"type": GRADE, "name": "Warm"})),
            call("b", "node_add", json!({"type": GRADE, "name": "Dark"})),
        ]),
        2 => end("I added two grades."),
        _ => end("All right."),
    });
    let Some(mut h) = open(claude.service(), None, None) else { return };
    policy(&mut h, "Apply automatically");
    steps(&mut h, 2);
    assert!(h.state().session().just_do_it);
    turn(&mut h, "Add a warm and a dark grade");

    assert_eq!(names(&h).len(), 2);
    let log = h.state().session().log().0;
    assert_eq!((log.len(), log[0].label.as_str()), (1, "Add a warm and a dark grade"));
    assert_eq!(log[0].sender, "mcp:assistant");
    assert!(h.query_by_label("Done").is_some() && h.query_by_label("Add Warm (Grade)").is_some());
    common::shoot(&mut h, "assistant_done");
    h.get_by_label("Undo").click();
    steps(&mut h, 2);
    assert!(names(&h).is_empty());

    // The model is told of the mode once, and of the undo.
    turn(&mut h, "Thanks");
    assert!(told(&claude).contains("The artist undid what you did."), "{}", told(&claude));
    let body = claude.got().last().unwrap().body.clone();
    let modes: Vec<&Json> = body["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "system").collect();
    assert_eq!(modes.len(), 1, "{modes:?}");
    assert!(modes[0]["content"].as_str().unwrap().contains("Apply automatically"));
}

#[test]
fn a_step_can_be_skipped_or_done_by_hand() {
    let claude = Claude::start(|n, _| {
        if n % 2 == 1 {
            ask(vec![call(&format!("t{n}"), "node_add", json!({"type": GRADE, "name": format!("Step{n}")}))])
        } else {
            end("A grade to warm it. Look at the skin.")
        }
    });
    let Some(mut h) = open(claude.service(), None, None) else { return };
    turn(&mut h, "Warm it up");
    assert!(names(&h).is_empty(), "it waits");
    h.get_by_label("Skip").click();
    steps(&mut h, 3);
    assert_eq!(h.state().session().changesets().count(), 0);
    h.get_by_label("Next step").click();
    steps(&mut h, 2);
    until(&mut h, "the question", |h| h.query_by_label("Send").is_some());
    h.get_by_label_contains("Allow up to").click();
    steps(&mut h, 2);
    until(&mut h, "the turn", |h| !h.state().assistant.busy());
    assert!(claude.got()[2].body.to_string().contains("The artist turned down “Warm it up”."));
    h.get_by_label("I'll do it").click();
    steps(&mut h, 3);
    assert!(names(&h).is_empty() && h.state().session().changesets().count() == 0);
    turn(&mut h, "Done that");
    assert!(claude.got()[4].body.to_string().contains("will do this by hand instead: “The next step”."));
}

#[test]
fn stop_ends_the_turn_and_what_is_staged_stays() {
    let claude = Claude::start(|n, _| match n {
        1 => ask(vec![call("a", "node_add", json!({"type": GRADE, "name": "Warm"}))]),
        2 => Reply::Hang("Now I will"),
        _ => end("Where were we?"),
    });
    let Some(mut h) = open(claude.service(), None, None) else { return };
    write(&mut h, "Warm it up");
    until(&mut h, "the question", |h| h.query_by_label("Send").is_some());
    h.get_by_label_contains("Allow up to").click();
    steps(&mut h, 2);
    until(&mut h, "the reply", |h| h.query_by_label("Now I will").is_some());
    h.get_by_label("Stop").click();
    steps(&mut h, 2);
    assert!(!h.state().assistant.busy());
    assert_eq!(h.state().session().changesets().count(), 1, "the grade still waits");

    // The chat goes on: the tool's result goes with the next message.
    turn(&mut h, "Go on");
    let m = told(&claude);
    assert!(
        m.contains("tool_result") && m.contains("The artist stopped your last turn.") && m.contains("Go on"),
        "{m}"
    );
    assert!(h.query_by_label("Where were we?").is_some());
}

#[test]
fn a_call_that_fails_says_why_and_can_be_tried_again() {
    let claude = Claude::start(|n, _| match n {
        1 => Reply::Status(401, "invalid x-api-key"),
        2 => Reply::Status(529, "overloaded"),
        3 => ask(vec![
            call("a", "node_add", json!("{\"type\": ")),
            call("b", "node_add", json!({"type": "nothing@1"})),
            call("c", "undo", json!({})),
        ]),
        4 => Reply::Say(vec![], "refusal"),
        _ => end("Hello."),
    });
    let Some(mut h) = open(claude.service(), None, None) else { return };
    turn(&mut h, "Hello");
    assert_eq!(troubles(&h), ["The Claude API doesn't take this key."]);
    h.get_by_label("Try again").click();
    steps(&mut h, 2);
    until(&mut h, "the question", |h| h.query_by_label("Send").is_some());
    h.get_by_label_contains("Allow up to").click();
    steps(&mut h, 2);
    until(&mut h, "the turn", |h| !h.state().assistant.busy());

    // Bad JSON, a refused command and a tool it may not use are told to the
    // model, in one message; none touches the comp.
    let r = results(&claude.got()[3].body);
    assert_eq!(r.len(), 3);
    assert_eq!(r[0]["INVALID_JSON"], json!("{\"type\": "));
    assert!(r.iter().any(|r| r["error"]["code"].is_string()), "{r:#?}");
    assert!(r.iter().any(|r| r.as_str().is_some_and(|s| s.contains("Only the artist"))), "{r:#?}");
    let bad = h.state().assistant.said.iter().filter(|s| matches!(s, Said::Tool { went: Went::Badly(_), .. })).count();
    assert_eq!(bad, 3);
    // A refusal ends the turn; the next message still answers the tools.
    assert_eq!(troubles(&h).last().unwrap(), "Claude Opus 5.5 declined to answer.");
    turn(&mut h, "Hello again");
    assert!(told(&claude).contains("tool_result") && !told(&claude).contains("\"Hello\""));
    assert!(h.query_by_label("Hello.").is_some());
    common::shoot(&mut h, "assistant_troubles");
}

#[test]
fn each_call_is_asked_about_unless_allowed_and_a_limit_holds() {
    let claude = Claude::start(|n, _| match n {
        1..=80 => ask(vec![call(&format!("t{n}"), "graph_describe", json!({}))]),
        _ => end("Nothing here."),
    });
    let Some(mut h) = open(claude.service(), None, None) else { return };
    // A limit that leaves room for the first call, and little more.
    write(&mut h, "Look");
    let most = h.state().assistant.question().unwrap().cost.most;
    h.state_mut().layout.message_limit = most + 0.001;
    steps(&mut h, 2);
    h.get_by_label_contains("Allow up to").click();
    steps(&mut h, 2);
    until(&mut h, "the limit", |h| h.state().assistant.question().is_some() || !h.state().assistant.busy());
    let q = h.state().assistant.question().expect("asked again once the limit is near");
    let sent = claude.got();
    assert_eq!(q.call as usize, sent.len() + 1);
    assert!(h.state().assistant.spent <= most);
    // Later replies are cut to what the limit leaves.
    let long: Vec<u64> = sent.iter().map(|g| g.body["max_tokens"].as_u64().unwrap()).collect();
    assert!(long.windows(2).all(|w| w[1] <= w[0]) && long.last() < long.first(), "{long:?}");
    h.get_by_label("Cancel").click();
    steps(&mut h, 2);
    assert_eq!(claude.got().len(), sent.len());
    assert!(h.state().assistant.unanswered());
}

#[test]
fn without_a_key_nothing_is_asked_and_chips_say_what_is_told() {
    let Some(mut h) = open(Service::default(), None, None) else { return };
    until(&mut h, "the key form", |h| h.query_by_label("Save the key").is_some());
    write(&mut h, "Hello");
    assert!(!h.state().assistant.busy() && h.state().assistant.said.is_empty());
    common::shoot(&mut h, "assistant_key");

    let claude = Claude::start(|_, _| end("Hello."));
    h.state_mut().assistant.service = claude.service();
    h.get_by_label("Look again").click();
    steps(&mut h, 2);
    let id = h.state_mut().send(json!({"cmd": "node.add", "type": GRADE, "name": "Look"})).unwrap()["id"].clone();
    h.state_mut().send(json!({"cmd": "viewer.set_slot", "slot": "1", "node": id}));
    h.state_mut().selection = vec![serde_json::from_value(id).unwrap()];
    until(&mut h, "the key", |h| h.query_by_label("Save the key").is_none());
    // The selection is left out; what the viewer shows is told.
    h.get_by_label("Look  ×").click();
    steps(&mut h, 2);
    h.state_mut().assistant.draft.clear();
    turn(&mut h, "What is this?");
    let m = told(&claude);
    assert!(m.contains("The viewer shows Look") && !m.contains("Selected:"), "{m}");
    steps(&mut h, 1);
    assert!(h.query_by_label("Look  ×").is_some(), "back for the next message");
}

#[test]
fn checks_stop_when_the_fix_rounds_run_out_and_mark_the_group() {
    let dir = common::temp("rounds");
    let comp = common::shot1(&dir);
    let group = {
        let (reg, _) = protostar_nodes::standard();
        protostar_commands::Session::open(reg, &comp).unwrap().0.comp().graph.groups()[0].0
    };
    let claude = Claude::start(move |n, _| {
        let run = |id: &str| call(id, "checks_run", json!({"group": group, "frames": [1001]}));
        match n {
            1 => ask(vec![run("a"), run("b"), run("c")]),
            _ => Reply::Say(vec![text("I'm out of rounds.")], "end_turn"),
        }
    });
    let Some(mut h) = open(claude.service(), Some(&comp), None) else { return };
    h.state_mut().layout.fix_rounds = 1;
    turn(&mut h, "Check it");
    let r = results(&claude.got()[1].body);
    assert!(r[0]["ok"] == json!(true) && r[1]["ok"] == json!(true), "the first run and one round: {r:#?}");
    assert!(r[2].as_str().unwrap().contains("last of 1 fix rounds"));
    // The group wears its badge, and the artist can run the checks too.
    h.get_by_label("Frame all").click();
    steps(&mut h, 2);
    assert!(h.state().badge_of(group).is_some_and(|b| b.0 == "✓" && b.2));
    let name = h.state().session().comp().node(group).unwrap().name.clone();
    h.state_mut().send(json!({"cmd": "param.set", "node": group, "param": "clip_white", "value": 1.0}));
    steps(&mut h, 2);
    assert!(h.state().badge_of(group).is_some_and(|b| !b.2), "out of date once a knob is turned");
    let before = h.state().assistant.said.len();
    h.get_by_role_and_label(egui::accesskit::Role::Button, &name).click_secondary();
    steps(&mut h, 2);
    h.get_by_label("Run the checks").click();
    steps(&mut h, 2);
    until(&mut h, "the checks", |h| h.state().assistant.said.len() > before);
    assert!(matches!(h.state().assistant.said.last(), Some(Said::Checks(c)) if c.failing("error") > 0));
    assert!(h.state().badge_of(group).is_some_and(|b| b.1 == 2 && b.2));
    common::settle(&mut h);
    common::shoot(&mut h, "assistant_badge");
}

/// An agent of the artist's, through the control channel.
struct Agent {
    line: BufReader<TcpStream>,
    next: u64,
}

impl Agent {
    fn connect(file: &Path) -> Self {
        Agent { line: control::attach(file).expect("the app is listening"), next: 0 }
    }

    fn send(&mut self, method: &str, params: Json) {
        self.next += 1;
        let m = json!({"jsonrpc": "2.0", "id": self.next, "method": method, "params": params});
        writeln!(self.line.get_mut(), "{m}").unwrap();
    }

    /// Steps the app until the answer to the last request is here.
    fn answer(&mut self, h: &mut Harness<'static, App>) -> Json {
        self.line.get_ref().set_read_timeout(Some(std::time::Duration::from_millis(5))).unwrap();
        let mut text = String::new();
        let line = &mut self.line;
        until(h, "the app's answer", |_| line.read_line(&mut text).is_ok_and(|n| n > 0) || text.ends_with('\n'));
        let v: Json = serde_json::from_str(&text).unwrap();
        assert_eq!(v["id"], json!(self.next), "{v}");
        v["result"].clone()
    }

    fn tool(&mut self, h: &mut Harness<'static, App>, name: &str, args: Json) -> Json {
        self.send("tools/call", json!({"name": name, "arguments": args}));
        let r = self.answer(h);
        serde_json::from_str(r["content"][0]["text"].as_str().unwrap()).unwrap()
    }
}

#[test]
fn an_agent_outside_works_on_the_open_comp_under_the_artists_eye() {
    let dir = common::temp("agent");
    let comp = common::shot1(&dir);
    let file = dir.join("control.json");
    let Some(mut h) = open(Service::default(), Some(&comp), Some(&file)) else { return };
    let mut a = Agent::connect(&file);
    a.send("initialize", json!({"protocolVersion": "2025-06-18", "clientInfo": {"name": "claude-code"}}));
    assert_eq!(a.answer(&mut h)["serverInfo"]["name"], json!("protostar"));

    // It reads the comp the artist has open, and its edits wait in a card.
    a.send("resources/read", json!({"uri": "protostar://comp"}));
    assert!(a.answer(&mut h).to_string().contains("GreenScreenKey"));
    let v = a.tool(&mut h, "node_add", json!({"type": GRADE, "name": "Warm"}));
    let set = v["changeset"].as_str().unwrap().to_owned();
    assert!(!names(&h).contains(&"Warm".to_owned()));
    assert!(h.query_all_by_label("claude-code").next().is_some() && h.query_by_label("Add Warm (Grade)").is_some());

    // It can't open another comp under the artist, or hold a transaction.
    for (tool, args) in
        [("session_new", json!({})), ("txn_begin", json!({})), ("changeset_accept", json!({"changeset": set}))]
    {
        let v = a.tool(&mut h, tool, args);
        assert_eq!(v["error"]["code"], json!("not_allowed"), "{tool}: {v}");
    }

    // A picture of its staged work is made off the interface's thread.
    let plate = common::node_id(&h, "Plate");
    let v = a.tool(&mut h, "frame_thumbnail", json!({"node": plate, "changeset": set, "size": 64}));
    assert_eq!(v["ok"], json!(true), "{v}");

    // Saving asks the artist once; the answer holds for the connection.
    let copy = dir.join("copy.comp");
    a.send("tools/call", json!({"name": "session_save_as", "arguments": {"path": common::slash(&copy)}}));
    until(&mut h, "the question", |h| h.query_by_label("Refuse").is_some());
    assert!(!copy.exists());
    assert!(h.query_by_label_contains("claude-code wants to save the comp to").is_some());
    common::shoot(&mut h, "agent_asks");
    h.get_by_label("Refuse").click();
    steps(&mut h, 2);
    assert!(a.answer(&mut h).to_string().contains("not_allowed"));
    assert_eq!(a.tool(&mut h, "session_save_as", json!({"path": common::slash(&copy)}))["ok"], json!(false));
    assert!(!copy.exists());

    // Another connection is asked for itself.
    let mut b = Agent::connect(&file);
    b.send("tools/call", json!({"name": "session_save_as", "arguments": {"path": common::slash(&copy)}}));
    until(&mut h, "the question", |h| h.query_by_label("Let it write files").is_some());
    h.get_by_label("Let it write files").click();
    steps(&mut h, 2);
    assert_eq!(b.answer(&mut h)["isError"], json!(false));
    assert!(copy.exists());

    // The artist accepts the edit, under the agent's name in History.
    h.get_by_role_and_label(Role::Button, "Apply").click();
    steps(&mut h, 3);
    assert!(names(&h).contains(&"Warm".to_owned()));
    assert_eq!(h.state().session().log().0.last().unwrap().sender, "mcp:claude-code");
    drop(h);
    assert!(!file.exists(), "the control file goes with the app");
}

/// A Python script attached to the app (ADR 0051): plain requests, whose
/// edits land at once, and files only with the artist's word.
#[test]
fn a_script_edits_the_open_comp_and_asks_before_it_writes() {
    let dir = common::temp("script");
    let comp = common::shot1(&dir);
    let file = dir.join("control.json");
    let Some(mut h) = open(Service::default(), Some(&comp), Some(&file)) else { return };
    let connect = || {
        let line = control::attach_named(&file, control::PYTHON).expect("the app is listening");
        line.get_ref().set_read_timeout(Some(std::time::Duration::from_millis(5))).unwrap();
        line
    };
    let send = |line: &mut BufReader<TcpStream>, request: Json| writeln!(line.get_mut(), "{request}").unwrap();
    let answer = |h: &mut Harness<'static, App>, line: &mut BufReader<TcpStream>| -> Json {
        let mut text = String::new();
        until(h, "the app's answer", |_| line.read_line(&mut text).is_ok_and(|n| n > 0) || text.ends_with('\n'));
        serde_json::from_str(&text).unwrap()
    };

    let mut a = connect();
    send(&mut a, json!({"cmd": "node.add", "type": GRADE, "name": "Scripted"}));
    let v = answer(&mut h, &mut a);
    assert_eq!(v["ok"], json!(true), "{v}");
    assert!(names(&h).contains(&"Scripted".to_owned()), "no change set to accept");
    assert_eq!(h.state().session().log().0.last().unwrap().sender, "python");

    // What comp.edit does: a staged copy, then one undo step.
    send(&mut a, json!({"cmd": "changeset.begin", "label": "Two more"}));
    let set = answer(&mut h, &mut a)["result"]["changeset"].clone();
    for name in ["Second", "Third"] {
        send(&mut a, json!({"cmd": "node.add", "type": GRADE, "name": name, "changeset": set}));
        assert_eq!(answer(&mut h, &mut a)["ok"], json!(true));
    }
    assert!(!names(&h).contains(&"Second".to_owned()));
    send(&mut a, json!({"cmd": "changeset.accept", "changeset": set}));
    assert_eq!(answer(&mut h, &mut a)["ok"], json!(true));
    assert!(names(&h).contains(&"Third".to_owned()));
    send(&mut a, json!({"cmd": "undo"}));
    assert_eq!(answer(&mut h, &mut a)["ok"], json!(true));
    assert!(!names(&h).contains(&"Second".to_owned()) && names(&h).contains(&"Scripted".to_owned()));

    for cmd in ["session.new", "txn.begin"] {
        send(&mut a, json!({"cmd": cmd}));
        assert_eq!(answer(&mut h, &mut a)["error"]["code"], json!("not_allowed"), "{cmd}");
    }
    writeln!(a.get_mut(), "not json").unwrap();
    assert_eq!(answer(&mut h, &mut a)["error"]["code"], json!("invalid_value"));

    // A refusal holds for the connection; another script is asked again.
    let copy = dir.join("script.comp");
    let save = json!({"cmd": "session.save_as", "path": common::slash(&copy)});
    send(&mut a, save.clone());
    until(&mut h, "the question", |h| h.query_by_label("Refuse").is_some());
    h.get_by_label("Refuse").click();
    steps(&mut h, 2);
    assert_eq!(answer(&mut h, &mut a)["error"]["code"], json!("not_allowed"));
    send(&mut a, save.clone());
    assert_eq!(answer(&mut h, &mut a)["error"]["code"], json!("not_allowed"));
    assert!(!copy.exists());
    let mut b = connect();
    send(&mut b, save);
    until(&mut h, "the question", |h| h.query_by_label("Let it write files").is_some());
    h.get_by_label("Let it write files").click();
    steps(&mut h, 2);
    assert_eq!(answer(&mut h, &mut b)["ok"], json!(true));
    assert!(copy.exists());
}
