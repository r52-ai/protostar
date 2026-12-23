// SPDX-License-Identifier: MIT OR Apache-2.0
//! Drive the actual media window, Viewer, history and full-resolution Write path.
mod common;

use common::{app, settle, shoot, slash, steps, temp};
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use protostar_app::{App, Options};
use protostar_engine::Proxy;
use serde_json::{Value as Json, json};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

type Win = egui_kittest::Harness<'static, App>;

fn shot(dir: &Path) -> Option<Win> {
    let mut h = app(Options { layout: Some(dir.join("layout.json")), ..Options::default() }, [1420., 860.])?;
    h.state_mut().use_layout("Flow");
    cmd(
        &mut h,
        json!({"cmd":"comp.set_settings","frames":{"first":1,"last":3},"format":{"width":96,"height":64,"aspect":1.0}}),
    );
    Some(h)
}

fn cmd(h: &mut Win, request: Json) -> Json {
    h.state_mut().try_send(request.clone()).unwrap_or_else(|e| panic!("{request}: {e:?}"))
}

fn click(h: &mut Win, label: &str) {
    h.get_by_label(label).click();
    steps(h, 3);
}

fn wait(h: &mut Win, label: &str) {
    let start = Instant::now();
    while h.query_by_label_contains(label).is_none() {
        if start.elapsed() > Duration::from_secs(10) {
            shoot(h, "media-timeout");
            panic!("missing {label}");
        }
        std::thread::sleep(Duration::from_millis(8));
        h.step();
    }
    steps(h, 3);
}

fn plate(path: &Path, rgb: [u8; 3]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    image::RgbImage::from_pixel(96, 64, image::Rgb(rgb)).save(path).unwrap();
}

fn picture(h: &mut Win) -> Vec<[u8; 4]> {
    steps(h, 2);
    settle(h);
    assert!(h.state().viewer.error.is_none(), "{:?}", h.state().viewer.error);
    h.state().viewer.read_back(0).unwrap().2
}

fn show(h: &mut Win) {
    click(h, "File");
    click(h, "Media & relink…");
}

fn field(h: &mut Win, name: &str, value: &str) {
    h.get_by_role_and_label(Role::TextInput, name).click();
    steps(h, 2);
    h.get_by_role_and_label(Role::TextInput, name).type_text(value);
    steps(h, 3);
}

fn render(h: &mut Win, dir: &Path, name: &str, frame: i32) -> Vec<u8> {
    let path = dir.join(format!("{name}.{frame:04}.png"));
    cmd(h, json!({"cmd":"render.frame","node":"Composite","frame":frame,"path":slash(&path)}));
    let img = image::open(path).unwrap();
    assert_eq!((img.width(), img.height()), (96, 64));
    img.to_rgba8().into_raw()
}

#[test]
fn relink_group_and_sequence_in_one_step_then_compare_cold_output() {
    let dir = temp("relink");
    let Some(mut h) = shot(&dir) else { return };
    let (old, new) = (dir.join("v1"), dir.join("v2"));
    for frame in 1..=3 {
        plate(&old.join(format!("plate.{frame:04}.png")), [25, 48, 200]);
        if frame != 2 {
            plate(&new.join(format!("plate.{frame:04}.png")), [200, 52, 30]);
        }
    }
    plate(&old.join("detail/card.png"), [30, 190, 70]);
    plate(&new.join("detail/card.png"), [220, 200, 15]);
    for request in [
        json!({"cmd":"comp.set_variable","name":"PLATES","value":slash(&old)}),
        json!({"cmd":"node.add","type":"protostar.read@1","name":"Background","params":{"path":"@PLATES/plate.####.png"}}),
        json!({"cmd":"node.add","type":"protostar.read@1","name":"Card","params":{"path":"@PLATES/detail/card.png"}}),
        json!({"cmd":"node.add","type":"protostar.roto@1","name":"Wipe"}),
        json!({"cmd":"node.add","type":"protostar.merge@1","name":"Composite","inputs":{"a":{"node":"Card"},"b":{"node":"Background"},"mask":{"node":"Wipe","port":"matte"}}}),
        json!({"cmd":"group.create","nodes":["Card"],"name":"Detail"}),
        json!({"cmd":"viewer.set_slot","slot":"1","node":"Composite"}),
    ] {
        cmd(&mut h, request);
    }
    for (f, x) in [(1, 8), (3, 54)] {
        cmd(
            &mut h,
            json!({"cmd":"key.set","node":"Wipe","param":"shapes","frame":f,"value":[{"name":"Window","points":[[x,8],[x+24,8],[x+24,56],[x,56]]}]}),
        );
    }
    let before = h.state().session().comp().document();
    let n = h.state().session().log().0.len();
    let original = render(&mut h, &dir, "before", 1);
    h.state_mut().viewer.proxy = Proxy::Half;
    let half = picture(&mut h);
    show(&mut h);
    wait(&mut h, "Detail / Card");
    click(&mut h, "Replace folder…");
    field(&mut h, "New folder", &slash(&new));
    click(&mut h, "Preview");
    wait(&mut h, "1 missing · 2");
    shoot(&mut h, "relink-gap");
    assert!(h.get_by_label("Apply relink").accesskit_node().is_disabled());
    assert_eq!(h.state().session().comp().document(), before);
    plate(&new.join("plate.0002.png"), [200, 52, 30]);
    click(&mut h, "Preview");
    wait(&mut h, "First image checked");
    // A previously validated destination has gone offline before Apply.
    std::fs::rename(new.join("detail/card.png"), new.join("detail/offline.png")).unwrap();
    click(&mut h, "Apply relink");
    wait(&mut h, "Replacement changed");
    assert_eq!(h.state().session().log().0.len(), n);
    std::fs::rename(new.join("detail/offline.png"), new.join("detail/card.png")).unwrap();
    click(&mut h, "Preview");
    wait(&mut h, "First image checked");
    steps(&mut h, 10);
    shoot(&mut h, "relink-preview");
    click(&mut h, "Apply relink");
    common::until(&mut h, "relink transaction", |h| h.state().session().log().0.len() == n + 1);
    let revised = picture(&mut h);
    assert!(half != revised);
    assert_eq!(h.state().session().log().0.len(), n + 1);
    let after = h.state().session().comp().document();
    assert!(after.to_string().contains("v2/detail/card.png"));
    assert!(after.to_string().contains("v2/plate.####.png"));
    cmd(&mut h, json!({"cmd":"undo"}));
    assert_eq!(h.state().session().comp().document(), before);
    assert!(picture(&mut h) == half);
    cmd(&mut h, json!({"cmd":"redo"}));
    assert_eq!(h.state().session().comp().document(), after);
    assert!(picture(&mut h) == revised);
    let comp = slash(&dir.join("relinked.comp"));
    cmd(&mut h, json!({"cmd":"session.save_as","path":comp}));
    let warm: Vec<_> = (1..=3).map(|frame| render(&mut h, &dir, "warm", frame)).collect();
    assert!(warm[0] != original);
    assert!(warm[0] != warm[2], "the animated mask must affect the result");
    drop(h);
    let Some(mut cold) = shot(&dir) else { panic!("GPU lost") };
    cmd(&mut cold, json!({"cmd":"session.open","path":comp}));
    for frame in 1..=3 {
        let new_render = render(&mut cold, &dir, "cold", frame);
        assert!(warm[frame as usize - 1] == new_render, "cold mismatch at {frame}");
    }
}

#[test]
fn external_change_refreshes_a_cached_proxy_without_an_edit() {
    let dir = temp("external-media");
    let Some(mut h) = shot(&dir) else { return };
    let path = dir.join("source.png");
    plate(&path, [180, 40, 15]);
    let set_time = |t| std::fs::OpenOptions::new().write(true).open(&path).unwrap().set_modified(t).unwrap();
    let now = SystemTime::now();
    set_time(now - Duration::from_secs(90));
    cmd(&mut h, json!({"cmd":"node.add","type":"protostar.read@1","name":"Plate","params":{"path":slash(&path)}}));
    cmd(&mut h, json!({"cmd":"viewer.set_slot","slot":"1","node":"Plate"}));
    let n = h.state().session().log().0.len();
    let full = picture(&mut h);
    h.state_mut().viewer.proxy = Proxy::Half;
    let before = picture(&mut h);
    show(&mut h);
    wait(&mut h, "Still");
    click(&mut h, "Close");
    h.state_mut().viewer.cache_range();
    let start = Instant::now();
    while h.state().viewer.kept().len() < 3 {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(10));
        h.step();
    }
    plate(&path, [15, 40, 180]);
    set_time(now);
    wait(&mut h, "Media changed");
    let revised = picture(&mut h);
    shoot(&mut h, "media-refresh");
    let middle = |p: &[[u8; 4]]| p.iter().filter(|v| v[2].saturating_sub(v[0]) > 50).count() > p.len() / 10;
    assert!(!middle(&before) && middle(&revised), "expected the refreshed blue proxy");
    h.state_mut().viewer.proxy = Proxy::Full;
    assert!(middle(&picture(&mut h)), "expected a fresh full-resolution image");
    assert_eq!(h.state().session().log().0.len(), n);
    click(&mut h, "Review media");
    wait(&mut h, "Changed");
    shoot(&mut h, "media-changed");
    click(&mut h, "Close");
    plate(&path, [180, 40, 15]);
    set_time(now);
    cmd(&mut h, json!({"cmd":"viewer.update"}));
    assert!(picture(&mut h) == full);
}

#[test]
fn play_when_ready_checks_a_warm_range_before_advancing() {
    let dir = temp("media-preflight");
    let Some(mut h) = shot(&dir) else { return };
    h.state_mut().viewer.room.look_ahead = false;
    let path = dir.join("source.png");
    plate(&path, [180, 40, 15]);
    let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(90)).unwrap();
    drop(file);
    cmd(&mut h, json!({"cmd":"node.add","type":"protostar.read@1","name":"Plate","params":{"path":slash(&path)}}));
    cmd(&mut h, json!({"cmd":"viewer.set_slot","slot":"1","node":"Plate"}));
    let original = picture(&mut h);
    show(&mut h);
    wait(&mut h, "Still");
    click(&mut h, "Close");
    h.state_mut().viewer.cache_range();
    common::until(&mut h, "warm range", |h| h.state().viewer.kept().len() == 3);
    let frame = h.state().frame;
    let ctrl = egui::Modifiers { ctrl: true, command: true, ..egui::Modifiers::NONE };
    plate(&path, [15, 40, 180]);
    h.key_press_modifiers(ctrl, egui::Key::P);
    common::until(&mut h, "preflight caught replacement", |h| {
        assert!(!h.state().playing(), "stale cache started playing");
        assert_eq!(h.state().frame, frame);
        h.query_by_label_contains("Media changed").is_some()
    });
    assert!(!h.state().viewer.preparing());
    assert!(original != picture(&mut h));
    // A new request with unchanged inputs should start normally.
    h.key_press_modifiers(ctrl, egui::Key::P);
    common::until(&mut h, "checked playback", |h| h.state().playing());
    h.key_press(egui::Key::P);
    steps(&mut h, 3);
    assert!(!h.state().playing());
}

#[test]
fn a_changed_sequence_frame_invalidates_the_warm_range() {
    let dir = temp("media-sequence");
    let Some(mut h) = shot(&dir) else { return };
    for frame in 1..=3 {
        plate(&dir.join(format!("plate.{frame:04}.png")), [180, 40, 15]);
    }
    cmd(
        &mut h,
        json!({"cmd":"node.add","type":"protostar.read@1","name":"Plate","params":{"path":slash(&dir.join("plate.####.png"))}}),
    );
    cmd(&mut h, json!({"cmd":"viewer.set_slot","slot":"1","node":"Plate"}));
    h.state_mut().frame = 2.;
    let original = picture(&mut h);
    show(&mut h);
    wait(&mut h, "3 frames · 1–3");
    click(&mut h, "Close");
    h.state_mut().viewer.cache_range();
    common::until(&mut h, "warm sequence", |h| h.state().viewer.kept().len() == 3);
    let middle = dir.join("plate.0002.png");
    plate(&middle, [15, 40, 180]);
    let older = SystemTime::now() - Duration::from_secs(90);
    std::fs::OpenOptions::new().write(true).open(middle).unwrap().set_modified(older).unwrap();
    let ctrl = egui::Modifiers { ctrl: true, command: true, ..egui::Modifiers::NONE };
    h.key_press_modifiers(ctrl, egui::Key::P);
    common::until(&mut h, "preflight caught middle frame", |h| {
        assert!(!h.state().playing());
        assert_eq!(h.state().frame, 2.);
        h.query_by_label_contains("Media changed").is_some()
    });
    assert!(!h.state().viewer.preparing());
    assert!(original != picture(&mut h));
}

#[test]
fn missing_read_can_be_repaired_by_file_without_changing_the_comp_range() {
    let dir = temp("single-relink");
    let Some(mut h) = shot(&dir) else { return };
    let replacement = dir.join("blue.png");
    plate(&replacement, [0, 0, 200]);
    cmd(
        &mut h,
        json!({"cmd":"node.add","type":"protostar.read@1","name":"Offline","params":{"path":slash(&dir.join("absent.png"))}}),
    );
    cmd(&mut h, json!({"cmd":"viewer.set_slot","slot":"1","node":"Offline"}));
    let before = h.state().session().comp().document();
    wait(&mut h, "Review media");
    click(&mut h, "Review media");
    wait(&mut h, "Unavailable");
    click(&mut h, "Relink…");
    field(&mut h, "New path", &slash(&replacement));
    click(&mut h, "Preview");
    wait(&mut h, "First image checked");
    click(&mut h, "Apply relink");
    common::until(&mut h, "read repaired", |h| h.query_by_label("Apply relink").is_none());
    picture(&mut h);
    assert_eq!(h.state().session().comp().settings.frames.last, 3);
    cmd(&mut h, json!({"cmd":"undo"}));
    assert_eq!(h.state().session().comp().document(), before);
}

/// Lower bound of the M2 small-shot profile. This is opt-in because it
/// decodes and compares two full 1080p exports and needs a working GPU.
#[test]
#[ignore = "48 frames at 1080p, five inputs, an animated mask and two full exports"]
fn small_shot_after_relink_matches_a_cold_render() {
    compare_relinked_shot("small-shot", 1, 5);
}

#[test]
#[ignore = "48 frames at UHD, twelve inputs, an animated mask and two full exports"]
fn uhd_shot_after_relink_matches_a_cold_render() {
    compare_relinked_shot("uhd-shot", 2, 12);
}

fn compare_relinked_shot(name: &str, scale: u32, branches: u8) {
    let (width, height) = (1920 * scale, 1080 * scale);
    let dir = temp(name);
    let mut h = shot(&dir).expect("a GPU is required");
    let v1 = dir.join("old");
    let v2 = dir.join("new");
    let started = Instant::now();
    cmd(
        &mut h,
        json!({"cmd":"comp.set_settings","frames":{"first":1001,"last":1048},
        "format":{"width":width,"height":height,"aspect":1.0},"fps":[24,1]}),
    );
    h.state_mut().frame = 1001.;
    for (folder, bias) in [(&v1, 0), (&v2, 64)] {
        std::fs::create_dir_all(folder).unwrap();
        for index in 0..branches {
            let step = |delta: u16| (u16::from(index) * delta / u16::from(branches - 1)) as u8;
            let colour = image::Rgb([35 + step(112) + bias, 160 - step(100), 32 + step(60)]);
            image::RgbImage::from_pixel(width, height, colour).save(folder.join(format!("in{index}.png"))).unwrap();
        }
    }
    // Three corrections per branch, pairwise merges and a final grade.
    for index in 0..branches {
        let path = slash(&v1.join(format!("in{index}.png")));
        let mut previous = format!("Plate{index}");
        cmd(&mut h, json!({"cmd":"node.add","type":"protostar.read@1","name":previous,"params":{"path":path}}));
        for (name, kind, params) in [
            ("Balance", "grade", json!({"gain":[1.02,1.0,0.98,1.0]})),
            ("Tone", "curves", json!({"master":[[0,0],[0.18,0.2],[1,1]]})),
            ("Colour", "hue-correct", json!({"saturation":[[0,1.02],[120,0.9],[240,1.0]]})),
        ] {
            let node = format!("{name}{index}");
            cmd(
                &mut h,
                json!({"cmd":"node.add","type":format!("protostar.{kind}@1"),"name":node,
                "params":params,"inputs":{"in":{"node":previous}}}),
            );
            previous = node;
        }
    }
    cmd(&mut h, json!({"cmd":"node.add","type":"protostar.roto@1","name":"Window"}));
    for (frame, x) in [(1001, 40), (1048, 1280)] {
        let (l, r, t, b) = (x * scale, (x + 512) * scale, 96 * scale, 984 * scale);
        cmd(
            &mut h,
            json!({"cmd":"key.set","node":"Window","param":"shapes","frame":frame,
            "value":[{"name":"Matte","points":[[l,t],[r,t],[r,b],[l,b]]}]}),
        );
    }
    let mut previous = "Colour0".to_owned();
    for index in 1..branches {
        let mut inputs = json!({"a":{"node":format!("Colour{index}")},"b":{"node":previous}});
        if index == branches - 1 {
            inputs["mask"] = json!({"node":"Window","port":"matte"});
        }
        let name = format!("Layer{index}");
        cmd(
            &mut h,
            json!({"cmd":"node.add","type":"protostar.merge@1","name":name,"params":{"mix":0.5},"inputs":inputs}),
        );
        previous = name;
    }
    cmd(
        &mut h,
        json!({"cmd":"node.add","type":"protostar.grade@1","name":"Finish",
        "params":{"gain":[0.99,1.0,1.0,1.0]},"inputs":{"in":{"node":previous}}}),
    );
    cmd(&mut h, json!({"cmd":"viewer.set_slot","slot":"1","node":"Finish"}));
    cmd(
        &mut h,
        json!({"cmd":"node.add","type":"protostar.write@1","name":"Output",
        "params":{"path":slash(&dir.join("warm.####.png"))},"inputs":{"in":{"node":"Finish"}}}),
    );
    h.state_mut().viewer.proxy = Proxy::Half;
    let original = picture(&mut h);
    show(&mut h);
    wait(&mut h, &format!("{branches} Reads"));
    click(&mut h, "Replace folder…");
    field(&mut h, "New folder", &slash(&v2));
    click(&mut h, "Preview");
    wait(&mut h, &format!("Review changes · {branches}"));
    wait(&mut h, "First image checked");
    click(&mut h, "Apply relink");
    common::until(&mut h, "relink", |h| h.query_by_label("Apply relink").is_none());
    assert!(original != picture(&mut h));
    compare_exports(h, &dir, 1001, (width, height), true);
    eprintln!(
        "48 matching warm/cold {width}x{height} frames with {branches} inputs in {:.2}s",
        started.elapsed().as_secs_f64()
    );
}

/// Two real revisions, including UNC paths, without changing either plate.
/// Always write the comp and both exports into the local test directory.
#[test]
#[ignore = "set PROTOSTAR_PLATE_OLD, PROTOSTAR_PLATE_NEW and PROTOSTAR_PLATE_FROM for 48 changing EXRs"]
fn production_plates_after_relink_match_a_fresh_export() {
    use protostar_io::{exr::ExrFile, sequence::Sequence};
    let dir = temp("production-plates");
    let first: i64 = std::env::var("PROTOSTAR_PLATE_FROM").unwrap().parse().unwrap();
    let last = first.checked_add(47).unwrap();
    let source = |name| {
        let path = std::env::var(name).unwrap();
        let path = Path::new(&path);
        assert!(path.is_absolute() && path.extension().is_some_and(|v| v.eq_ignore_ascii_case("exr")));
        let seq = Sequence::parse(path);
        let frames = seq.frames().unwrap();
        assert!((first..=last).all(|f| frames.binary_search(&f).is_ok()), "missing frames in {name}");
        let parts = ExrFile::open(&seq.path(first)).unwrap().parts().unwrap();
        let win = parts[0].display_window;
        eprintln!("{name} first frame has {} parts", parts.len());
        (slash(path), (win.width() as u32, win.height() as u32))
    };
    let (old, size) = source("PROTOSTAR_PLATE_OLD");
    let (new, revised) = source("PROTOSTAR_PLATE_NEW");
    assert_ne!(old, new);
    assert_eq!(size, revised, "choose matching plate dimensions");
    let (width, height) = size;
    let mut h = shot(&dir).expect("a GPU is required");
    cmd(
        &mut h,
        json!({"cmd":"comp.set_settings","frames":{"first":first,"last":last},
        "format":{"width":width,"height":height,"aspect":1.0},"fps":[24,1]}),
    );
    h.state_mut().frame = first as f64;
    for request in [
        json!({"cmd":"node.add","type":"protostar.read@1","name":"Plate","params":{"path":old}}),
        json!({"cmd":"node.add","type":"protostar.grade@1","name":"Finish","params":{"gain":[0.99,1.0,1.01,1.0]},"inputs":{"in":{"node":"Plate"}}}),
        json!({"cmd":"viewer.set_slot","slot":"1","node":"Finish"}),
        json!({"cmd":"node.add","type":"protostar.write@1","name":"Output","params":{"path":slash(&dir.join("warm.####.png"))},"inputs":{"in":{"node":"Finish"}}}),
    ] {
        cmd(&mut h, request);
    }
    h.state_mut().viewer.proxy = Proxy::Half;
    let original = picture(&mut h);
    show(&mut h);
    wait(&mut h, "Relink…");
    click(&mut h, "Relink…");
    field(&mut h, "New path", &new);
    click(&mut h, "Preview");
    wait(&mut h, "First image checked");
    click(&mut h, "Apply relink");
    common::until(&mut h, "relink", |h| h.query_by_label("Apply relink").is_none());
    assert!(original != picture(&mut h), "choose a visibly different first frame");
    assert!(h.state().session().comp().document().to_string().contains(&new));
    let start = Instant::now();
    compare_exports(h, &dir, first, size, false);
    eprintln!("48 matching warm/cold {width}x{height} production frames, export and compare in {:?}", start.elapsed());
}

fn compare_exports(mut h: Win, dir: &Path, first: i64, (width, height): (u32, u32), animated: bool) {
    let comp = slash(&dir.join("shot.comp"));
    cmd(&mut h, json!({"cmd":"session.save_as","path":comp}));
    let export = |h: &mut Win| {
        let result = cmd(h, json!({"cmd":"render.range","node":"Output","wait":true}));
        assert_eq!(result["state"], "done", "{result}");
        assert_eq!(result["frames_done"], 48);
    };
    export(&mut h);
    drop(h);
    let mut cold = shot(dir).expect("cold GPU");
    cmd(&mut cold, json!({"cmd":"session.open","path":comp}));
    cmd(&mut cold, json!({"cmd":"param.set","node":"Output","param":"path","value":slash(&dir.join("cold.####.png"))}));
    export(&mut cold);
    let mut previous = None;
    for frame in first..=first + 47 {
        let load = |run: &str| {
            let path = protostar_io::sequence::Sequence::parse(&dir.join(format!("{run}.####.png"))).path(frame);
            image::open(path).unwrap().to_rgba8()
        };
        let warm = load("warm");
        assert_eq!(warm.dimensions(), (width, height));
        assert!(warm == load("cold"), "render mismatch at frame {frame}");
        if animated {
            assert!(previous.as_ref() != Some(&warm), "mask did not move at frame {frame}");
            previous = Some(warm);
        }
    }
}
