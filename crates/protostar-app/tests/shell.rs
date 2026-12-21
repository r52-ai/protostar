// SPDX-License-Identifier: MIT OR Apache-2.0
//! The app off screen (ui-design.md, Tests): egui_kittest on the engine's
//! own device, driven by clicks and keys whose edits are commands. Set
//! `PROTOSTAR_APP_SHOTS` to a folder to keep screenshots.

mod common;

use common::{app, click_card, drag, media, over_viewer, settle, shoot, shot1, slash, steps, temp};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use protostar_app::layout::{Focus, Layout, Pane};
use protostar_app::viewer::ChannelKey;
use protostar_app::{App, Options};
use protostar_graph::{Level, UpdateMode};
use serde_json::json;

const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };

/// The app on shot 1's comp, the plate selected and in slot 1.
fn on_shot1(name: &str) -> Option<Harness<'static, App>> {
    let dir = temp(name);
    let mut h = app(Options { comp: Some(shot1(&dir)), ..Options::default() }, [1600.0, 900.0])?;
    click_card(&mut h, "Plate");
    h.step();
    h.key_press(Key::Num1);
    settle(&mut h);
    Some(h)
}

fn id(h: &Harness<'static, App>, name: &str) -> protostar_graph::Id {
    h.state().session().comp().find_by_name(Level::Root, name).unwrap()
}

#[test]
fn a_node_selected_and_given_a_slot_shows_in_the_viewer() {
    let Some(mut h) = on_shot1("slot") else { return };
    let plate = id(&h, "Plate");
    let s = h.state();
    assert_eq!(s.selected(), Some(plate));
    assert_eq!(s.session().comp().viewer.slots.get("1"), Some(&plate));
    assert!(s.viewer.error.is_none(), "{:?}", s.viewer.error);
    assert!(s.viewer.has_image(0));
    // The plate is a 960 × 540 format in a wider viewer: the surround shows
    // `bg` beside it.
    let (w, _, px) = s.viewer.read_back(0).unwrap();
    let bg = protostar_app::theme::token::BG;
    assert_eq!(px[(4 * w + w / 2) as usize][..3], [bg.r(), bg.g(), bg.b()][..], "the surround is bg");
    shoot(&mut h, "slot");

    // A slot's key with nothing selected shows the slot.
    h.state_mut().selection.clear();
    h.key_press(Key::Num2);
    settle(&mut h);
    assert_eq!(h.state().viewer.shown, 2);
    assert!(!h.state().session().comp().viewer.slots.contains_key("2"));
    h.key_press(Key::Num1);
    settle(&mut h);
    assert_eq!(h.state().viewer.shown, 1);
    assert!(h.state().viewer.has_image(0));
}

#[test]
fn the_layouts_and_focus_place_the_viewer() {
    let Some(mut h) = on_shot1("arrange") else { return };
    let studio = h.state().viewer.image_rect.unwrap();
    assert!(studio.min.x < 100.0 && studio.max.y < 600.0, "Studio: the viewer on top, {studio:?}");
    shoot(&mut h, "studio");
    h.state_mut().use_layout("Canvas");
    settle(&mut h);
    let canvas = h.state().viewer.image_rect.unwrap();
    assert!(canvas.min.x > 700.0, "Canvas: the viewer on the right, {canvas:?}");
    shoot(&mut h, "canvas");
    h.state_mut().use_layout("Animation");
    settle(&mut h);
    shoot(&mut h, "animation");
    h.key_press(Key::Space);
    settle(&mut h);
    assert_eq!(h.state().focus, Focus::Viewer);
    let full = h.state().viewer.image_rect.unwrap();
    assert!(full.width() > 1500.0, "Space fills the window with the viewer, {full:?}");
    h.key_press(Key::Space);
    h.step();
    assert_eq!(h.state().focus, Focus::None);
}

#[test]
fn a_layout_is_made_by_dragging_tabs_then_named_and_recalled() {
    let dir = temp("first");
    let path = dir.join("layout.json");
    let Some(mut h) = app(Options { layout: Some(path.clone()), ..Options::default() }, [1400.0, 900.0]) else {
        return;
    };
    let tab = |h: &Harness<'static, App>, name: &str| h.get_by_role_and_label(Role::Button, name).rect().center();
    // Assistant goes to the left edge of the graph, as a pane of its own.
    let (from, graph) = (tab(&h, "Assistant"), h.state().graph.rect.unwrap());
    drag(&mut h, from, graph.left_center() + egui::vec2(12.0, 0.0));
    steps(&mut h, 2);
    assert!(h.state().layout.changed());
    assert!(h.state().layout.shows(Pane::Assistant) && h.state().layout.shows(Pane::Properties));
    let moved = tab(&h, "Assistant");
    assert!(moved.x < 200.0 && moved.y > 300.0, "{moved:?}");

    // The header's menu names it.
    h.get_by_label("Layout").click();
    steps(&mut h, 3);
    shoot(&mut h, "layouts");
    h.get_by_role_and_label(Role::TextInput, "New layout's name").click();
    steps(&mut h, 2);
    h.get_by_role_and_label(Role::TextInput, "New layout's name").type_text("Keying");
    h.step();
    h.get_by_label("Save the layout").click();
    steps(&mut h, 2);
    assert_eq!(h.state().layout.current, "Keying");
    assert!(!h.state().layout.changed());

    // Another layout, and back by name, also after a restart.
    h.state_mut().use_layout("Studio");
    steps(&mut h, 2);
    assert!(tab(&h, "Assistant").x > 900.0);
    h.get_by_label("Keying").click();
    steps(&mut h, 2);
    assert!((tab(&h, "Assistant") - moved).length() < 4.0);
    let saved = Layout::load(&path);
    assert!(saved.is_own());
    assert_eq!(saved.current, "Keying");
    assert!(saved.shows(Pane::Assistant) && saved.shows(Pane::Properties) && !saved.changed());
}

#[test]
fn the_command_bar_adds_a_node_after_the_selection() {
    let Some(mut h) = on_shot1("bar") else { return };
    let plate = id(&h, "Plate");
    h.key_press(Key::Tab);
    h.step();
    h.step();
    assert!(h.state().bar.open);
    h.get_by_role_and_label(Role::TextInput, "Search").type_text("grade");
    h.step();
    h.key_press(Key::Enter);
    h.step();
    assert!(!h.state().bar.open);
    let grade = id(&h, "Grade1");
    let comp = h.state().session().comp();
    let input = comp.node(grade).unwrap().inputs.get("in").cloned().flatten().unwrap();
    assert_eq!(input.node, plate, "connected after the selection");
    assert_eq!(h.state().selected(), Some(grade));
    // Into the Plate's wire, as in Nuke: what the Plate fed takes the
    // Grade, and the nodes below move down to make room, as one step.
    let sent: Vec<&serde_json::Value> = h.state().sent.iter().rev().take(4).map(|r| &r["cmd"]).collect();
    assert_eq!(sent, [&json!("txn.commit"), &json!("node.add"), &json!("node.move"), &json!("txn.begin")]);
    let fed = comp.graph.nodes.values().flat_map(|n| n.inputs.values().flatten()).filter(|s| s.node == plate).count();
    assert_eq!(fed, 1, "only the Grade takes the Plate now");
}

#[test]
fn the_command_bar_finds_commands_with_their_keys() {
    let Some(mut h) = on_shot1("bar-keys") else { return };
    h.key_press(Key::Tab);
    h.step();
    h.step();
    h.get_by_role_and_label(Role::TextInput, "Search").type_text("undo");
    h.step();
    shoot(&mut h, "bar");
    h.get_by_label("Ctrl+Z");
    h.key_press(Key::Escape);
    h.step();
    assert!(!h.state().bar.open);
}

#[test]
fn manual_mode_waits_for_u() {
    let Some(mut h) = on_shot1("manual") else { return };
    // Shift+U twice: Auto, On release, Manual.
    for want in [UpdateMode::OnRelease, UpdateMode::Manual] {
        h.key_press_modifiers(Modifiers::SHIFT, Key::U);
        h.step();
        assert_eq!(h.state().session().comp().viewer.update, want);
    }
    // D disables the plate: the comp changes, the viewer waits.
    h.key_press(Key::D);
    settle(&mut h);
    assert!(h.state().session().comp().node(id(&h, "Plate")).unwrap().disabled);
    assert!(h.state().viewer.waiting(h.state().session().comp()), "edits wait in Manual");
    shoot(&mut h, "manual");
    h.key_press(Key::U);
    settle(&mut h);
    assert!(!h.state().viewer.waiting(h.state().session().comp()), "U updates");
    assert!(h.state().sent.iter().any(|c| c["cmd"] == "viewer.update"));
}

#[test]
fn channel_keys_show_one_channel_as_grey() {
    let Some(mut h) = on_shot1("channels") else { return };
    over_viewer(&mut h);
    h.key_press(Key::G);
    settle(&mut h);
    assert_eq!(h.state().viewer.channels, ChannelKey::Green);
    let (w, hgt, px) = h.state().viewer.read_back(0).unwrap();
    let mid = px[((hgt / 2) * w + w / 2) as usize];
    assert!(mid[0] == mid[1] && mid[1] == mid[2], "grey: {mid:?}");
    h.key_press(Key::G);
    settle(&mut h);
    assert_eq!(h.state().viewer.channels, ChannelKey::Rgb, "the key again shows all");
}

#[test]
fn the_probe_reads_scene_linear_values() {
    let Some(mut h) = on_shot1("probe") else { return };
    let rect = h.state().viewer.image_rect.unwrap();
    h.hover_at(rect.center());
    for _ in 0..4 {
        h.step();
    }
    let p = h.state().viewer.probe.clone().expect("a probe reading");
    assert_eq!(p.layer, "rgba");
    assert_eq!(p.values.len(), 4, "{p:?}");
    // The plate's scene-linear values there, as frame.sample gives them.
    let plate = id(&h, "Plate");
    let want =
        h.state_mut().send(json!({"cmd": "frame.sample", "node": plate, "frame": 1001, "points": [p.at]})).unwrap();
    let want: Vec<f64> = serde_json::from_value(want["layers"]["rgba"]["points"][0]["value"].clone()).unwrap();
    assert_eq!(p.values, want);
    assert!((479..=480).contains(&p.at[0]) && (269..=270).contains(&p.at[1]), "under the viewer's centre: {:?}", p.at);
}

#[test]
fn a_box_is_read_and_taken_as_a_colour() {
    let Some(mut h) = on_shot1("probe-box") else { return };
    let keyer = h.state_mut().send(json!({"cmd": "node.add", "type": "protostar.keyer@1", "name": "Pick"})).unwrap();
    h.state_mut().selection = vec![serde_json::from_value(keyer["id"].clone()).unwrap()];
    h.state_mut().show_pane(Pane::Properties);
    steps(&mut h, 3);
    let view = h.state().viewer.view_at.unwrap();
    let (a, b) = (view.to_screen([40.0, 60.0]), view.to_screen([120.0, 140.0]));
    h.event(egui::Event::ModifiersChanged(CTRL));
    h.step();
    drag(&mut h, a, b);
    h.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    steps(&mut h, 4);
    let read = |h: &Harness<'static, App>| h.state().viewer.probe.clone().unwrap();
    let mean = read(&h);
    assert_eq!(mean.at.len(), 4, "the box's mean stays with the pointer at rest: {mean:?}");

    // On the way to the swatch, across the picture, it is still the box.
    h.hover_at(view.to_screen([300.0, 300.0]));
    steps(&mut h, 4);
    assert_eq!(read(&h), mean);
    h.get_by_label("Screen colour swatch").click();
    steps(&mut h, 3);
    shoot(&mut h, "probe-box");
    h.get_by_label("Use the probe's colour").click();
    steps(&mut h, 3);
    let pick = h.state().selection[0];
    let took = h.state().session().comp().node(pick).unwrap().params["screen_colour"].at(1001.0).unwrap();
    let took = took.numbers().unwrap();
    assert!(took.iter().zip(&mean.values).take(3).all(|(x, y)| (x - y).abs() < 1e-3), "{took:?} {mean:?}");

    // A click in the picture goes back to hovering.
    h.key_press(Key::Escape);
    steps(&mut h, 2);
    let at = view.to_screen([300.0, 300.0]);
    h.hover_at(at);
    h.step();
    h.drag_at(at);
    h.step();
    h.drop_at(at);
    steps(&mut h, 4);
    assert_eq!(read(&h).at.len(), 2);
}

#[test]
fn a_refused_command_shows_its_error() {
    let Some(mut h) = on_shot1("refused") else { return };
    let plate = id(&h, "Plate");
    assert!(h.state_mut().send(json!({"cmd": "node.rename", "node": plate, "name": "Background"})).is_none());
    h.step();
    let toast = h.state().toasts.last().unwrap().clone();
    assert!(toast.text.contains("Background"), "{toast:?}");
    h.get_by_label(&toast.text);
}

#[test]
fn new_open_and_save_as_are_session_commands() {
    let dir = temp("sessions");
    let comp = shot1(&dir);
    let Some(mut h) = app(Options::default(), [1200.0, 800.0]) else { return };
    // Ctrl+O asks for a path (typed here: no file dialog in tests).
    h.key_press_modifiers(CTRL, Key::O);
    h.step();
    h.get_by_role_and_label(Role::TextInput, "Path").type_text(&slash(&comp));
    h.step();
    h.get_by_label("Open").click();
    settle(&mut h);
    assert_eq!(h.state().session().path(), Some(comp.as_path()));
    assert!(h.state().session().comp().find_by_name(Level::Root, "Plate").is_some());
    // Save as, by the menu's path prompt.
    let other = dir.join("sh_ex_v002.comp");
    h.state_mut().send(json!({"cmd": "session.save_as", "path": slash(&other)}));
    assert!(other.is_file());
    assert_eq!(h.state().session().path(), Some(other.as_path()));
    // Ctrl+N: an empty comp.
    h.key_press_modifiers(CTRL, Key::N);
    settle(&mut h);
    assert!(h.state().session().comp().graph.nodes.is_empty());
    assert_eq!(h.state().session().path(), None);
    let cmds: Vec<&str> = h.state().sent.iter().filter_map(|c| c["cmd"].as_str()).collect();
    assert_eq!(cmds, ["session.open", "session.save_as", "session.new"]);
}

#[test]
fn a_crash_loses_nothing_and_the_recovered_edits_can_be_discarded() {
    let dir = temp("recover");
    let comp = shot1(&dir);
    let options = Options { comp: Some(comp.clone()), journal: true, ..Options::default() };
    {
        let Some(mut h) = app(options.clone(), [1200.0, 800.0]) else { return };
        click_card(&mut h, "Plate");
        h.step();
        h.key_press(Key::D);
        h.key_press(Key::Num3);
        h.step();
        assert!(h.state().session().unsaved());
        // Dropped unsaved, as a crash leaves it: the journal has the edits.
    }
    let Some(mut h) = app(options, [1200.0, 800.0]) else { return };
    let plate = id(&h, "Plate");
    assert!(h.state().session().comp().node(plate).unwrap().disabled, "the journal's edits are back");
    let toast = h.state().toasts.first().cloned().expect("the recovery is offered");
    assert!(toast.text.starts_with("Recovered 2 edits"), "{toast:?}");
    h.get_by_label("Discard the recovered edits").click();
    settle(&mut h);
    let comp = h.state().session().comp();
    assert!(!comp.node(plate).unwrap().disabled, "discarded");
    assert!(!comp.viewer.slots.contains_key("3"));
    assert!(h.state().toasts.is_empty());
}

#[test]
fn the_footage_picker_opens_a_whole_sequence_or_one_frame() {
    let Some(mut h) = app(Options::default(), [1600.0, 900.0]) else { return };
    // Any of the plate's files says where the footage is.
    let read = h
        .state_mut()
        .send(json!({"cmd": "node.add", "type": "protostar.read@1", "name": "Plate",
        "params": {"path": slash(&media().join("plate/sh_ex.1001.exr"))}}))
        .unwrap();
    let plate = serde_json::from_value::<protostar_graph::Id>(read["id"].clone()).unwrap();
    h.state_mut().selection = vec![plate];
    steps(&mut h, 2);
    h.get_by_label("…").click();
    let wait = |h: &mut Harness<'static, App>| {
        let start = std::time::Instant::now();
        loop {
            h.step();
            let p = h.state().picking.as_ref().expect("open");
            if p.listing.is_some() && p.found().is_some_and(|f| h.state().viewer.files.textures().contains_key(&f.id)) {
                break;
            }
            assert!(start.elapsed().as_secs() < 20, "its picture");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        steps(h, 3);
    };
    wait(&mut h);
    shoot(&mut h, "footage_picker");
    // The frame the Read has is of the sequence, so that is the line picked.
    let path = |h: &Harness<'static, App>| {
        let comp = h.state().session().comp();
        protostar_app::footage::path_of(comp.node(plate).unwrap()).unwrap()
    };
    h.get_by_label("Open all 24 frames").click();
    steps(&mut h, 3);
    assert!(h.state().picking.is_none());
    assert!(path(&h).contains("####"), "{}", path(&h));

    // Every file: one frame, by itself.
    h.get_by_label("…").click();
    wait(&mut h);
    h.get_by_label("Every file").click();
    wait(&mut h);
    shoot(&mut h, "footage_every");
    h.get_by_label("Open 1 frame").click();
    steps(&mut h, 3);
    assert!(!path(&h).contains('#'), "{}", path(&h));

    // Read, on the shelf over the graph, is a new one; Esc leaves the comp alone.
    let n = h.state().session().comp().graph.nodes.len();
    h.get_by_label("Add Read").click();
    wait(&mut h);
    h.key_press(Key::Escape);
    steps(&mut h, 3);
    assert!(h.state().picking.is_none());
    assert_eq!(h.state().session().comp().graph.nodes.len(), n);
    h.get_by_label("Add Read").click();
    wait(&mut h);
    h.key_press(Key::Enter);
    steps(&mut h, 3);
    assert_eq!(h.state().session().comp().graph.nodes.len(), n + 1);
}

#[test]
fn the_shelf_and_the_node_menu_add_nodes() {
    let Some(mut h) = app(Options::default(), [1600.0, 900.0]) else { return };
    let count = |h: &Harness<'_, App>| h.state().session().comp().graph.nodes.len();
    let kinds = |h: &Harness<'_, App>| {
        h.state().session().comp().graph.nodes.values().map(|n| n.ty.id.clone()).collect::<Vec<_>>()
    };
    // The first tab has the common nodes.
    h.get_by_label("Add Grade").click();
    settle(&mut h);
    assert_eq!(count(&h), 1);
    shoot(&mut h, "shelf-common");
    // Another tab, another row.
    assert!(h.query_by_label("Add Keyer").is_none());
    h.get_by_role_and_label(Role::Button, "Matte").click();
    steps(&mut h, 3);
    h.get_by_label("Add Keyer").click();
    settle(&mut h);
    assert!(kinds(&h).contains(&"protostar.keyer".to_owned()));
    shoot(&mut h, "shelf-matte");
    // The Node menu holds every kind too.
    h.get_by_role_and_label(Role::Button, "Node").click();
    steps(&mut h, 3);
    // Filter is a shelf tab too; the menu's is the higher one.
    let filter =
        h.get_all_by_role_and_label(Role::Button, "Filter").min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()));
    filter.unwrap().hover();
    steps(&mut h, 3);
    let filter =
        h.get_all_by_role_and_label(Role::Button, "Filter").min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()));
    filter.unwrap().click();
    steps(&mut h, 3);
    shoot(&mut h, "menu-node-filter");
    h.get_by_role_and_label(Role::Button, "Defocus").click();
    settle(&mut h);
    assert!(kinds(&h).contains(&"protostar.defocus".to_owned()));
    assert_eq!(count(&h), 3);
    // No menu at the top right any more; the menus are along the top left.
    assert!(h.query_by_label("Menu").is_none());
    for m in ["File", "Edit", "View", "Node", "Viewer", "Window", "Help"] {
        assert!(h.get_all_by_role_and_label(Role::Button, m).next().is_some(), "no {m} menu");
    }
}

#[test]
fn an_example_opens_from_the_file_menu() {
    let Some(mut h) = app(Options::default(), [1600.0, 900.0]) else { return };
    for label in ["File", "Open an example"] {
        h.get_by_label_contains(label).click();
        steps(&mut h, 3);
    }
    h.get_by_label("Sitting in the light").click();
    settle(&mut h);
    let s = h.state().session();
    assert!(s.comp().graph.nodes.values().any(|n| n.name == "LightAround"));
    assert!(!s.unsaved());
    assert_eq!(h.state().toasts[0].text, "Sitting in the light");
    shoot(&mut h, "example-light");
    for id in ["title-over-a-plate", "screen-replacement"] {
        h.state_mut().open_example(id);
        settle(&mut h);
        shoot(&mut h, &format!("example-{id}"));
    }
}

#[test]
fn a_lesson_sets_a_task_and_checks_it() {
    let Some(mut h) = app(Options::default(), [1600.0, 900.0]) else { return };
    for label in ["File", "Open a lesson"] {
        h.get_by_label_contains(label).click();
        steps(&mut h, 3);
    }
    shoot(&mut h, "lesson-menu");
    h.get_by_label_contains("Pixels are light").click();
    settle(&mut h);
    let lesson = |h: &Harness<'_, App>| h.state().lesson.clone().unwrap();
    assert_eq!(lesson(&h).id, "pixels-are-light");
    assert!(!h.state().session().unsaved());
    assert!(h.state().learn.on, "Learn mode opens with the lesson");
    assert!(h.query_by_label("Read it").is_some());
    shoot(&mut h, "learn-first-page");
    let button = |h: &Harness<'_, App>, label: &str| h.query_by_role_and_label(Role::Button, label).is_some();
    // To the task, a page at a time.
    let task = lesson(&h).pages.iter().position(|p| p.task).unwrap();
    for _ in 0..task {
        h.get_by_role_and_label(Role::Button, "Next").click();
        steps(&mut h, 3);
    }
    assert_eq!(lesson(&h).page, task);
    h.get_by_role_and_label(Role::Button, "Hint").click();
    steps(&mut h, 3);
    assert_eq!(lesson(&h).hints, 1);
    h.get_by_role_and_label(Role::Button, "Check result").click();
    settle(&mut h);
    shoot(&mut h, "lesson-not-yet");
    let done = |h: &Harness<'_, App>| lesson(h).checked.unwrap()["done"].clone();
    assert_eq!(done(&h), json!(false));
    h.state_mut().send(json!({"cmd": "param.set", "node": "AddLamps", "param": "operation", "value": "plus"}));
    h.state_mut().send(json!({"cmd": "param.set", "node": "Exposure", "param": "multiply", "value": [2, 2, 2, 1]}));
    settle(&mut h);
    h.get_by_role_and_label(Role::Button, "Check result").click();
    settle(&mut h);
    shoot(&mut h, "lesson-done");
    assert_eq!(done(&h), json!(true));
    assert!(h.state().learn.done.contains("pixels-are-light"));
    // A node's name in the text finds it.
    h.state_mut().selection.clear();
    h.get_by_label(" Exposure ").click();
    steps(&mut h, 3);
    assert_eq!(h.state().selection, vec![id(&h, "Exposure")]);
    while button(&h, "Next") {
        h.get_by_role_and_label(Role::Button, "Next").click();
        steps(&mut h, 3);
    }
    shoot(&mut h, "learn-last-page");
    h.get_by_label_contains("Next lesson").click();
    settle(&mut h);
    assert_eq!(lesson(&h).id, "seeing-colour");
    assert_eq!(lesson(&h).page, 0);
    // L, and the button, turn it off and on.
    h.key_press(Key::L);
    steps(&mut h, 3);
    assert!(!h.state().learn.on);
    h.get_by_role_and_label(Role::Button, "Lessons").click();
    steps(&mut h, 3);
    assert!(h.state().learn.on);
    h.get_by_role_and_label(Role::Button, "All lessons").click();
    steps(&mut h, 3);
    shoot(&mut h, "learn-all-lessons");
    h.get_by_role_and_label(Role::Button, "What compositing is").click();
    settle(&mut h);
    assert_eq!(lesson(&h).id, "what-compositing-is");
    assert!(h.query_by_label("What compositing is").is_some(), "the header names the lesson");
    // Pictures to compare: pointing at a caption shows its picture.
    h.state_mut().open_lesson("mattes");
    settle(&mut h);
    let edge = lesson(&h).pages.iter().position(|p| p.title == "The edge is the work").unwrap();
    h.state_mut().lesson.as_mut().unwrap().page = edge;
    steps(&mut h, 3);
    h.get_by_label_contains("a bright rim").hover();
    steps(&mut h, 3);
    shoot(&mut h, "learn-pictures");
    // Another comp is no lesson; the column offers them all.
    h.state_mut().send(json!({"cmd": "session.new"}));
    steps(&mut h, 3);
    assert!(h.state().lesson.is_none());
    assert!(button(&h, "Seeing colour"));
}

#[test]
fn a_comp_left_unsaved_is_offered_once() {
    let dir = temp("left");
    let options = Options { unsaved: Some(dir.join("unsaved")), ..Options::default() };
    {
        let Some(mut h) = app(options.clone(), [1200.0, 800.0]) else { return };
        assert!(h.query_by_label("Review recovery").is_none(), "nothing to offer yet");
        h.state_mut().send(json!({"cmd": "node.add", "type": "text", "name": "Mine"}));
    }
    {
        let Some(mut h) = app(options.clone(), [1200.0, 800.0]) else { return };
        shoot(&mut h, "offer");
        h.get_by_label("Review recovery").click();
        settle(&mut h);
        let s = h.state().session();
        assert!(s.comp().graph.nodes.values().any(|n| n.name == "Mine"));
        assert!(s.unsaved() && s.path().is_none());
        assert!(h.query_by_label("Review recovery").is_none());
    }
    let Some(h) = app(options, [1200.0, 800.0]) else { return };
    assert!(h.query_by_label("Review recovery").is_none(), "offered once; File has it still");
    assert_eq!(h.state().session().never_saved().len(), 1);
}
