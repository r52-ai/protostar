// SPDX-License-Identifier: MIT OR Apache-2.0
//! The lesson library on screen (lesson-library.md, Library): browsing it,
//! reviewing and installing a file, doing the lesson, and what is kept.

mod common;

use std::path::{Path, PathBuf};

use common::{settle, shoot, started, steps, temp, until};
use egui::Key;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use protostar_app::library::{Dialog, Done, Shelf};
use protostar_app::{App, Options};
use serde_json::{Value as Json, json};

const ID: &str = "lesson.8aac74c1-117d-4895-b73b-94a719e62307";

fn neon() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../design/ux/lesson-library/neon.pslesson")
}

/// The neon lesson as another edition.
fn edition(dir: &Path, version: &str) -> PathBuf {
    let mut v: Json = serde_json::from_str(&std::fs::read_to_string(neon()).unwrap()).unwrap();
    v["version"] = json!(version);
    v["plan"]["hints"][1] = json!("Raise the gain in small steps.");
    let path = dir.join(format!("neon-{version}.pslesson"));
    std::fs::write(&path, v.to_string()).unwrap();
    path
}

fn with(dir: &Path, size: [f32; 2]) -> Option<Harness<'static, App>> {
    started(Options { lessons: Some(dir.join("lessons")), ..Options::default() }, size)
}

fn press(h: &mut Harness<'static, App>, label: &str) {
    h.get_by_role_and_label(Role::Button, label).click();
    steps(h, 3);
}

fn has(h: &Harness<'static, App>, label: &str) -> bool {
    h.query_all_by_label_contains(label).next().is_some()
}

/// Until the pictures in view are made.
fn pictures(h: &mut Harness<'static, App>) {
    until(h, "the pictures", |h| !h.state().learn.pictures.busy());
}

fn review(h: &mut Harness<'static, App>, path: &Path) {
    h.state_mut().review_lesson(path);
    until(h, "the review", |h| !h.state().reviewing());
    pictures(h);
}

#[test]
fn the_library_is_browsed_over_the_comp() {
    let dir = temp("library-browse");
    let Some(mut h) = with(&dir, [1600.0, 900.0]) else { return };
    h.state_mut().send(json!({"cmd": "node.add", "type": "constant", "name": "Mine"}));
    settle(&mut h);
    let before = (h.state().session().comp().document(), h.state().session().rev());
    press(&mut h, "Lessons");
    press(&mut h, "Library");
    pictures(&mut h);
    assert!(h.state().library.on);
    assert_eq!(h.state().library_rows().len(), 14);
    assert!(has(&h, "What compositing is"));
    shoot(&mut h, "library");
    // Search and filters.
    h.state_mut().library.query = "glow".into();
    steps(&mut h, 3);
    let found = h.state().library_rows().len();
    assert!((1..14).contains(&found), "{found}");
    h.state_mut().library.query = "zebra".into();
    steps(&mut h, 3);
    assert!(has(&h, "No matches"));
    h.key_press(Key::Escape);
    steps(&mut h, 3);
    assert!(h.state().library.query.is_empty() && h.state().library.on, "Esc clears the search first");
    // The arrows pick, and no key reaches the comp.
    h.key_press(Key::ArrowRight);
    steps(&mut h, 3);
    assert_eq!(h.state().library_picked().unwrap().id, "what-compositing-is");
    h.key_press(Key::ArrowRight);
    h.key_press(Key::Delete);
    h.key_press(Key::B);
    steps(&mut h, 3);
    assert_eq!(h.state().library_picked().unwrap().id, "pixels-are-light");
    press(&mut h, "Start");
    shoot(&mut h, "library-start");
    press(&mut h, "Drafts, 0");
    assert!(has(&h, "Create a lesson to start your first draft"));
    assert_eq!(before, (h.state().session().comp().document(), h.state().session().rev()));
    // A workspace goes back to the comp.
    press(&mut h, "Focus workspace");
    assert!(!h.state().library.on);
    assert_eq!(before.0, h.state().session().comp().document());
}

#[test]
fn a_file_is_reviewed_installed_done_updated_and_removed() {
    let dir = temp("library-life");
    let Some(mut h) = with(&dir, [1600.0, 900.0]) else { return };
    h.state_mut().send(json!({"cmd": "node.add", "type": "constant", "name": "Mine"}));
    settle(&mut h);
    let before = h.state().session().comp().document();
    review(&mut h, &neon());
    shoot(&mut h, "library-review");
    assert!(has(&h, "author unverified") && has(&h, "Its start fails, and its answer passes"));
    assert_eq!(h.state().library.cards.len(), 14, "a review installs nothing");
    press(&mut h, "Install lesson");
    pictures(&mut h);
    shoot(&mut h, "library-installed");
    assert_eq!(h.state().library_picked().unwrap().id, ID);
    assert_eq!(h.state().session().comp().document(), before);
    press(&mut h, "All lessons, 15");
    assert_eq!(h.state().library_rows().len(), 15);

    // Opened, done, and ticked.
    h.state_mut().open_library(Some(ID.into()));
    steps(&mut h, 3);
    press(&mut h, "Open lesson");
    settle(&mut h);
    let s = h.state();
    assert!(!s.library.on && s.learn.on);
    assert_eq!(s.lesson.as_ref().unwrap().id, ID);
    pictures(&mut h);
    shoot(&mut h, "library-lesson");
    h.state_mut().send(json!({"cmd": "param.set", "node": "SignGlow", "param": "gain", "value": 0.9}));
    h.state_mut().check_lesson();
    settle(&mut h);
    assert!(h.state().learn.done.contains(ID));

    // The next edition has a tick of its own, and the open one stays.
    review(&mut h, &edition(&dir, "1.1.0"));
    shoot(&mut h, "library-update");
    press(&mut h, "Update lesson");
    let c = h.state().library_picked().unwrap().clone();
    assert_eq!((c.version.as_str(), &c.done), ("1.1.0", &Done::Before("1.0.0".into())));
    assert_eq!(c.others, ["1.0.0"]);
    let open = h.state().lesson.as_ref().unwrap().edition.version().unwrap().to_string();
    assert_eq!(open, "1.0.0");
    press(&mut h, "More");
    press(&mut h, "Use edition 1.0.0");
    assert_eq!(h.state().library_picked().unwrap().done, Done::Yes);

    // Removed, with a question first.
    press(&mut h, "More");
    press(&mut h, "Remove…");
    shoot(&mut h, "library-remove");
    press(&mut h, "Cancel");
    assert_eq!(h.state().library.cards.len(), 15);
    press(&mut h, "More");
    press(&mut h, "Remove…");
    press(&mut h, "Remove");
    steps(&mut h, 2);
    assert_eq!(h.state().library.cards.len(), 14);
    assert!(h.state().lesson.is_some(), "the open lesson stays open");
}

#[test]
fn a_bad_file_says_why_and_changes_nothing() {
    let dir = temp("library-bad");
    let Some(mut h) = with(&dir, [1366.0, 768.0]) else { return };
    let bad = std::fs::read_to_string(neon()).unwrap().replace("\"type\": \"noise\"", "\"type\": \"read\"");
    let path = dir.join("bad.pslesson");
    std::fs::write(&path, bad).unwrap();
    review(&mut h, &path);
    shoot(&mut h, "library-refused");
    assert!(has(&h, "This lesson can’t be used") && has(&h, "Lessons can't use"));
    press(&mut h, "Close");
    assert!(h.state().library.dialog.is_none());
    assert_eq!(h.state().library.cards.len(), 14);
    assert!(!dir.join("lessons").exists());
    // Typed paths, and the shelf for what is installed.
    press(&mut h, "Import lesson");
    h.get_by_role_and_label(Role::TextInput, "Path").type_text(&neon().to_string_lossy());
    h.step();
    press(&mut h, "Open");
    until(&mut h, "the review", |h| !h.state().reviewing());
    pictures(&mut h);
    steps(&mut h, 3);
    assert!(matches!(h.state().library.dialog, Some(Dialog::Review(_))));
    press(&mut h, "Install lesson");
    assert_eq!(h.state().library.shelf, Shelf::Installed);
    let content = std::fs::read_dir(dir.join("lessons/editions")).unwrap().next().unwrap().unwrap().path();
    std::fs::write(&content, "{}").unwrap();
    h.state_mut().session().lesson_library().refresh();
    press(&mut h, "Check the library");
    assert!(has(&h, "damaged"));
    shoot(&mut h, "library-damaged");
}

#[test]
fn a_saved_try_goes_on_after_a_restart() {
    let dir = temp("library-restart");
    let comp = dir.join("try.comp");
    {
        let Some(mut h) = with(&dir, [1366.0, 768.0]) else { return };
        review(&mut h, &neon());
        press(&mut h, "Install lesson");
        press(&mut h, "Open lesson");
        settle(&mut h);
        press(&mut h, "Next");
        h.state_mut().send(json!({"cmd": "session.save_as", "path": comp}));
        steps(&mut h, 2);
    }
    let Some(mut h) = with(&dir, [1024.0, 768.0]) else { return };
    h.state_mut().send(json!({"cmd": "session.open", "path": comp}));
    settle(&mut h);
    let l = h.state().lesson.clone().expect("the lesson goes on");
    assert_eq!((l.id.as_str(), l.page), (ID, 1));
    h.state_mut().open_library(None);
    steps(&mut h, 2);
    pictures(&mut h);
    shoot(&mut h, "library-1024");
    assert_eq!(h.state().library.cards.iter().find(|c| c.id == ID).unwrap().done, Done::Started);
}
