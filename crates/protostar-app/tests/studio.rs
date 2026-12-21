// SPDX-License-Identifier: MIT OR Apache-2.0
//! The Creator on screen (lesson-library.md, Make and share a lesson): a
//! lesson made with the app's own panes, tested, exported, and done by
//! someone else in another ProtoStar.

mod common;

use std::path::{Path, PathBuf};

use common::claude::{Claude, Reply, text};
use common::{drag, settle, shoot, started, steps, temp, until};
use egui::Key;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use protostar_app::library::{Dialog, Done, Shelf};
use protostar_app::studio::{Stage, Studio, Test};
use protostar_app::{App, Options};
use serde_json::{Value as Json, json};

type Window = Harness<'static, App>;

const CTRL: egui::Modifiers = egui::Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };

fn with(dir: &Path, size: [f32; 2]) -> Option<Window> {
    started(Options { lessons: Some(dir.join("lessons")), ..Options::default() }, size)
}

fn press(h: &mut Window, label: &str) {
    h.get_by_role_and_label(Role::Button, label).click();
    steps(h, 3);
}

fn has(h: &Window, label: &str) -> bool {
    h.query_all_by_label_contains(label).next().is_some()
}

fn made(h: &Window) -> &Studio {
    h.state().studio.as_ref().expect("the Creator is open")
}

/// Types into a field of the form, over what it holds.
fn fill(h: &mut Window, role: Role, name: &str, text: &str) {
    let field = h.get_by_role_and_label(role, name);
    field.scroll_to_me();
    steps(h, 2);
    h.get_by_role_and_label(role, name).focus();
    steps(h, 2);
    h.key_press_modifiers(CTRL, Key::A);
    h.get_by_role_and_label(role, name).type_text(text);
    steps(h, 2);
}

/// Until the checks are measured as they are.
fn measured(h: &mut Window) {
    until(h, "the measures", |h| {
        let s = made(h);
        !s.measures.busy() && (0..s.draft.checks.len()).all(|i| s.measures.row(i).is_some())
    });
}

fn tested(h: &mut Window) {
    press(h, "Test lesson");
    until(h, "the test", |h| !made(h).testing());
}

/// Drags a region of the picture, in its pixels.
fn draw(h: &mut Window, from: [f64; 2], to: [f64; 2]) {
    let v = h.state().viewer.view_at.expect("the viewer has drawn");
    drag(h, v.to_screen(from), v.to_screen(to));
}

fn set(h: &mut Window, node: &str, param: &str, value: Json) {
    h.state_mut().send(json!({"cmd": "param.set", "node": node, "param": param, "value": value})).unwrap();
    steps(h, 2);
}

fn export(h: &mut Window, path: &Path) {
    press(h, "Export lesson…");
    h.get_by_role_and_label(Role::TextInput, "Path").type_text(&path.to_string_lossy());
    h.step();
    press(h, "Save");
}

fn review(h: &mut Window, path: &Path) {
    h.state_mut().review_lesson(path);
    until(h, "the review", |h| !h.state().reviewing());
    until(h, "the pictures", |h| !h.state().learn.pictures.busy());
    // The dialog grows as they come, and its buttons move.
    steps(h, 3);
}

/// A lesson of one's own, made from nothing: a grey card to be brightened.
/// Everything is done as its author would.
fn make(h: &mut Window, file: &Path) {
    h.state_mut().open_library(None);
    steps(h, 3);
    press(h, "Create lesson");
    press(h, "Begin empty");
    assert_eq!(made(h).stage, Stage::Start);

    // The start, in the graph.
    let app = h.state_mut();
    app.send(
        json!({"cmd": "node.add", "type": "constant", "name": "Wall", "params": {"colour": [0.1, 0.1, 0.1, 1.0]}}),
    );
    app.send(json!({"cmd": "node.add", "type": "shape", "name": "Card", "pos": [200.0, 0.0],
        "params": {"colour": [0.2, 0.2, 0.2, 1.0]}}));
    app.send(json!({"cmd": "node.add", "type": "merge", "name": "Over", "pos": [100.0, 150.0]}));
    app.send(json!({"cmd": "node.connect", "node": "Over", "input": "b", "source": "Wall"}));
    app.send(json!({"cmd": "node.connect", "node": "Over", "input": "a", "source": "Card"}));
    app.send(json!({"cmd": "node.add", "type": "grade", "name": "Lift", "pos": [100.0, 300.0]}));
    app.send(json!({"cmd": "node.connect", "node": "Lift", "input": "in", "source": "Over"}));
    app.send(json!({"cmd": "viewer.set_slot", "slot": "1", "node": "Lift"}));
    settle(h);
    assert_eq!(made(h).draft.nodes().len(), 4, "{:?}", made(h).refused);
    assert_eq!(made(h).draft.pictures.len(), 2, "the pictures begin by themselves");

    // The answer, recorded.
    press(h, "Record the answer");
    assert_eq!(made(h).stage, Stage::Answer);
    set(h, "Lift", "gain", json!([2.0, 2.0, 2.0, 1.0]));
    settle(h);
    let a = &made(h).draft.answer;
    assert_eq!((a.len(), a[0].node.as_str(), a[0].param.as_str()), (1, "Lift", "gain"));

    // A check, drawn over the picture: its limit comes by itself.
    press(h, "Draw a check");
    draw(h, [400.0, 200.0], [560.0, 340.0]);
    measured(h);
    let c = made(h).draft.checks[0].clone();
    assert!(c.within.unwrap() > 0.0 && c.node == "Lift", "{c:?}");
    assert!(c.area[0].abs_diff(400) < 4 && c.area[3].abs_diff(340) < 4, "{:?}", c.area);

    // The words.
    let (line, lines) = (Role::TextInput, Role::MultilineTextInput);
    fill(h, line, "What it looks for", "The card is bright");
    fill(h, lines, "When it fails, say", "Look at the gain.");
    fill(h, line, "Title", "Lift the card");
    fill(h, lines, "What the learner will do", "Brighten a card with one control.");
    fill(h, line, "Idea 1", "Gain multiplies");
    fill(h, lines, "Explanation 1", "Gain multiplies every pixel, so bright parts move most.");
    fill(h, lines, "Task", "Raise the gain of `Lift` until the card is twice as bright.");
    fill(h, lines, "Hint 1", "Select `Lift` and find its gain.");
    fill(h, lines, "Closing question", "What happens to the wall?");
    fill(h, line, "Author", "Ada");
    fill(h, lines, "Credits", "All of it is mine.");
    tested(h);
    assert!(made(h).ready(), "{:#?}", made(h).test);
    export(h, file);
    assert!(matches!(h.state().library.dialog, Some(Dialog::Exported { .. })), "{:#?}", h.state().library.dialog);
}

#[test]
fn a_lesson_made_here_is_done_there() {
    let (here, there) = (temp("studio-author"), temp("studio-learner"));
    let file = here.join("lift-the-card.pslesson");
    let Some(mut learner) = with(&there, [1600.0, 900.0]) else { return };
    learner.state_mut().open_library(None);
    steps(&mut learner, 3);
    assert_eq!(learner.state().library_rows().len(), 14);
    learner.state_mut().library.on = false;

    let mut author = with(&here, [1600.0, 900.0]).unwrap();
    author.state_mut().send(json!({"cmd": "node.add", "type": "constant", "name": "Mine"}));
    settle(&mut author);
    let before = (author.state().session().comp().document(), author.state().session().rev());
    make(&mut author, &file);
    shoot(&mut author, "creator-exported");
    press(&mut author, "Done");
    shoot(&mut author, "creator");
    press(&mut author, "‹ Library");
    let s = author.state();
    assert!(s.studio.is_none() && s.library.on && s.library.shelf == Shelf::Drafts);
    assert_eq!(before, (s.session().comp().document(), s.session().rev()), "the author's comp is untouched");

    // The other ProtoStar has been running all along.
    learner.state_mut().send(json!({"cmd": "node.add", "type": "noise", "name": "Theirs"}));
    let theirs = learner.state().session().comp().document();
    review(&mut learner, &file);
    press(&mut learner, "Install lesson");
    press(&mut learner, "All lessons, 15");
    assert_eq!(learner.state().library_rows().len(), 15);
    assert_eq!(learner.state().session().comp().document(), theirs);
    let id = learner.state().library_rows()[14].id.clone();
    learner.state_mut().open_library(Some(id.clone()));
    steps(&mut learner, 3);
    press(&mut learner, "Open lesson");
    settle(&mut learner);
    learner.state_mut().check_lesson();
    assert!(!learner.state().learn.done.contains(&id), "the start doesn't pass");
    // Another way to the same picture: the colours, not the gain.
    set(&mut learner, "Wall", "colour", json!([0.2, 0.2, 0.2, 1.0]));
    set(&mut learner, "Card", "colour", json!([0.4, 0.4, 0.4, 1.0]));
    learner.state_mut().check_lesson();
    assert!(learner.state().learn.done.contains(&id), "{:#?}", learner.state().lesson.as_ref().unwrap().checked);
    let work = there.join("my try.comp");
    learner.state_mut().send(json!({"cmd": "session.save_as", "path": work})).unwrap();
    drop(learner);

    // After a restart it is there, and done.
    let mut learner = with(&there, [1600.0, 900.0]).unwrap();
    learner.state_mut().open_library(Some(id.clone()));
    steps(&mut learner, 3);
    let c = learner.state().library_picked().unwrap().clone();
    assert_eq!((c.id.as_str(), c.version.as_str(), &c.done), (id.as_str(), "1.0.0", &Done::Yes));

    // A correction is the next edition.
    press(&mut author, "Edit draft");
    fill(&mut author, Role::MultilineTextInput, "Hint 1", "Select `Lift`. Gain is in Properties.");
    tested(&mut author);
    assert!(made(&author).ready(), "{:#?}", made(&author).test);
    assert_eq!(made(&author).draft.version, "1.0.1");
    let next = here.join("lift-the-card-1.0.1.pslesson");
    export(&mut author, &next);
    press(&mut author, "Done");
    review(&mut learner, &next);
    press(&mut learner, "Update lesson");
    assert!(learner.state().library.dialog.is_none(), "{:#?}", learner.state().library.dialog);
    let c = learner.state().library_picked().unwrap().clone();
    assert_eq!((c.version.as_str(), &c.done), ("1.0.1", &Done::Before("1.0.0".into())));

    // Removed, and the learner's own work stays.
    press(&mut learner, "More");
    press(&mut learner, "Remove…");
    press(&mut learner, "Remove");
    press(&mut learner, "All lessons, 14");
    assert!(work.is_file());
    learner.state_mut().send(json!({"cmd": "session.open", "path": work})).unwrap();
    assert!(learner.state().session().comp().graph.nodes.values().any(|n| n.name == "Lift"));
    // Every built-in lesson still opens.
    for l in protostar_commands::lessons::LESSONS.iter() {
        learner.state_mut().open_lesson(l.id);
        assert_eq!(learner.state().lesson.as_ref().map(|o| o.id.as_str()), Some(l.id));
    }
}

/// The Creator on a template, at a size.
fn on_template(name: &str, size: [f32; 2]) -> Option<(Window, PathBuf)> {
    let dir = temp(name);
    let mut h = with(&dir, size)?;
    h.state_mut().open_library(None);
    steps(&mut h, 3);
    press(&mut h, "Create lesson");
    until(&mut h, "the pictures", |h| !h.state().learn.pictures.busy());
    shoot(&mut h, &format!("{name}-begin"));
    press(&mut h, "Light spilling from a sign");
    settle(&mut h);
    measured(&mut h);
    Some((h, dir))
}

#[test]
fn a_template_is_tried_as_a_learner_and_changes_nothing() {
    let Some((mut h, dir)) = on_template("creator-template", [1366.0, 768.0]) else { return };
    shoot(&mut h, "creator-1366");
    assert!(made(&h).draft.author.is_empty(), "its author is who makes it");
    tested(&mut h);
    assert!(matches!(made(&h).test, Test::Failed { .. }), "a lesson has an author");
    assert!(has(&h, "Say who made it"));
    press(&mut h, "Go to Author");
    shoot(&mut h, "creator-lacks");
    fill(&mut h, Role::TextInput, "Author", "Ada");
    // As a learner: the checks work, and the draft stays as it is.
    press(&mut h, "As a learner stage");
    settle(&mut h);
    until(&mut h, "the pictures", |h| !h.state().learn.pictures.busy());
    shoot(&mut h, "creator-learner");
    let draft = made(&h).draft.clone();
    assert_eq!(made(&h).stage, Stage::Learner);
    h.state_mut().check_lesson();
    assert!(h.state().learn.done.is_empty());
    let a = draft.answer.clone();
    for s in &a {
        set(&mut h, &s.node, &s.param, json!(s.value));
    }
    h.state_mut().check_lesson();
    assert_eq!(h.state().learn.done.len(), 1);
    steps(&mut h, 3);
    assert_eq!(made(&h).draft, draft);
    press(&mut h, "Start stage");
    tested(&mut h);
    assert!(made(&h).ready(), "{:#?}", made(&h).test);
    // Any change wants another test.
    fill(&mut h, Role::TextInput, "Title", "Another name");
    assert!(!made(&h).ready());
    // Kept by itself, and nothing learnt from trying one's own lesson.
    until(&mut h, "the draft is kept", |h| made(h).saved());
    press(&mut h, "‹ Library");
    let kept = h.state().session().lesson_library();
    assert_eq!(kept.drafts()[0].draft.title, "Another name");
    assert!(kept.progress().lessons.is_empty());
    assert!(dir.join("lessons/drafts").is_dir());
}

#[test]
fn what_a_lesson_cannot_hold_is_said_and_left_out() {
    let Some((mut h, _)) = on_template("creator-refuses", [1600.0, 900.0]) else { return };
    let before = made(&h).draft.comp.clone();
    h.state_mut().send(json!({"cmd": "node.add", "type": "transform", "name": "Mover"}));
    steps(&mut h, 3);
    assert!(has(&h, "This isn’t in the lesson yet") && has(&h, "Mover is a Transform"));
    assert_eq!(made(&h).draft.comp, before);
    shoot(&mut h, "creator-refuses");
    h.key_press_modifiers(CTRL, Key::Z);
    steps(&mut h, 4);
    assert!(made(&h).refused.is_empty() && !has(&h, "This isn’t in the lesson yet"));
    // A new name is followed through the lesson.
    h.state_mut().send(json!({"cmd": "node.rename", "node": "SignGlow", "name": "Halo"}));
    steps(&mut h, 3);
    let d = &made(&h).draft;
    assert!(d.nodes().contains(&"Halo".to_owned()));
    assert!(d.answer.iter().all(|s| s.node == "Halo") && d.checks.iter().all(|c| c.node == "Halo"), "{d:#?}");
    assert!(!d.json().to_string().contains("SignGlow"), "{:#}", d.json());
    // An answer is settings alone.
    press(&mut h, "Change the answer");
    let answer = made(&h).draft.answer.clone();
    h.state_mut().send(json!({"cmd": "node.add", "type": "blur", "name": "Extra"}));
    steps(&mut h, 3);
    assert!(has(&h, "Extra isn't in the start"));
    assert_eq!(made(&h).draft.answer, answer);
    // Files, recipes and workspaces wait.
    h.key_press_modifiers(CTRL, Key::N);
    h.state_mut().use_layout("Motion");
    steps(&mut h, 3);
    assert!(h.state().studio.is_some());
}

#[test]
fn a_check_is_moved_resized_and_given_limits() {
    let Some((mut h, _)) = on_template("creator-checks", [1920.0, 1080.0]) else { return };
    let n = made(&h).draft.checks.len();
    let area = made(&h).draft.checks[0].area;
    let [x0, y0, x1, y1] = area.map(f64::from);
    let mid = [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
    draw(&mut h, mid, [mid[0] + 40.0, mid[1] + 30.0]);
    let moved = made(&h).draft.checks[0].area;
    assert_eq!((moved[2] - moved[0], moved[3] - moved[1]), (area[2] - area[0], area[3] - area[1]));
    assert!(moved[0].abs_diff(area[0] + 40) < 4 && moved[1].abs_diff(area[1] + 30) < 4, "{area:?} {moved:?}");
    let corner = [f64::from(moved[2]), f64::from(moved[3])];
    draw(&mut h, corner, [corner[0] + 20.0, corner[1] + 20.0]);
    let grown = made(&h).draft.checks[0].area;
    assert!(grown[2] > moved[2] && grown[3] > moved[3] && grown[..2] == moved[..2], "{moved:?} {grown:?}");
    measured(&mut h);
    shoot(&mut h, "creator-1920");
    // Esc gives up drawing.
    press(&mut h, "Draw a check");
    shoot(&mut h, "creator-drawing");
    h.key_press(Key::Escape);
    steps(&mut h, 3);
    assert!(!made(&h).drawing.on);
    assert_eq!(made(&h).draft.checks.len(), n);
    press(&mut h, "Remove this check");
    assert_eq!(made(&h).draft.checks.len(), n - 1);
}

#[test]
fn a_draft_changed_elsewhere_is_never_written_over() {
    let Some((mut h, _)) = on_template("creator-two", [1600.0, 900.0]) else { return };
    h.state_mut().send(json!({"cmd": "param.set", "node": "SignGlow", "param": "size", "value": 41.0}));
    until(&mut h, "the draft is kept", |h| made(h).saved());
    let id = made(&h).draft.id.clone();
    let library = h.state().session().lesson_library().clone();
    let kept = library.draft(&id).unwrap();
    let mut other = kept.draft.clone();
    other.title = "From elsewhere".into();
    library.save_draft(other, Some(kept.revision)).unwrap();
    fill(&mut h, Role::TextInput, "Title", "Mine");
    until(&mut h, "the refusal", |h| made(h).trouble.is_some());
    steps(&mut h, 3);
    assert!(has(&h, "changed in another ProtoStar"));
    assert_eq!(library.draft(&id).unwrap().draft.title, "From elsewhere");
    shoot(&mut h, "creator-conflict");
    press(&mut h, "Keep mine");
    assert_eq!(library.draft(&id).unwrap().draft.title, "Mine");
    assert!(made(&h).trouble.is_none());
}

#[test]
fn the_artists_comp_becomes_a_lesson_and_waits_unchanged() {
    use std::io::{BufRead, BufReader, Write};
    let dir = temp("creator-comp");
    let file = dir.join("control.json");
    let options = Options { lessons: Some(dir.join("lessons")), control: Some(file.clone()), ..Options::default() };
    let Some(mut h) = started(options, [1600.0, 900.0]) else { return };
    let app = h.state_mut();
    app.send(json!({"cmd": "node.add", "type": "noise", "name": "Fog"}));
    app.send(json!({"cmd": "node.add", "type": "blur", "name": "Soft", "inputs": {"in": "Fog"}}));
    app.send(json!({"cmd": "viewer.set_slot", "slot": "1", "node": "Soft"}));
    app.frame = 1003.0;
    settle(&mut h);
    h.state_mut().open_library(None);
    steps(&mut h, 3);
    // One thing it has that a lesson can't hold is named before anything.
    h.state_mut().send(json!({"cmd": "node.add", "type": "transform", "name": "Mover"}));
    press(&mut h, "Create lesson");
    press(&mut h, "Use my open comp");
    assert!(h.state().studio.is_none() && has(&h, "Mover is a Transform"));
    shoot(&mut h, "creator-comp-refused");
    h.state_mut().send(json!({"cmd": "undo"}));
    let before = (h.state().session().comp().document(), h.state().frame, h.state().session().log().0.len());
    press(&mut h, "Use my open comp");
    assert!(h.state().studio.is_some(), "{:#?}", h.state().library.dialog);
    settle(&mut h);
    let mut nodes = made(&h).draft.nodes();
    nodes.sort();
    assert_eq!(nodes, ["Fog", "Soft"]);
    set(&mut h, "Soft", "size", json!([30.0, 30.0]));

    // A script sees the artist's comp, and can't change it meanwhile.
    let line = protostar_mcp::control::attach_named(&file, protostar_mcp::control::PYTHON).unwrap();
    line.get_ref().set_read_timeout(Some(std::time::Duration::from_millis(5))).unwrap();
    let mut line: BufReader<_> = line;
    let mut ask = |h: &mut Window, request: Json| -> Json {
        writeln!(line.get_mut(), "{request}").unwrap();
        let mut text = String::new();
        until(h, "the answer", |_| line.read_line(&mut text).is_ok_and(|n| n > 0) || text.ends_with('\n'));
        serde_json::from_str(&text).unwrap()
    };
    let v = ask(&mut h, json!({"cmd": "param.get", "node": "Soft", "param": "size"}));
    assert_ne!(v["result"]["value"]["const"], json!([30.0, 30.0]), "{v}");
    let v = ask(&mut h, json!({"cmd": "node.add", "type": "constant", "name": "Sneaky"}));
    assert!(v["error"]["message"].as_str().unwrap().contains("making a lesson"), "{v}");

    press(&mut h, "‹ Library");
    let s = h.state();
    assert_eq!(before, (s.session().comp().document(), s.frame, s.session().log().0.len()));
    let v = ask(&mut h, json!({"cmd": "node.add", "type": "constant", "name": "Later"}));
    assert_eq!(v["ok"], json!(true), "{v}");
}

#[test]
fn help_with_the_words_is_asked_about_and_read_first() {
    let claude = Claude::start(|_, _| Reply::Say(vec![text("Look at the bricks above `Sign`.")], "end_turn"));
    let dir = temp("creator-help");
    let options = Options { lessons: Some(dir.join("lessons")), assistant: claude.service(), ..Options::default() };
    let Some(mut h) = started(options, [1600.0, 900.0]) else { return };
    h.state_mut().open_library(None);
    steps(&mut h, 3);
    press(&mut h, "Create lesson");
    press(&mut h, "Light spilling from a sign");
    settle(&mut h);
    let before = made(&h).draft.clone();
    let wanted = |h: &mut Window| {
        let field = h.get_by_role_and_label(Role::MultilineTextInput, "Hint 1");
        field.scroll_to_me();
        steps(h, 3);
        // The button on the field's own row, just above it.
        let top = h.get_by_role_and_label(Role::MultilineTextInput, "Hint 1").rect().top();
        let all = h.get_all_by_role_and_label(Role::Button, "Suggest").filter(|b| b.rect().bottom() <= top + 2.0);
        all.max_by(|a, b| a.rect().top().total_cmp(&b.rect().top())).unwrap().click();
        steps(h, 3);
        until(h, "the key", |h| h.state().assistant.key.is_some());
    };
    wanted(&mut h);
    assert!(has(&h, "at most") && claude.got().is_empty(), "nothing is sent before the author agrees");
    shoot(&mut h, "creator-help");
    press(&mut h, "Cancel");
    assert!(claude.got().is_empty());
    wanted(&mut h);
    press(&mut h, "Send");
    until(&mut h, "the words", |h| has(h, "Look at the bricks above"));
    until(&mut h, "the end", |h| h.query_by_role_and_label(Role::Button, "Use it").is_some());
    shoot(&mut h, "creator-help-wrote");
    assert_eq!(made(&h).draft.hints, before.hints, "what it wrote is read before it is used");
    press(&mut h, "Use it");
    assert_eq!(made(&h).draft.hints[0], "Look at the bricks above `Sign`.");
    let body = claude.got()[0].body.clone();
    assert_eq!(body["tools"], json!([]), "it can do nothing but write");
    assert!(body["messages"].to_string().contains("Write this part: Hint 1."));
}
