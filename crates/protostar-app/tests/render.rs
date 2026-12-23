// SPDX-License-Identifier: MIT OR Apache-2.0
//! Rendering a Write from the app (ADR 0055), driven off screen: its
//! buttons, the strip that follows it, and what it asks before it writes
//! over files.

mod common;

use std::path::{Path, PathBuf};

use common::{app, click_card, node_id, shoot, shot1, slash, steps, temp, until};
use egui::Key;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use protostar_app::layout::Pane;
use protostar_app::render::State;
use protostar_app::{App, Options};
use serde_json::{Value as Json, json};

type Win = Harness<'static, App>;

/// Shot 1's comp with a Write, `Final`, after the key, selected.
fn with_write(name: &str, path: &str) -> Option<(Win, PathBuf)> {
    let dir = temp(name);
    let mut h = app(Options { comp: Some(shot1(&dir)), ..Options::default() }, [1600.0, 900.0])?;
    let key = node_id(&h, "GreenScreenKey");
    let path = if path.is_empty() { String::new() } else { format!("{}/{path}", slash(&dir)) };
    let request = json!({"cmd": "node.add", "type": "protostar.write@1", "name": "Final", "pos": [900.0, 0.0],
        "params": {"path": path}, "inputs": {"in": {"node": key}}});
    h.state_mut().send(request).unwrap();
    let id = node_id(&h, "Final");
    h.state_mut().selection = vec![id];
    h.state_mut().show_pane(Pane::Properties);
    steps(&mut h, 3);
    h.state_mut().sent.clear();
    Some((h, dir))
}

fn click(h: &mut Win, label: &str) {
    h.get_by_label(label).click();
    steps(h, 2);
}

fn rendered(h: &mut Win) {
    until(h, "the render", |h| {
        !h.state().renders.jobs.is_empty() && !h.state().renders.jobs.iter().any(|j| j.running())
    });
}

fn files(dir: &Path) -> usize {
    std::fs::read_dir(dir).map_or(0, Iterator::count)
}

/// The render requests sent since the last look.
fn asked(h: &mut Win) -> Vec<Json> {
    h.state_mut().sent.drain(..).filter(|r| r["cmd"].as_str().unwrap().starts_with("render.")).collect()
}

#[test]
fn display_lut_bake_requires_explicit_write_consent() {
    let Some((mut h, dir)) = with_write("bake-lut", "out/final.####.png") else { return };
    let path = dir.join("review.cube");
    std::fs::write(&path, "LUT_1D_SIZE 2\n0.1 0 0\n1 0.75 0.5\n").unwrap();
    h.state_mut().try_send(json!({"cmd":"comp.set_settings","colour":{"config":"builtin:aces-cg","working":"ACEScg","display_lut":{"path":slash(&path)}}})).unwrap();
    steps(&mut h, 4);
    assert!(h.query_by_label_contains("replaces view").is_none());
    click(&mut h, "Write colour settings");
    h.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Bake LUT").click();
    steps(&mut h, 4);
    h.get_by_label_contains("Bake LUT · review.cube · replaces view");
    assert!(h.query_by_role_and_label(egui::accesskit::Role::ComboBox, "View transform").is_none());
    shoot(&mut h, "write-display-lut");
    h.state_mut().try_send(json!({"cmd":"undo"})).unwrap();
    steps(&mut h, 3);
    assert!(h.query_by_label_contains("replaces view").is_none());
    assert!(asked(&mut h).is_empty());
}

#[test]
fn a_write_renders_the_play_range_and_says_how_far_it_is() {
    let Some((mut h, dir)) = with_write("render", "out/final.####.exr") else { return };
    // In and out set what it renders.
    h.get_by_label("Render 1001 to 1024");
    h.state_mut().frame = 1003.0;
    h.key_press(Key::O);
    steps(&mut h, 2);
    let before = h.state().session().comp().document();
    click(&mut h, "Render 1001 to 1003");
    assert_eq!(h.state().renders.jobs.len(), 1);
    shoot(&mut h, "render-running");
    rendered(&mut h);
    assert_eq!(h.state().renders.jobs[0].state, State::Done);
    assert_eq!(files(&dir.join("out")), 3);
    assert!(dir.join("out/final.1003.exr").is_file());
    assert_eq!(h.query_all_by_label_contains("Rendered 3 frames of Final").count(), 1);
    assert_eq!(h.state().session().comp().document(), before, "a render changes nothing in the comp");
    shoot(&mut h, "render-done");
    // Again, over its own files: no question, and one line in the strip.
    asked(&mut h);
    click(&mut h, "Render this frame");
    rendered(&mut h);
    let now = asked(&mut h);
    assert_eq!((now.len(), &now[0]["first"], &now[0]["last"]), (1, &json!(1003), &json!(1003)));
    assert_eq!(h.state().renders.jobs.len(), 1);
    click(&mut h, "Close");
    assert!(h.state().renders.jobs.is_empty());
}

#[test]
fn write_settings_follow_the_encoder_without_losing_values() {
    let Some((mut h, dir)) = with_write("write-types", "title.mov") else { return };
    let id = node_id(&h, "Final");
    let set = |h: &mut Win, param: &str, value: &str| {
        h.state_mut().send(json!({"cmd":"param.set","node":id,"param":param,"value":value})).unwrap();
        steps(h, 3);
    };
    set(&mut h, "codec", "prores4444");
    h.query_by_label_contains("title.mov · ProRes 4444").unwrap();
    h.get_by_label_contains("No audio · alpha supported");
    h.get_by_label("Custom");
    for label in ["Review & Share", "Production Master", "YouTube SDR"] {
        assert!(!picked(&h, label));
    }
    assert!(h.query_by_label("Quality").is_none());
    set(&mut h, "path", &slash(&dir.join("pass.####.exr")));
    h.get_by_label_contains("pass.####.exr · EXR");
    assert!(h.query_by_label_contains("No audio").is_none());
    assert!(h.query_by_label("Movie codec").is_none());
    set(&mut h, "path", &slash(&dir.join("still.####.png")));
    h.get_by_label_contains("still.####.png · PNG");
    assert!(h.query_by_label("Compression").is_none());
    set(&mut h, "path", &slash(&dir.join("again.mov")));
    h.get_by_label_contains("again.mov · ProRes 4444");
    set(&mut h, "file_type", "png");
    h.get_by_label_contains("Choose From the name");
    assert!(h.state().renders.jobs.is_empty());
}

#[test]
fn export_presets_preserve_the_look_and_sound_as_one_undo_step() {
    let Some((mut h, dir)) = with_write("preset-switch", "out/shot_v001.####.exr") else { return };
    let id = node_id(&h, "Final");
    for (param, value) in [
        ("file_type", json!("exr")),
        ("youtube", json!(true)),
        ("display", json!("sRGB - Display")),
        ("view", json!("Un-tone-mapped")),
        ("quality", json!(82)),
        ("audio_offset", json!(12)),
        ("audio_mute", json!(true)),
    ] {
        h.state_mut().send(json!({"cmd":"param.set","node":id,"param":param,"value":value})).unwrap();
    }
    steps(&mut h, 3);
    let before = h.state().session().comp().document();
    let original = h.state().session().comp().node(id).unwrap().params.clone();
    click(&mut h, "Review & Share");
    h.get_by_label_contains("shot_v001.mp4 · H.264");
    h.get_by_role_and_label(egui::accesskit::Role::Button, "Quality");
    assert!(h.query_by_label_contains("YouTube SDR · Rec.709").is_none());
    let review = h.state().session().comp().document();
    click(&mut h, "Production Master");
    h.get_by_label_contains("shot_v001.mov · ProRes 422 HQ");
    assert!(h.query_by_label("Quality").is_none());
    let updated = &h.state().session().comp().node(id).unwrap().params;
    for key in ["display", "view", "quality", "audio_offset", "audio_mute"] {
        assert_eq!(updated[key], original[key], "{key}");
    }
    assert!(h.state().renders.jobs.is_empty() && !dir.join("out").exists());
    h.state_mut().send(json!({"cmd":"undo"})).unwrap();
    assert_eq!(h.state().session().comp().document(), review);
    h.state_mut().send(json!({"cmd":"undo"})).unwrap();
    assert_eq!(h.state().session().comp().document(), before);
}

fn picked(h: &Win, label: &str) -> bool {
    h.get_by_label(label).accesskit_node().toggled() == Some(egui::accesskit::Toggled::True)
}

#[test]
fn write_search_finds_presets_and_settings_without_changing_other_nodes() {
    let Some((mut h, dir)) = with_write("find-preset", "out/check.mov") else { return };
    let before = h.state().session().comp().document();
    assert!(picked(&h, "Production Master"));
    assert!(h.query_by_label("Filter the parameters").is_none());
    click(&mut h, "Find setting");
    h.get_by_label("Search presets and settings").type_text("yOuTuBe");
    steps(&mut h, 3);
    h.get_by_label("Preset · YouTube SDR");
    shoot(&mut h, "write-search");
    assert_eq!(h.state().session().comp().document(), before);
    click(&mut h, "Preset · YouTube SDR");
    assert!(picked(&h, "YouTube SDR"));
    h.get_by_label_contains("check.mp4 · H.264");
    h.get_by_label_contains("YouTube SDR · Rec.709");
    assert!(h.query_by_label("Search presets and settings").is_none());
    assert!(h.query_by_label("Quality").is_none());
    click(&mut h, "Find setting");
    h.get_by_label("Search presets and settings").type_text("offset");
    steps(&mut h, 3);
    h.get_by_role_and_label(egui::accesskit::Role::Label, "Start offset");
    h.key_press(Key::Escape);
    steps(&mut h, 3);
    assert!(h.query_by_label("Search presets and settings").is_none());
    click(&mut h, "Add audio");
    h.get_by_role_and_label(egui::accesskit::Role::Button, "Sound source");
    assert!(h.state().props.filter.is_empty());
    assert!(h.state().renders.jobs.is_empty() && !dir.join("out").exists());
    h.state_mut().send(json!({"cmd":"undo"})).unwrap();
    assert_eq!(h.state().session().comp().document(), before);
}

#[test]
fn youtube_requires_consent_to_replace_a_lut_bake_and_undo_restores_it() {
    let Some((mut h, dir)) = with_write("youtube-bake", "out/master.mov") else { return };
    let id = node_id(&h, "Final");
    for (param, value) in [
        ("bake_lut", json!(true)),
        ("quality", json!(81)),
        ("audio_offset", json!(14)),
        ("display", json!("sRGB - Display")),
    ] {
        h.state_mut().send(json!({"cmd":"param.set","node":id,"param":param,"value":value})).unwrap();
    }
    steps(&mut h, 3);
    let before = h.state().session().comp().document();
    let original = h.state().session().comp().node(id).unwrap().params.clone();
    click(&mut h, "YouTube SDR");
    steps(&mut h, 3);
    h.get_by_label("Turn off Bake LUT for YouTube SDR?");
    shoot(&mut h, "write-confirm");
    assert_eq!(h.state().session().comp().document(), before);
    click(&mut h, "Cancel");
    assert_eq!(h.state().session().comp().document(), before);
    click(&mut h, "YouTube SDR");
    steps(&mut h, 3);
    click(&mut h, "Apply preset");
    steps(&mut h, 3);
    assert!(picked(&h, "YouTube SDR"));
    let updated = &h.state().session().comp().node(id).unwrap().params;
    assert_eq!(updated["youtube"].at(0.).unwrap().as_bool(), Some(true));
    assert_eq!(updated["bake_lut"].at(0.).unwrap().as_bool(), Some(false));
    for key in ["display", "quality", "audio_offset"] {
        assert_eq!(original[key], updated[key]);
    }
    assert!(h.state().renders.jobs.is_empty() && !dir.join("out").exists());
    h.state_mut().send(json!({"cmd":"undo"})).unwrap();
    assert_eq!(h.state().session().comp().document(), before);
}

#[test]
#[ignore = "set PROTOSTAR_WRITE_REVIEW to a copy of the A3 Fight UAT comp"]
fn review_a3_write_presets_in_flow() {
    let path = PathBuf::from(std::env::var_os("PROTOSTAR_WRITE_REVIEW").expect("provide a review comp"));
    let mut h = app(Options { comp: Some(path), ..Options::default() }, [1920., 1080.]).expect("GPU");
    h.state_mut().use_layout("Flow");
    let id = node_id(&h, "Export");
    h.state_mut().selection = vec![id];
    h.state_mut().show_pane(Pane::Properties);
    h.state_mut().frame = 1263.;
    steps(&mut h, 5);
    common::settle(&mut h);
    let before = h.state().session().comp().document();
    assert!(picked(&h, "Production Master"));
    shoot(&mut h, "a3-master");
    h.get_by_label("YouTube SDR").hover();
    steps(&mut h, 7);
    shoot(&mut h, "a3-preview");
    assert_eq!(before, h.state().session().comp().document());
    click(&mut h, "YouTube SDR");
    h.get_by_label("Properties").hover();
    steps(&mut h, 6);
    shoot(&mut h, "a3-youtube");
    assert!(picked(&h, "YouTube SDR"));
    h.get_by_label_contains("A3-Fight-UAT.mp4 · H.264");
    h.get_by_label_contains("Rec.709 default view · H.264 High · 8 Mb/s");
    for label in ["Render 1075 to 1300", "Add audio"] {
        let rect = h.get_by_label(label).rect();
        assert!(rect.bottom() <= 1080. && rect.right() <= 1920., "{label} clipped at {rect:?}");
    }
    click(&mut h, "Review & Share");
    assert!(picked(&h, "Review & Share"));
    click(&mut h, "Production Master");
    assert!(picked(&h, "Production Master"));
    assert_eq!(h.state().session().comp().document(), before);
    assert!(h.state().renders.jobs.is_empty());
}

#[test]
fn a_movie_preset_can_be_chosen_before_the_destination() {
    let Some((mut h, _)) = with_write("new-preset", "") else { return };
    let id = node_id(&h, "Final");
    for (name, codec) in [("Production Master", "prores422hq"), ("YouTube SDR", "h264"), ("Review & Share", "h264")] {
        click(&mut h, name);
        h.get_by_label("Choose where to write first.");
        assert!(picked(&h, name));
        let params = &h.state().session().comp().node(id).unwrap().params;
        assert_eq!(params["codec"].at(0.0).unwrap().as_str(), Some(codec));
        assert_eq!(params["path"].at(0.0).unwrap().as_str(), Some(""));
    }
}

#[test]
fn all_movie_presets_render_the_selected_range() {
    if !protostar_io::movie::available() {
        return;
    }
    let Some((mut h, dir)) = with_write("preset-movies", "out/shot.mov") else { return };
    h.state_mut().frame = 1003.0;
    h.key_press(Key::O);
    steps(&mut h, 3);
    for (preset, filename, codec) in [
        ("Review & Share", "shot.mp4", "h264"),
        ("Production Master", "shot.mov", "prores"),
        ("YouTube SDR", "shot.mp4", "h264"),
    ] {
        click(&mut h, preset);
        assert!(picked(&h, preset));
        shoot(&mut h, if preset == "YouTube SDR" { "youtube" } else { codec });
        click(&mut h, "Render 1001 to 1003");
        rendered(&mut h);
        assert_eq!(h.state().renders.jobs[0].state, State::Done);
        let movie = protostar_io::movie::Movie::open(&dir.join("out").join(filename)).unwrap();
        assert_eq!(movie.info.codec, codec);
        assert_eq!((movie.info.frames, movie.info.fps, movie.info.alpha), (3, [24, 1], false));
    }
    assert_eq!(files(&dir.join("out")), 2);
}

#[test]
fn a_source_collision_is_explained_before_offering_replace() {
    let Some((mut h, dir)) = with_write("source-guard", "out/g.####.png") else { return };
    let source = dir.join("out/g.1001.png");
    std::fs::create_dir_all(source.parent().unwrap()).unwrap();
    protostar_io::write::write_png(&source, 2, 2, &[[0.5; 4]; 4], true, false, true).unwrap();
    let before = std::fs::read(&source).unwrap();
    let plate = node_id(&h, "Plate");
    h.state_mut().send(json!({"cmd":"param.set","node":plate,"param":"path","value":slash(&source)})).unwrap();
    steps(&mut h, 3);
    click(&mut h, "Render 1001 to 1024");
    assert!(h.query_by_label_contains("over the footage").is_some());
    assert!(h.query_by_label("Replace").is_none());
    assert!(asked(&mut h).is_empty());
    assert_eq!(std::fs::read(&source).unwrap(), before);
}

#[test]
fn files_already_there_are_asked_about() {
    let Some((mut h, dir)) = with_write("render-over", "out/final.####.exr") else { return };
    std::fs::create_dir_all(dir.join("out")).unwrap();
    for f in [1001, 1002, 2000] {
        std::fs::write(dir.join(format!("out/final.{f}.exr")), "old").unwrap();
    }
    click(&mut h, "Render 1001 to 1024");
    steps(&mut h, 2);
    assert_eq!(h.query_all_by_label_contains("2 of these frames are already there").count(), 1);
    shoot(&mut h, "render-replace");
    click(&mut h, "Cancel");
    assert!(asked(&mut h).is_empty() && h.state().renders.jobs.is_empty());
    h.state_mut().frame = 1001.0;
    steps(&mut h, 2);
    click(&mut h, "Render this frame");
    click(&mut h, "Replace");
    rendered(&mut h);
    assert!(std::fs::metadata(dir.join("out/final.1001.exr")).unwrap().len() > 100);
    // Agreeing to one frame isn't agreeing to the others.
    click(&mut h, "Render 1001 to 1024");
    assert_eq!(h.query_all_by_label_contains("1 of these frames is already there").count(), 1);
    click(&mut h, "Cancel");
    assert_eq!(std::fs::read(dir.join("out/final.1002.exr")).unwrap(), b"old");
}

#[test]
fn a_render_stops_when_asked() {
    let Some((mut h, dir)) = with_write("render-stop", "out/final.####.exr") else { return };
    let request = json!({"cmd": "comp.set_settings", "frames": {"first": 1001, "last": 3000}});
    h.state_mut().send(request).unwrap();
    steps(&mut h, 2);
    click(&mut h, "Render 1001 to 3000");
    until(&mut h, "two frames", |h| h.state().renders.jobs[0].done >= 2);
    shoot(&mut h, "render-strip");
    for label in ["Review & Share", "Production Master", "YouTube SDR"] {
        assert!(h.get_by_label(label).accesskit_node().is_disabled());
    }
    // The comp can be worked on meanwhile; the same Write can't start twice.
    h.key_press(Key::F7);
    steps(&mut h, 2);
    assert_eq!(h.state().renders.jobs.len(), 1);
    click(&mut h, "Stop");
    rendered(&mut h);
    assert_eq!(h.state().renders.jobs[0].state, State::Stopped);
    assert!(files(&dir.join("out")) < 2000);
    assert_eq!(h.query_all_by_label_contains("Stopped Final after").count(), 1);
}

#[test]
fn a_write_says_what_it_still_needs() {
    let Some((mut h, dir)) = with_write("render-needs", "") else { return };
    h.get_by_label("Choose where to write first.");
    shoot(&mut h, "render-no-path");
    // F7 finds the comp's only Write, and shows why it can't go.
    click_card(&mut h, "Plate");
    h.key_press(Key::F7);
    steps(&mut h, 3);
    assert_eq!(h.state().selected(), Some(node_id(&h, "Final")));
    assert_eq!(h.state().toasts.len(), 1);
    // One file for many frames: a press numbers them.
    let id = node_id(&h, "Final");
    let path = format!("{}/out/final.exr", slash(&dir));
    h.state_mut().send(json!({"cmd": "param.set", "node": id, "param": "path", "value": path}));
    steps(&mut h, 2);
    click(&mut h, "Number the frames");
    let path = h.state().session().comp().node(id).unwrap().params["path"].at(0.0).unwrap();
    assert!(path.as_str().unwrap().ends_with("/out/final.####.exr"), "{path:?}");
    // Nothing comes in: the job fails, and the strip says why.
    h.state_mut().send(json!({"cmd": "node.disconnect", "node": id, "input": "in"}));
    h.key_press(Key::F7);
    rendered(&mut h);
    assert!(matches!(&h.state().renders.jobs[0].state, State::Failed(why) if why.contains("input")));
    shoot(&mut h, "render-failed");
}

#[test]
fn an_external_mix_can_be_checked_and_rendered() {
    if !protostar_io::movie::available() {
        return;
    }
    let Some((mut h, dir)) = with_write("sound", "out/upload.mp4") else { return };
    let wav = dir.join("external.wav");
    assert!(
        std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=1:sample_rate=44100"])
            .arg(&wav)
            .status()
            .unwrap()
            .success()
    );
    let node = node_id(&h, "Final");
    for (param, val) in [("audio_path", json!(slash(&wav))), ("youtube", json!(true))] {
        h.state_mut().send(json!({"cmd":"param.set","node":node,"param":param,"value":val})).unwrap();
    }
    steps(&mut h, 3);
    h.get_by_label_contains("YouTube SDR · Rec.709");
    h.get_by_label_contains("AAC · 48 kHz · stereo");
    assert!(h.query_by_label("Quality").is_none());
    click(&mut h, "Audio");
    h.get_by_role_and_label(egui::accesskit::Role::Button, "Sound source");
    h.get_by_role_and_label(egui::accesskit::Role::Label, "Start offset");
    click(&mut h, "Check sound");
    until(&mut h, "waveform", |h| h.query_by_label("Listen").is_some());
    h.get_by_label_contains("44100 Hz");
    shoot(&mut h, "m1-audio");
    h.state_mut().frame = 1004.0;
    h.key_press(Key::O);
    steps(&mut h, 3);
    click(&mut h, "Render 1001 to 1004");
    rendered(&mut h);
    assert_eq!(h.state().renders.jobs[0].state, State::Done);
    let sound = protostar_io::movie::tracks(&dir.join("out/upload.mp4")).unwrap();
    assert_eq!(sound.len(), 1);
    assert_eq!(sound[0].rate, 48000);
}

/// A movie out of one comp and into a new one, which takes its frames,
/// size and rate.
#[test]
fn a_movie_goes_out_and_comes_back_in() {
    if !protostar_io::movie::available() {
        eprintln!("skipped: there is no ffmpeg here");
        return;
    }
    let Some((mut h, dir)) = with_write("movie", "out/final_001.mp4") else { return };
    assert!(h.query_by_label("Render this frame").is_none(), "a movie is written whole");
    until(&mut h, "resolved output size", |h| h.query_by_label_contains("960 × 540").is_some());
    assert!(h.query_by_label_contains("final_001.mp4 · H.264").is_some());
    assert!(h.query_by_label_contains("No audio · no alpha").is_some());
    for name in ["Compression", "Bit depth", "Unpremultiply", "Datatype"] {
        assert!(h.query_by_label(name).is_none(), "{name} is unrelated to H.264");
    }
    shoot(&mut h, "movie-write");
    h.state_mut().frame = 1006.0;
    h.key_press(Key::O);
    steps(&mut h, 2);
    click(&mut h, "Render 1001 to 1006");
    rendered(&mut h);
    assert_eq!(h.state().renders.jobs[0].state, State::Done);
    assert_eq!(files(&dir.join("out")), 1);

    // A Read of it, asked for in the picker.
    h.state_mut().send(json!({"cmd": "session.save"})).unwrap();
    h.state_mut().send(json!({"cmd": "session.new"})).unwrap();
    steps(&mut h, 3);
    h.state_mut().footage_dir = Some(dir.join("out"));
    h.get_by_label("Add Read").click();
    until(&mut h, "the movie's picture", |h| {
        let Some(p) = h.state().picking.as_ref() else { return false };
        p.found().is_some_and(|f| h.state().viewer.files.textures().contains_key(&f.id))
            && h.query_by_label_contains("6 frames, 0.2 s").is_some()
    });
    steps(&mut h, 2);
    shoot(&mut h, "movie-picker");
    click(&mut h, "Open this movie");
    let s = &h.state().session().comp().settings;
    assert_eq!((s.frames.first, s.frames.last, s.fps), (1, 6, [24, 1]));
    let read = h.state().selection[0];
    let path = protostar_app::footage::path_of(h.state().session().comp().node(read).unwrap()).unwrap();
    assert!(path.ends_with("out/final_001.mp4"), "the clip's number isn't a frame's: {path}");
    common::settle(&mut h);
    shoot(&mut h, "movie-read");
}
