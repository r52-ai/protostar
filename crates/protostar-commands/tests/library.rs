// SPDX-License-Identifier: MIT OR Apache-2.0
//! The lesson library (ADR 0063, lesson-library.md): a file from anyone is
//! read strictly, tried on its own, installed into a folder of the learner's
//! and done, while the open comp and the good library stay as they were.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use protostar_commands::library::draft::{Draft, TEMPLATES, may_remix};
use protostar_commands::library::{Package, Version, package, proof, sha256};
use protostar_commands::{Device, Session};
use serde_json::{Value as Json, json};

const NEON: &str = include_str!("../../../design/ux/lesson-library/neon.pslesson");
const ID: &str = "lesson.8aac74c1-117d-4895-b73b-94a719e62307";

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("protostar-library-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A session over the library in `folder`: another ProtoStar, as far as the
/// files can tell.
fn session(folder: &Path) -> Session {
    let mut s = Session::new(protostar_nodes::registry_with(&[]).unwrap());
    s.set_device(Device::Cpu);
    s.keep_lessons_in(Some(folder.join("library")));
    s
}

fn ok(s: &mut Session, r: Json) -> Json {
    let reply = s.handle(r.clone(), "ui");
    assert_eq!(reply["ok"], json!(true), "{r}: {reply}");
    reply["result"].clone()
}

fn no(s: &mut Session, r: Json) -> Json {
    let reply = s.handle(r.clone(), "ui");
    assert_eq!(reply["ok"], json!(false), "{r}: {reply}");
    reply["error"].clone()
}

fn neon() -> Json {
    serde_json::from_str(NEON).unwrap()
}

/// Writes a lesson and gives its path and digest.
fn write(dir: &Path, name: &str, lesson: &Json) -> (String, String) {
    let text = serde_json::to_string_pretty(lesson).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, &text).unwrap();
    (path.to_string_lossy().into_owned(), sha256::hex(text.as_bytes()))
}

fn install(s: &mut Session, path: &str, digest: &str, replaces: Option<&str>) -> Json {
    ok(s, json!({"cmd": "lesson.install", "path": path, "digest": digest, "replaces": replaces}))
}

/// The neon lesson as a later edition, with another hint.
fn corrected(version: &str) -> Json {
    let mut v = neon();
    v["version"] = json!(version);
    v["plan"]["hints"][1] = json!(format!("The hint of {version}."));
    v
}

fn troubles(v: &Json) -> String {
    let text = serde_json::to_string(v).unwrap();
    match Package::read(text.as_bytes()) {
        Ok(_) => String::new(),
        Err(t) => t.iter().map(|t| format!("{}: {}", t.at, t.text)).collect::<Vec<_>>().join("\n"),
    }
}

#[test]
fn the_sample_reads_and_its_checks_hold() {
    let p = Package::read(NEON.as_bytes()).unwrap();
    assert_eq!((p.id.as_str(), p.version), (ID, Version::FIRST));
    assert_eq!(p.digest, sha256::hex(NEON.as_bytes()));
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);
    let found = proof::prove(&p, &protostar_engine::Stop::new()).unwrap();
    assert!(found.holds(), "{:?}", found.troubles);
    assert_eq!((&found.start["done"], &found.answer["done"]), (&json!(false), &json!(true)));
    let pic = proof::picture(&p, "after.jpg", 320).unwrap();
    assert_eq!((&pic["width"], &pic["height"]), (&json!(320), &json!(180)));
    assert_ne!(pic["png"], proof::picture(&p, "before.jpg", 320).unwrap()["png"]);
}

#[test]
fn every_template_is_a_lesson_that_works_and_survives_being_a_draft() {
    for t in TEMPLATES {
        let p = t.package().unwrap_or_else(|e| panic!("{}: {e}", t.id));
        assert!(p.warnings.is_empty(), "{}: {:?}", t.id, p.warnings);
        let found = proof::prove(&p, &protostar_engine::Stop::new()).unwrap();
        assert!(found.holds(), "{}: {:?}\n{}\n{}", t.id, found.troubles, found.start, found.answer);
        let again = Draft::of(&p).package().unwrap_or_else(|e| panic!("{}: {e:?}", t.id));
        assert_eq!(again.markdown, p.markdown, "{}", t.id);
        assert_eq!(again.steps, p.steps);
        let d = Draft::from_template(&t).unwrap();
        assert!(d.id != p.id && d.author.is_empty() && d.based_on.is_none());
        assert_eq!(d.lacks().len(), 1, "only the author is missing: {:?}", d.lacks());
    }
}

#[test]
fn a_file_that_isnt_a_lesson_is_refused_with_where_and_why() {
    let read = |b: &[u8]| Package::read(b).unwrap_err()[0].text.clone();
    assert!(read(b"not json").contains("doesn't read"));
    assert!(read(b"\xff\xfe{}").contains("UTF-8"));
    assert!(read(&vec![b' '; package::MAX_BYTES + 1]).contains("over 1 MiB"));
    assert!(read(NEON.replace("\"gain\": 0,", "\"gain\": 0, \"gain\": 1,").as_bytes()).contains("given twice"));
    assert!(read(format!("{NEON} {{}}").as_bytes()).contains("doesn't read"));
    let deep = NEON.replace("\"gain\": 0,", &format!("\"gain\": {}{},", "[".repeat(30), "]".repeat(30)));
    assert!(read(deep.as_bytes()).contains("deeper"));

    // Each change, and what is said of it.
    type Change = fn(&mut Json);
    let cases: &[(&str, Change)] = &[
        ("format: This isn't a ProtoStar lesson", |v| v["format"] = json!("other")),
        ("format_version: This ProtoStar reads", |v| v["format_version"] = json!(2)),
        ("id: It isn't a lesson's id", |v| v["id"] = json!("lesson.../../evil")),
        ("id: It isn't a lesson's id", |v| v["id"] = json!("pixels-are-light")),
        ("id: It isn't a lesson's id", |v| v["id"] = json!(ID.to_uppercase())),
        ("version: An edition is three numbers", |v| v["version"] = json!("1.02.0")),
        ("version: An edition is three numbers", |v| v["version"] = json!("1.0")),
        ("author: It is empty", |v| v["author"] = json!("  ")),
        ("author: It has a letter that doesn't show", |v| v["author"] = json!("Proto\u{202e}ratS")),
        ("author: It has to be one line", |v| v["author"] = json!("a\nb")),
        ("script: A lesson has no such field", |v| v["script"] = json!("rm -rf")),
        ("plan.comp.expr: A lesson has no such field", |v| v["plan"]["comp"]["expr"] = json!(1)),
        ("plan.hints: It holds 0", |v| v["plan"]["hints"] = json!([])),
        ("guide, line", |v| v["guide"] = json!(v["guide"].as_str().unwrap().replace("A neon", "<img src=x> A neon"))),
        ("doesn't say what plan.task says", |v| v["plan"]["task"] = json!("Something else.")),
        ("Its title is", |v| v["plan"]["comp"]["label"] = json!("Official ProtoStar lesson")),
        ("about.app: The lesson needs ProtoStar 99.0.0", |v| v["about"] = json!({"app": "99.0.0"})),
        ("about.publisher: A lesson has no such field", |v| v["about"] = json!({"publisher": "ProtoStar"})),
        // Nodes.
        ("Lessons can't use \"read\"", |v| v["plan"]["comp"]["nodes"][0]["type"] = json!("read")),
        ("Lessons can't use \"protostar.write@1\"", |v| {
            v["plan"]["comp"]["nodes"][0]["type"] = json!("protostar.write@1");
        }),
        ("can't be set in a lesson", |v| {
            v["plan"]["comp"]["nodes"][1]["params"]["font_file"] = json!("//server/share/x.ttf");
        }),
        ("It isn't a plain value", |v| {
            v["plan"]["comp"]["nodes"][3]["params"]["gain"] = json!({"expr": "random(1)"});
        }),
        ("It isn't a plain value", |v| {
            v["plan"]["comp"]["nodes"][3]["params"]["gain"] = json!({"keys": [{"frame": 1, "value": 1}]});
        }),
        ("goes from 0 to 400 in a lesson", |v| v["plan"]["comp"]["nodes"][3]["params"]["size"] = json!(900)),
        ("takes a number", |v| v["plan"]["comp"]["nodes"][3]["params"]["size"] = json!("big")),
        ("isn't a setting of Glow", |v| v["plan"]["comp"]["nodes"][3]["params"]["nope"] = json!(1)),
        ("Two nodes are called Sign", |v| v["plan"]["comp"]["nodes"][0]["name"] = json!("Sign")),
        ("A node's name is letters", |v| v["plan"]["comp"]["nodes"][0]["name"] = json!("n_7f3a9c")),
        ("A node's name is letters", |v| v["plan"]["comp"]["nodes"][0]["name"] = json!("a:b")),
        ("It names no node", |v| v["plan"]["comp"]["nodes"][2]["inputs"]["a"] = json!("Nobody")),
        ("has no such input", |v| v["plan"]["comp"]["nodes"][2]["inputs"]["zz"] = json!("Sign")),
        // Wired in a loop.
        ("plan.comp.nodes:", |v| v["plan"]["comp"]["nodes"][2]["inputs"]["b"] = json!("SignGlow")),
        ("format.width: It is a whole number from 16 to 1920", |v| {
            v["plan"]["comp"]["settings"]["format"]["width"] = json!(100_000);
        }),
        ("frames.last", |v| v["plan"]["comp"]["settings"]["frames"]["last"] = json!(5000)),
        ("settings.colour: A lesson has no such field", |v| {
            v["plan"]["comp"]["settings"]["colour"] = json!({"config": "//x/y.ocio", "working": "a"});
        }),
        // Checks.
        ("isn't a region of the 960 by 540 picture", |v| v["plan"]["checks"][0]["box"] = json!([0, 0, 961, 10])),
        ("isn't a region", |v| v["plan"]["checks"][0]["box"] = json!([10, 10, 10, 20])),
        ("isn't a region", |v| v["plan"]["checks"][0]["box"] = json!([-5, 0, 10, 20])),
        ("It measures nothing", |v| {
            let o = v["plan"]["checks"][0].as_object_mut().unwrap();
            o.retain(|k, _| k != "min" && k != "max");
        }),
        ("Its min is above its max", |v| v["plan"]["checks"][0]["min"] = json!([10, 10, 10])),
        ("checks[0].within: It is a number", |v| v["plan"]["checks"][0]["within"] = json!(-1)),
        ("checks[0].node: The comp has no such node", |v| v["plan"]["checks"][0]["node"] = json!("Nobody")),
        ("checks[0].frame: It is a whole number from 1 to 24", |v| v["plan"]["checks"][0]["frame"] = json!(99)),
        // The answer is settings, and nothing else.
        ("An answer can only set parameters", |v| {
            v["plan"]["solution"][0] = json!({"cmd": "session.save_as", "path": "C:/x.comp"});
        }),
        ("solution[0].changeset: A lesson has no such field", |v| v["plan"]["solution"][0]["changeset"] = json!("cs")),
        ("is set twice", |v| {
            let step = v["plan"]["solution"][0].clone();
            v["plan"]["solution"].as_array_mut().unwrap().push(step);
        }),
        ("solution: It holds 0", |v| v["plan"]["solution"] = json!([])),
        // Pictures are described, never opened or made by requests.
        ("pictures[0].do: A lesson has no such field", |v| v["plan"]["pictures"][0]["do"] = json!([{"cmd": "undo"}])),
        ("It is a name such as before.jpg", |v| v["plan"]["pictures"][0]["file"] = json!("../../before.jpg")),
        ("It is a name such as before.jpg", |v| v["plan"]["pictures"][0]["file"] = json!("C:before.jpg")),
        ("It shows before.jpg, which plan.pictures doesn't make", |v| {
            v["plan"]["pictures"].as_array_mut().unwrap().remove(0);
        }),
    ];
    for (i, (want, change)) in cases.iter().enumerate() {
        let mut v = neon();
        change(&mut v);
        let said = troubles(&v);
        assert!(said.contains(want), "case {i}: wanted {want:?}, got {said:?}");
    }
    assert_eq!(troubles(&neon()), "");
    // As many troubles as anyone can read, however many there are.
    let mut v = neon();
    for i in 0..2000 {
        v[format!("x{i}")] = json!(1);
    }
    assert!(Package::read(v.to_string().as_bytes()).unwrap_err().len() <= 40);
}

#[test]
fn a_lesson_whose_checks_dont_tell_is_not_sound() {
    let prove = |change: fn(&mut Json)| {
        let mut v = neon();
        change(&mut v);
        let p = Package::read(v.to_string().as_bytes()).unwrap_or_else(|t| panic!("{t:?}"));
        let found = proof::prove(&p, &protostar_engine::Stop::new()).unwrap();
        found.troubles.iter().map(|t| format!("{}: {}", t.at, t.text)).collect::<Vec<_>>().join("\n")
    };
    assert!(prove(|v| v["plan"]["comp"]["nodes"][3]["params"]["gain"] = json!(1)).contains("start already passes"));
    assert!(prove(|v| v["plan"]["solution"][0]["value"] = json!(0.01)).contains("checks[0]: The answer doesn't pass"));
    let idle = prove(|v| {
        let step = json!({"cmd": "param.set", "node": "SignGlow", "param": "knee", "value": 0.3});
        v["plan"]["solution"].as_array_mut().unwrap().push(step);
    });
    assert!(idle.contains("solution[1]: The checks pass without setting SignGlow.knee"), "{idle}");
    // Stopping says nothing of the lesson.
    let p = Package::read(NEON.as_bytes()).unwrap();
    let stop = protostar_engine::Stop::new();
    stop.stop();
    assert!(proof::prove(&p, &stop).unwrap_err().message.contains("was stopped"));
}

#[test]
fn a_lesson_is_reviewed_installed_done_updated_and_removed() {
    let dir = temp("life");
    let (path, digest) = write(&dir, "neon.pslesson", &neon());
    let mut s = session(&dir);
    // Another ProtoStar, running all along.
    let mut other = session(&dir);
    assert_eq!(ok(&mut other, json!({"cmd": "lesson.list"})).as_array().unwrap().len(), 14);

    // A comp with unsaved work is open through all of it.
    ok(&mut s, json!({"cmd": "node.add", "type": "constant", "name": "Mine"}));
    let before = (s.comp().document(), s.rev());
    let seen = ok(&mut s, json!({"cmd": "lesson.inspect", "path": path}));
    assert_eq!(
        (&seen["ok"], &seen["lesson"]["digest"], &seen["installed"]),
        (&json!(true), &json!(digest), &Json::Null)
    );
    assert!(!dir.join("library").exists(), "looking writes nothing");
    let tried = ok(&mut s, json!({"cmd": "lesson.validate", "path": path, "pictures": true}));
    assert_eq!(
        (&tried["ok"], &tried["start"]["done"], &tried["answer"]["done"]),
        (&json!(true), &json!(false), &json!(true))
    );
    assert_eq!(tried["pictures"].as_array().unwrap().len(), 2);
    assert_eq!(install(&mut s, &path, &digest, None)["change"], json!("installed"));
    assert_eq!(install(&mut s, &path, &digest, None)["change"], json!("unchanged"));
    assert_eq!(before, (s.comp().document(), s.rev()), "the open comp is as it was");

    // The other sees it at once, after the built-in ones.
    let list = ok(&mut other, json!({"cmd": "lesson.list"}));
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 15);
    assert_eq!(
        (&list[14]["id"], &list[14]["version"], &list[14]["origin"]),
        (&json!(ID), &json!("1.0.0"), &json!("installed"))
    );
    assert!(list[0].get("origin").is_none(), "a built-in one's row is as it was");

    // Opened, failed, and passed another way than the file's answer.
    let s = &mut other;
    let opened = ok(s, json!({"cmd": "lesson.open", "id": ID}));
    assert_eq!((&opened["lesson"]["version"], &opened["unsaved"]), (&json!("1.0.0"), &json!(false)));
    assert!(ok(s, json!({"cmd": "guide.get", "of": ID}))["markdown"].as_str().unwrap().starts_with("# Shape a neon"));
    let check = |s: &mut Session| ok(s, json!({"cmd": "lesson.check", "id": ID}))["done"].clone();
    assert_eq!(check(s), json!(false));
    assert_eq!(ok(s, json!({"cmd": "lesson.progress"})), json!({}));
    ok(s, json!({"cmd": "param.set", "node": "SignGlow", "param": "gain", "value": 0.8}));
    ok(s, json!({"cmd": "param.set", "node": "SignGlow", "param": "size", "value": 50}));
    assert_eq!(check(s), json!(true));
    ok(s, json!({"cmd": "lesson.note", "page": 2, "hints": 1}));
    let done = ok(s, json!({"cmd": "lesson.progress"}))[ID][&digest].clone();
    assert_eq!((&done["done"], &done["page"], &done["version"]), (&json!(true), &json!(2), &json!("1.0.0")));
    let comp = dir.join("try.comp");
    ok(s, json!({"cmd": "session.save_as", "path": comp}));

    // A corrected edition, installed elsewhere while this one is open.
    let mut s2 = session(&dir);
    let (path2, digest2) = write(&dir, "neon-2.pslesson", &corrected("1.0.1"));
    let seen = ok(&mut s2, json!({"cmd": "lesson.inspect", "path": path2}));
    assert_eq!((&seen["installed"]["version"], &seen["installed"]["this_is"]), (&json!("1.0.0"), &json!("newer")));
    let e = no(&mut s2, json!({"cmd": "lesson.install", "path": path2, "digest": digest2}));
    assert_eq!(e["code"], json!("stale_rev"), "replacing has to be meant: {e}");
    assert_eq!(install(&mut s2, &path2, &digest2, Some("1.0.0"))["change"], json!("updated"));
    // The open one stays at its edition; opening again gives the new one.
    assert!(!ok(s, json!({"cmd": "guide.get", "of": ID}))["version"].as_str().unwrap().ends_with('1'));
    assert_eq!(check(s), json!(true));
    let again = ok(&mut s2, json!({"cmd": "lesson.open", "id": ID}));
    assert_eq!(again["lesson"]["hints"][1], json!("The hint of 1.0.1."));
    // It isn't done on the new edition until it is done on it.
    let progress = ok(&mut s2, json!({"cmd": "lesson.progress"}));
    assert!(progress[ID].get(&digest2).is_none());

    // Back to the one before, and forward again.
    let go = |s: &mut Session, to: &str, from: &str| {
        ok(s, json!({"cmd": "lesson.activate", "id": ID, "version": to, "replaces": from}))["change"].clone()
    };
    assert_eq!(go(&mut s2, "1.0.0", "1.0.1"), json!("went back"));
    assert_eq!(
        no(&mut s2, json!({"cmd": "lesson.activate", "id": ID, "version": "1.0.1", "replaces": "1.0.1"}))["code"],
        json!("stale_rev")
    );
    assert_eq!(go(&mut s2, "1.0.1", "1.0.0"), json!("updated"));

    // The saved try still knows its edition after a restart.
    let mut s3 = session(&dir);
    let opened = ok(&mut s3, json!({"cmd": "session.open", "path": comp}));
    assert_eq!((&opened["attempt"]["version"], &opened["attempt"]["here"]), (&json!("1.0.0"), &json!(true)));
    let on = ok(&mut s3, json!({"cmd": "lesson.resume", "id": ID, "version": opened["attempt"]["digest"]}));
    assert_eq!(on["lesson"]["version"], json!("1.0.0"));
    assert_eq!(check(&mut s3), json!(true));

    // Removed: gone from the list, still there for who has it open, and the
    // learner's work and progress stay.
    ok(&mut s2, json!({"cmd": "lesson.remove", "id": ID, "version": "1.0.1"}));
    assert_eq!(ok(&mut s3, json!({"cmd": "lesson.list"})).as_array().unwrap().len(), 14);
    assert_eq!(check(&mut s3), json!(true));
    assert!(comp.is_file());
    assert_eq!(ok(&mut s2, json!({"cmd": "lesson.progress"}))[ID][&digest]["done"], json!(true));
    let opened = ok(&mut s2, json!({"cmd": "session.open", "path": comp}));
    assert_eq!(opened["attempt"]["here"], json!(false), "and says the lesson isn't here to go on with");
    assert_eq!(ok(&mut s2, json!({"cmd": "lesson.forget", "id": ID}))["had"], json!(true));
    assert_eq!(ok(&mut s2, json!({"cmd": "lesson.progress"})), json!({}));
    let left = std::fs::read_dir(dir.join("library/editions")).unwrap().count();
    assert_eq!(left, 0, "nothing names the editions any more");
}

#[test]
fn what_would_mislead_a_learner_is_refused() {
    let dir = temp("mislead");
    let mut s = session(&dir);
    let (path, digest) = write(&dir, "a.pslesson", &neon());
    // Changed after it was reviewed.
    let (_, other) = write(&dir, "a.pslesson", &corrected("1.0.0"));
    assert_ne!(digest, other);
    let e = no(&mut s, json!({"cmd": "lesson.install", "path": path, "digest": digest}));
    assert!(e["message"].as_str().unwrap().contains("isn't the one that was reviewed"), "{e}");
    assert_eq!(ok(&mut s, json!({"cmd": "lesson.list"})).as_array().unwrap().len(), 14);
    // The same edition with other contents.
    let (path, digest) = write(&dir, "a.pslesson", &neon());
    install(&mut s, &path, &digest, None);
    let (path2, digest2) = write(&dir, "b.pslesson", &corrected("1.0.0"));
    let seen = ok(&mut s, json!({"cmd": "lesson.inspect", "path": path2}));
    assert_eq!(seen["installed"]["this_is"], json!("conflict"));
    let e = no(&mut s, json!({"cmd": "lesson.install", "path": path2, "digest": digest2, "replaces": "1.0.0"}));
    assert_eq!(e["code"], json!("name_taken"), "{e}");
    // A lesson that can't be passed, or is passed already.
    let mut bad = corrected("1.1.0");
    bad["plan"]["comp"]["nodes"][3]["params"]["gain"] = json!(1);
    let (path3, digest3) = write(&dir, "c.pslesson", &bad);
    let tried = ok(&mut s, json!({"cmd": "lesson.validate", "path": path3}));
    assert_eq!(tried["ok"], json!(false));
    let e = no(&mut s, json!({"cmd": "lesson.install", "path": path3, "digest": digest3, "replaces": "1.0.0"}));
    assert!(e["message"].as_str().unwrap().contains("already passes"), "{e}");
    // One a catalogue vouches for isn't replaced by a file's say.
    let index = dir.join("library/index.json");
    let text = std::fs::read_to_string(&index).unwrap();
    std::fs::write(&index, text.replace("\"kind\": \"file\",", "\"kind\": \"file\", \"publisher\": \"Someone\","))
        .unwrap();
    let (path4, digest4) = write(&dir, "d.pslesson", &corrected("2.0.0"));
    let e = no(&mut s, json!({"cmd": "lesson.install", "path": path4, "digest": digest4, "replaces": "1.0.0"}));
    assert_eq!(e["code"], json!("not_allowed"), "{e}");
    // Files of other names, and folders, aren't read.
    for p in [dir.join("library/index.json"), dir.join("nowhere.pslesson"), dir.clone()] {
        no(&mut s, json!({"cmd": "lesson.inspect", "path": p}));
    }
}

#[test]
fn a_damaged_library_never_stops_the_built_in_lessons() {
    let dir = temp("damage");
    let (path, digest) = write(&dir, "a.pslesson", &neon());
    let count = |s: &mut Session| ok(s, json!({"cmd": "lesson.list"})).as_array().unwrap().len();
    let mut s = session(&dir);
    install(&mut s, &path, &digest, None);
    let content = dir.join(format!("library/editions/{digest}.pslesson"));

    // Its file changed: it isn't used, and importing it again mends it.
    std::fs::write(&content, NEON.replace("OPEN", "OPAN")).unwrap();
    let mut s = session(&dir);
    assert_eq!(count(&mut s), 14);
    assert!(no(&mut s, json!({"cmd": "lesson.open", "id": ID}))["message"].as_str().unwrap().contains("has changed"));
    let broken = ok(&mut s, json!({"cmd": "lesson.refresh"}))["broken"].clone();
    assert_eq!(broken[0]["id"], json!(ID));
    assert_eq!(install(&mut s, &path, &digest, Some("1.0.0"))["change"], json!("repaired"));
    s.lesson_library().refresh();
    assert_eq!(count(&mut s), 15);

    // Stopped between the two writes: the content is there and unnamed.
    let (path2, digest2) = write(&dir, "b.pslesson", &corrected("1.0.1"));
    std::fs::write(dir.join(format!("library/editions/{digest2}.pslesson")), b"half a fi").unwrap();
    let mut s = session(&dir);
    assert_eq!(ok(&mut s, json!({"cmd": "lesson.open", "id": ID}))["lesson"]["version"], json!("1.0.0"));
    install(&mut s, &path2, &digest2, Some("1.0.0"));
    assert_eq!(ok(&mut s, json!({"cmd": "lesson.open", "id": ID}))["lesson"]["version"], json!("1.0.1"));

    // The index cut short: the one before it serves, and is written over.
    let index = dir.join("library/index.json");
    let text = std::fs::read_to_string(&index).unwrap();
    std::fs::write(&index, &text[..text.len() / 2]).unwrap();
    let mut s = session(&dir);
    assert_eq!(count(&mut s), 15);
    assert!(s.lesson_library().catalogue().trouble.as_ref().unwrap().contains("damaged"));
    assert_eq!(ok(&mut s, json!({"cmd": "lesson.open", "id": ID}))["lesson"]["version"], json!("1.0.0"));
    install(&mut s, &path2, &digest2, Some("1.0.0"));
    assert!(session(&dir).lesson_library().catalogue().trouble.is_none());

    // An entry that names a file elsewhere names nothing.
    let text = std::fs::read_to_string(&index).unwrap();
    std::fs::write(&index, text.replace(&digest2, "../../../secret")).unwrap();
    let mut s = session(&dir);
    assert_eq!(count(&mut s), 14);
    assert_eq!(s.lesson_library().catalogue().broken.len(), 1);

    // A newer ProtoStar's index is neither used nor written over.
    std::fs::write(&index, r#"{"format": 99, "generation": 1, "lessons": {}}"#).unwrap();
    let mut s = session(&dir);
    assert_eq!(count(&mut s), 14);
    assert!(
        no(&mut s, json!({"cmd": "lesson.install", "path": path, "digest": digest}))["message"]
            .as_str()
            .unwrap()
            .contains("newer ProtoStar")
    );
    assert!(std::fs::read_to_string(&index).unwrap().contains("99"));
}

#[test]
fn only_the_learner_changes_their_library() {
    let dir = temp("who");
    let (path, digest) = write(&dir, "a.pslesson", &neon());
    let mut s = session(&dir);
    s.just_do_it = true;
    s.allow_writes = Some(true);
    let asks = [
        json!({"cmd": "lesson.inspect", "path": path}),
        json!({"cmd": "lesson.validate", "path": path}),
        json!({"cmd": "lesson.install", "path": path, "digest": digest}),
        json!({"cmd": "lesson.remove", "id": ID}),
        json!({"cmd": "lesson.draft_list"}),
        json!({"cmd": "lesson.draft_save", "draft": {"title": "x"}}),
        json!({"cmd": "lesson.progress"}),
        json!({"cmd": "lesson.export", "id": ID, "path": path}),
    ];
    for sender in ["mcp:someone", "cli", "python"] {
        for r in &asks {
            let reply = s.handle(r.clone(), sender);
            assert_eq!(reply["error"]["code"], json!("not_allowed"), "{sender} {r}: {reply}");
        }
        // What is everyone's still is.
        let reply = s.handle(json!({"cmd": "lesson.capture"}), sender);
        assert_eq!(reply["ok"], json!(true), "{reply}");
        assert_eq!(s.handle(json!({"cmd": "lesson.list"}), sender)["ok"], json!(true));
    }
    assert!(!dir.join("library").exists());
    s.allow_lessons = true;
    let reply = s.handle(asks[2].clone(), "mcp:someone");
    assert_eq!(reply["ok"], json!(true), "{reply}");
    // A session with no library says so.
    let mut none = Session::new(protostar_nodes::registry_with(&[]).unwrap());
    none.set_device(Device::Cpu);
    let e = no(&mut none, json!({"cmd": "lesson.install", "path": path, "digest": digest}));
    assert!(e["message"].as_str().unwrap().contains("keeps no lesson library"), "{e}");
    assert_eq!(ok(&mut none, json!({"cmd": "lesson.list"})).as_array().unwrap().len(), 14);
}

#[test]
fn a_lesson_is_made_from_a_comp_and_goes_on_to_its_next_edition() {
    let dir = temp("make");
    let mut s = session(&dir);
    // A comp with more in it than a lesson can hold.
    let nodes = json!([
        {"name": "Back", "type": "constant", "params": {"colour": [0.2, 0.2, 0.2, 1]}},
        {"name": "Blob", "type": "shape", "params": {"size": [200, 200]}},
        {"name": "Plate", "type": "read"},
        {"name": "Bright", "type": "grade", "inputs": {"in": "Blob"}},
        {"name": "Over", "type": "merge", "inputs": {"b": "Back", "a": "Bright"}},
    ]);
    ok(
        &mut s,
        json!({"cmd": "comp.set_settings", "format": {"width": 320, "height": 180, "aspect": 1}, "frames": {"first": 1, "last": 10}}),
    );
    let made = ok(&mut s, json!({"cmd": "graph.build", "nodes": nodes}))["nodes"].clone();
    let gain = json!({"expr": "frame / 10"});
    ok(
        &mut s,
        json!({"cmd": "param.set", "node": made["Bright"], "param": "gain", "value": {"split": [gain, {"const": 1}, {"const": 1}, {"const": 1}]}}),
    );
    let got = ok(&mut s, json!({"cmd": "lesson.capture"}));
    let said = got["troubles"].to_string();
    assert!(
        got["ok"] == json!(false) && said.contains("Plate is a Read") && said.contains("Gain of Bright is animated"),
        "{said}"
    );
    ok(&mut s, json!({"cmd": "node.remove", "nodes": [made["Plate"]]}));
    ok(&mut s, json!({"cmd": "param.set", "node": made["Bright"], "param": "gain", "value": [0.2, 0.2, 0.2, 1]}));
    ok(&mut s, json!({"cmd": "viewer.set_slot", "slot": "1", "node": made["Over"]}));
    let start = ok(&mut s, json!({"cmd": "lesson.capture"}))["comp"].clone();
    assert_eq!((start["nodes"].as_array().unwrap().len(), &start["view"]), (4, &json!(["Over"])));

    // The answer is what changed since.
    ok(&mut s, json!({"cmd": "param.set", "node": made["Bright"], "param": "gain", "value": [0.8, 0.8, 0.8, 1]}));
    let got = ok(&mut s, json!({"cmd": "lesson.capture", "start": start}));
    assert_eq!(got["answer"], json!([{"node": "Bright", "param": "gain", "value": [0.8, 0.8, 0.8, 1.0]}]));
    ok(&mut s, json!({"cmd": "node.add", "type": "blur", "name": "Extra"}));
    let more = ok(&mut s, json!({"cmd": "lesson.capture", "start": start}));
    assert!(more["troubles"].to_string().contains("Extra isn't in the start"));
    ok(&mut s, json!({"cmd": "undo"}));

    // A node's new name is followed through the draft.
    let mut d = Draft { task: "Raise `Bright`, not `Brighter`.".into(), ..Draft::default() };
    d.checks = serde_json::from_value(json!([{"node": "Bright", "hint": "See `Bright`."}])).unwrap();
    d.rename("Bright", "Key");
    assert_eq!((d.task.as_str(), d.checks[0].node.as_str()), ("Raise `Key`, not `Brighter`.", "Key"));
    assert_eq!(d.checks[0].hint, "See `Key`.");

    // A draft may be unfinished; what it lacks is said in words.
    let mut d = ok(&mut s, json!({"cmd": "lesson.draft_new"}))["draft"].clone();
    d["title"] = json!("Bring up the blob");
    let kept = ok(&mut s, json!({"cmd": "lesson.draft_save", "draft": d}));
    assert_eq!(kept["revision"], json!(1));
    let id = kept["draft"]["id"].as_str().unwrap().to_owned();
    let lacks = ok(&mut s, json!({"cmd": "lesson.draft_get", "id": id}))["lacks"].to_string();
    assert!(lacks.contains("Capture the comp") && lacks.contains("Draw a picture check"), "{lacks}");
    assert_eq!(ok(&mut s, json!({"cmd": "lesson.list"})).as_array().unwrap().len(), 14, "a draft isn't a lesson");
    let file = dir.join("blob.pslesson");
    let e = no(&mut s, json!({"cmd": "lesson.export", "id": id, "path": file}));
    assert!(e["message"].as_str().unwrap().contains("can't be used") && !file.exists(), "{e}");

    let fill = json!({
        "summary": "Make the blob as bright as it should be.", "author": "A Teacher", "credits": "All my own.",
        "ideas": [{"title": "Gain", "text": "Gain multiplies the light.", "pictures": [{"file": "after.jpg", "caption": "Done"}]}],
        "task": "Raise **Gain** on `Bright`.", "hints": ["Look at the middle."], "question": "What does Gain leave alone?",
        "comp": start, "answer": got["answer"],
        "checks": [{"label": "The blob is bright", "node": "Over", "box": [150, 80, 170, 100], "within": 0.02, "hint": "Raise Gain."}],
        "pictures": [{"file": "after.jpg", "node": "Over", "solved": true}],
    });
    let mut d = kept["draft"].clone();
    for (k, v) in fill.as_object().unwrap() {
        d[k] = v.clone();
    }
    let kept = ok(&mut s, json!({"cmd": "lesson.draft_save", "draft": d, "revision": 1}));
    // Saved from elsewhere meanwhile: neither is lost.
    assert_eq!(no(&mut s, json!({"cmd": "lesson.draft_save", "draft": d, "revision": 1}))["code"], json!("stale_rev"));
    let tried = ok(&mut s, json!({"cmd": "lesson.validate", "draft": id}));
    assert_eq!(tried["ok"], json!(true), "{tried}");
    let before = s.comp().document();
    let out = ok(&mut s, json!({"cmd": "lesson.export", "id": id, "path": file, "digest": tried["lesson"]["digest"]}));
    assert_eq!(before, s.comp().document());
    let bytes = std::fs::read(&file).unwrap();
    assert_eq!(out["digest"], json!(sha256::hex(&bytes)));
    assert!(!String::from_utf8_lossy(&bytes).contains(&*dir.to_string_lossy()), "no folder of the author's travels");

    // Changed after it was exported: the same lesson's next edition.
    let mut d = kept["draft"].clone();
    d["hints"] = json!(["Look at the middle of the picture."]);
    let next = ok(&mut s, json!({"cmd": "lesson.draft_save", "draft": d, "revision": 2}));
    assert_eq!((&next["draft"]["id"], &next["draft"]["version"]), (&json!(id), &json!("1.0.1")));
    ok(&mut s, json!({"cmd": "lesson.export", "id": id, "path": dir.join("blob-2.pslesson")}));
    let row = ok(&mut s, json!({"cmd": "lesson.draft_list"}))["drafts"][0].clone();
    assert_eq!(row["exported"], json!(["1.0.0", "1.0.1"]));

    // Another machine's student gets it; the author's own install is theirs.
    let there = temp("make-student");
    let mut student = session(&there);
    install(&mut student, &file.to_string_lossy(), out["digest"].as_str().unwrap(), None);
    assert!(
        no(&mut student, json!({"cmd": "lesson.draft_new", "lesson": id, "next_edition": true}))["message"]
            .as_str()
            .unwrap()
            .contains("wasn't made")
    );
    let remix = ok(&mut student, json!({"cmd": "lesson.draft_new", "lesson": id}))["draft"].clone();
    assert_ne!(remix["id"], json!(id));
    assert_eq!(remix["based_on"]["id"], json!(id));
    assert!(remix["credits"].as_str().unwrap().contains("A Teacher, edition 1.0.0"), "{remix}");

    // The draft opens as the start, the answer, and as a learner has it.
    let d = next["draft"].clone();
    let value = |s: &mut Session| {
        let got = ok(s, json!({"cmd": "param.get", "node": "Bright", "param": "gain"}));
        got["value"]["const"][0].clone()
    };
    ok(&mut s, json!({"cmd": "lesson.draft_open", "draft": d}));
    assert_eq!(value(&mut s), json!(0.2));
    ok(&mut s, json!({"cmd": "lesson.draft_open", "draft": d, "answer": true}));
    assert_eq!(value(&mut s), json!(0.8));
    let mut half = d.clone();
    (half["title"], half["hints"]) = (json!(""), json!([]));
    half["checks"][0]["hint"] = json!("");
    let read = ok(&mut s, json!({"cmd": "lesson.measure", "lesson": half}));
    assert_eq!((&read["start"]["done"], &read["answer"]["done"]), (&json!(false), &json!(true)), "{read}");
    ok(&mut s, json!({"cmd": "lesson.draft_open", "draft": d, "learn": true}));
    assert_eq!(ok(&mut s, json!({"cmd": "lesson.check", "id": id}))["done"], json!(false));
    // Its author's trying it isn't a learner's progress.
    ok(&mut s, json!({"cmd": "param.set", "node": "Bright", "param": "gain", "value": [0.8, 0.8, 0.8, 1]}));
    assert_eq!(ok(&mut s, json!({"cmd": "lesson.check", "id": id}))["done"], json!(true));
    ok(&mut s, json!({"cmd": "lesson.note", "page": 1}));
    assert_eq!(ok(&mut s, json!({"cmd": "lesson.progress"})), json!({}));
    ok(&mut s, json!({"cmd": "lesson.draft_remove", "id": id, "revision": 3}));
    assert!(file.is_file());
}

#[test]
fn a_built_in_lesson_is_remixed_when_a_file_can_hold_it() {
    let dir = temp("remix");
    let mut s = session(&dir);
    let (mut yes, mut not) = (Vec::new(), Vec::new());
    for l in protostar_commands::lessons::LESSONS {
        let reply = s.handle(json!({"cmd": "lesson.draft_new", "lesson": l.id}), "ui");
        if reply["ok"] == json!(true) {
            let d: Draft = serde_json::from_value(reply["result"]["draft"].clone()).unwrap();
            assert!(d.based_on.is_some() && d.credits.contains("ProtoStar contributors"));
            assert!(!d.ideas.is_empty() && d.ideas.iter().all(|i| !i.text.contains("](")), "{}", l.id);
            yes.push(l.id);
        } else {
            assert!(reply["error"]["message"].as_str().unwrap().contains("lesson files can't hold"), "{reply}");
            not.push(l.id);
        }
    }
    println!("can: {yes:?}\ncan't: {not:?}");
    assert!(yes.contains(&"spreading-pixels"));
    assert!(may_remix("CC-BY-4.0") && !may_remix("CC BY-ND 4.0") && !may_remix("All rights reserved"));
}

/// The page for people who write lesson files: what it lists is what is
/// read, and the lesson it shows works.
#[test]
fn the_format_is_documented_as_it_is() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let page = std::fs::read_to_string(root.join("docs/pslesson-format.md")).unwrap();
    let whole = page.split("```json\n").nth(1).unwrap().split("```").next().unwrap();
    let made = std::fs::read(root.join("lessons/examples/lift-the-card.pslesson")).unwrap();
    let creator = std::fs::read(root.join("lessons/examples/creator-presenter.pslesson")).unwrap();
    for bytes in [whole.as_bytes(), &made, &creator] {
        let p = Package::read(bytes).unwrap();
        let found = proof::prove(&p, &protostar_engine::Stop::new()).unwrap();
        assert!(found.holds() && p.warnings.is_empty(), "{:#?} {:#?}", found.troubles, p.warnings);
    }
    // One row a node, with every setting a lesson can hold, and no other.
    let shared = ["layer", "channels", "mix", "mask_channel", "mask_invert"];
    for n in &package::NODES {
        let row = page.lines().find(|l| l.starts_with(&format!("| `{}` |", n.name))).unwrap();
        let cells: Vec<BTreeSet<&str>> =
            row.split('|').skip(2).take(2).map(|c| c.split('`').skip(1).step_by(2).collect()).collect();
        let reg = protostar_nodes::standard().0;
        let m = reg.get(&n.ty.parse().unwrap()).unwrap();
        let inputs: BTreeSet<&str> = m.inputs.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(cells[0], inputs, "{}", n.name);
        let own = |k: &&str| !n.without.contains(k) && (!m.shared || !shared.contains(k));
        let params: BTreeSet<&str> = m.params.iter().map(|(k, _)| k.as_str()).filter(own).collect();
        assert_eq!(cells[1], params, "{}", n.name);
    }
}
