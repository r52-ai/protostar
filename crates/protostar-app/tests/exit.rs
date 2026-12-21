// SPDX-License-Identifier: MIT OR Apache-2.0
//! M8's exit (phase-2.md): open shot 1's example comp, view every node in
//! slots, wipe two, and save, with no edit that isn't a command. Driven as
//! the artist would: clicks and keys, off screen.

mod common;

use common::{app, click_card, over_viewer, settle, shot1, slash, steps, temp};
use egui::{Key, Modifiers};
use protostar_app::Options;
use protostar_commands::Session;
use protostar_graph::{Graph, Id};
use serde_json::json;

const DIGITS: [Key; 10] =
    [Key::Num0, Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];

const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };

/// Every node by name, with the group it is in, the comp's own first.
fn nodes(g: &Graph, level: Option<&str>, out: &mut Vec<(Id, String, Option<String>)>) {
    for (id, n) in &g.nodes {
        out.push((*id, n.name.clone(), level.map(str::to_owned)));
    }
    for n in g.nodes.values() {
        if let Some(inner) = &n.graph {
            nodes(inner, Some(&n.name), out);
        }
    }
}

/// How many colours a viewer image shows.
fn colours(px: &[[u8; 4]]) -> usize {
    px.iter().collect::<std::collections::BTreeSet<_>>().len()
}

#[test]
fn open_shot_1_view_every_node_in_slots_wipe_two_and_save() {
    let dir = temp("exit");
    let comp = shot1(&dir);
    let original = std::fs::read(&comp).unwrap();
    let Some(mut h) = app(Options { comp: Some(comp.clone()), ..Options::default() }, [1600.0, 900.0]) else {
        return;
    };

    // Every node, each in the next slot: click its card, press the slot's key.
    let mut all = Vec::new();
    nodes(&h.state().session().comp().graph, None, &mut all);
    assert!(all.len() >= 18, "shot 1's comp has its {} nodes", all.len());
    let mut at: Option<&str> = None;
    for (i, (id, name, group)) in all.iter().enumerate() {
        let slot = ((i + 1) % 10) as u8;
        if group.as_deref() != at {
            // Into the group: its card, then Enter.
            click_card(&mut h, group.as_deref().unwrap());
            h.key_press(Key::Enter);
            steps(&mut h, 3);
            at = group.as_deref();
        }
        click_card(&mut h, name);
        h.key_press(DIGITS[slot as usize]);
        settle(&mut h);
        let s = h.state();
        assert_eq!(s.session().comp().viewer.slots.get(&slot.to_string()), Some(id), "{name} in slot {slot}");
        assert_eq!(s.viewer.shown, slot);
        assert!(s.viewer.error.is_none(), "{name}: {:?}", s.viewer.error);
        assert!(s.viewer.has_image(0), "{name} rendered");
        let (_, _, px) = s.viewer.read_back(0).unwrap();
        // A garbage matte is a flat shape; anything else shows more.
        assert!(colours(&px) >= 2, "{name} shows only {} colours", colours(&px));
    }

    // Wipe two: the plate in 1 and the comp's result in 2, then W.
    let find = |n: &str| all.iter().find(|(_, name, _)| name == n).map(|(id, ..)| *id).unwrap();
    let (plate, result) = (find("Plate"), find("GreenScreenKey"));
    h.key_press(Key::Escape);
    steps(&mut h, 2);
    click_card(&mut h, "Plate");
    h.key_press(Key::Num1);
    click_card(&mut h, "GreenScreenKey");
    h.key_press(Key::Num2);
    h.step();
    over_viewer(&mut h);
    h.key_press(Key::W);
    settle(&mut h);
    {
        let s = h.state();
        let v = &s.session().comp().viewer;
        assert_eq!((v.slots["1"], v.slots["2"]), (plate, result));
        assert!(v.wipe.on && v.wipe.a == "1" && v.wipe.b == "2", "{:?}", v.wipe);
        assert!(s.viewer.has_image(0) && s.viewer.has_image(1), "both sides render");
    }
    // On screen: A left of the line, B right of it.
    let rect = h.state().viewer.image_rect.unwrap();
    let (w, _, a) = h.state().viewer.read_back(0).unwrap();
    let (_, _, b) = h.state().viewer.read_back(1).unwrap();
    let shot = h.render().unwrap();
    let ppp = h.ctx.pixels_per_point();
    let line = rect.min.x + rect.width() * 0.5;
    let at = |x: f32, y: f32| {
        let (sx, sy) = ((x * ppp) as u32, (y * ppp) as u32);
        let (vx, vy) = (((x - rect.min.x) * ppp) as usize, ((y - rect.min.y) * ppp) as usize);
        (shot.get_pixel(sx, sy).0, vy * w as usize + vx)
    };
    let y = rect.center().y;
    let (left, i) = at(line - rect.width() * 0.2, y);
    assert_eq!(&left[..3], &a[i][..3], "left of the wipe is A");
    let (right, i) = at(line + rect.width() * 0.2, y);
    assert_eq!(&right[..3], &b[i][..3], "right of the wipe is B");
    assert_ne!(a[i], b[i], "the plate and the key differ there");

    // Save.
    h.key_press_modifiers(CTRL, Key::S);
    h.step();
    assert!(!h.state().session().unsaved(), "saved");
    let saved = std::fs::read_to_string(&comp).unwrap();
    assert!(saved.contains("\"wipe\""), "the wipe is saved with the comp");

    // No edit that isn't a command: the commands the app sent, replayed on
    // the comp as it was, give the comp it saved.
    let replay = dir.join("replay.comp");
    std::fs::write(&replay, &original).unwrap();
    let (reg, _) = protostar_nodes::standard();
    let (mut s, _) = Session::open(reg, &replay).unwrap();
    s.journal = false;
    for c in &h.state().sent {
        let cmd = c["cmd"].as_str().unwrap();
        if cmd.starts_with("session.") {
            continue;
        }
        let r = s.handle(c.clone(), "ui");
        assert_eq!(r["ok"], json!(true), "{c} gave {r}");
    }
    let saved_comp = protostar_graph::Comp::from_text(&saved).unwrap();
    assert_eq!(s.comp().document(), saved_comp.document(), "the replayed commands give the saved comp");
    let edits = h.state().sent.iter().filter(|c| c["cmd"] != "session.open" && c["cmd"] != "session.save").count();
    println!("{} nodes viewed; {edits} commands; saved to {}", all.len(), slash(&comp));
}
