// SPDX-License-Identifier: MIT OR Apache-2.0
//! M10's exit (phase-2.md): draw an animated garbage matte on a moving
//! plate in the viewer, and play the key back at the plate's frame rate.
//! Driven as the artist would, by clicks, drags and keys, off screen; the
//! clock is the real one.

mod common;

use std::time::{Duration, Instant};

use common::{app, click_card, drag, node_id, over_viewer, settle, shoot, shot1, steps, temp};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use protostar_app::roto::shapes_at;
use protostar_app::{App, Options};
use protostar_graph::shape::Shape;
use serde_json::json;

type Win = Harness<'static, App>;

/// Where a format pixel is on screen.
fn on_screen(h: &Win, at: [f64; 2]) -> Pos2 {
    h.state().viewer.view_at.unwrap().to_screen(at)
}

fn click(h: &mut Win, at: [f64; 2]) {
    let p = on_screen(h, at);
    h.hover_at(p);
    h.step();
    h.drag_at(p);
    h.step();
    h.drop_at(p);
    h.step();
}

fn shapes(h: &Win, frame: f64) -> Vec<Shape> {
    let comp = h.state().session().comp();
    shapes_at(&comp.node(node_id(h, "Garbage")).unwrap().params["shapes"], frame)
}

fn undo_count(h: &Win) -> usize {
    h.state().session().log().0.len()
}

#[test]
fn draw_an_animated_garbage_matte_and_play_the_key_back_at_the_plates_rate() {
    let dir = temp("exit-time");
    let comp = shot1(&dir);
    let Some(mut h) = app(Options { comp: Some(comp), ..Options::default() }, [1700.0, 950.0]) else { return };

    // The shot without its garbage matte, the plate in the viewer.
    let garbage = node_id(&h, "Garbage");
    h.state_mut().send(json!({"cmd": "param.set", "node": garbage, "param": "shapes", "value": []}));
    click_card(&mut h, "Plate");
    h.key_press(Key::Num1);
    settle(&mut h);
    let before = undo_count(&h);

    // Select the Roto: it is empty, so it is ready to draw in.
    click_card(&mut h, "Garbage");
    assert!(h.state().viewer.roto.draw, "an empty Roto starts with Draw");
    for p in [[300.0, 30.0], [700.0, 30.0], [780.0, 300.0], [700.0, 520.0]] {
        click(&mut h, p);
    }
    shoot(&mut h, "time_draft");
    click(&mut h, [190.0, 520.0]);
    click(&mut h, [300.0, 30.0]);
    steps(&mut h, 2);
    let s = shapes(&h, 1001.0);
    assert_eq!((s.len(), s[0].points.len()), (1, 5), "closed on its first point");
    let first = s[0].points[0].at;
    assert!((first[0] - 300.0).abs() < 1.0 && (first[1] - 30.0).abs() < 1.0, "drawn where clicked: {first:?}");
    assert_eq!(undo_count(&h), before + 1, "a shape is one undo step");

    // It follows the subject: drawing set a key at the first frame, and the
    // outline dragged along at the last sets another.
    let p = on_screen(&h, [500.0, 300.0]);
    h.get_by_role_and_label(Role::CheckBox, "Invert shape").click();
    steps(&mut h, 2);
    assert!(shapes(&h, 1001.0)[0].invert, "the recipe's garbage is what to throw away: all outside the shape");
    h.hover_at(p);
    assert!(h.query_by_label("◆ Key shapes").is_some() && h.query_by_label("1 key").is_some());
    h.get_by_label("Last frame").click();
    settle(&mut h);
    assert_eq!(h.state().frame, 1024.0);
    let (a, b) = (on_screen(&h, [490.0, 30.0]), on_screen(&h, [460.0, 42.0]));
    drag(&mut h, a, b);
    shoot(&mut h, "time_drag");
    settle(&mut h);
    let moved = shapes(&h, 1024.0)[0].points[0].at;
    assert!((moved[0] - first[0] + 30.0).abs() < 1.5 && (moved[1] - first[1] - 12.0).abs() < 1.5, "{moved:?}");
    assert_eq!(shapes(&h, 1001.0)[0].points[0].at, first, "the first key stays");
    let half = shapes(&h, 1012.5)[0].points[0].at;
    assert!((half[0] - (first[0] + moved[0]) / 2.0).abs() < 0.01, "and it moves between them");
    assert_eq!(undo_count(&h), before + 3, "Invert shape and the drag are one step each");
    h.get_by_label("First frame").click();
    h.step();
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    settle(&mut h);
    assert_eq!(h.state().frame, 1024.0, "Shift+→ goes to the next key");
    assert!(h.query_by_label("2 keys").is_some());
    shoot(&mut h, "time_matte");

    // The key viewed.
    click_card(&mut h, "GreenScreenKey");
    h.key_press(Key::Num2);
    settle(&mut h);
    assert!(h.state().viewer.error.is_none(), "{:?}", h.state().viewer.error);

    // The star is kept, orange over the new background.
    let view = h.state().viewer.view_at.unwrap();
    let at = (view.to_screen([482.0, 265.0]) - view.rect.min) * view.ppp;
    let (w, _, px) = h.state().viewer.read_back(0).unwrap();
    let [r, _, b, _] = px[at.y as usize * w as usize + at.x as usize];
    assert!(r > 150 && b < 100, "the subject is in the key: red {r}, blue {b}");

    // Play. Every frame is shown, in order, looping.
    over_viewer(&mut h);
    h.key_press(Key::P);
    let start = Instant::now();
    let mut seen: Vec<(i64, Instant)> = Vec::new();
    while seen.len() < 24 * 4 {
        h.step();
        assert!(h.state().playing(), "still playing: {:?}", h.state().viewer.error);
        assert!(start.elapsed() < Duration::from_secs(90), "{} frames in 90 s", seen.len());
        let f = h.state().viewer.shown_frame().unwrap() as i64;
        if seen.last().is_none_or(|(l, _)| *l != f) {
            seen.push((f, Instant::now()));
        }
    }
    for w in seen.windows(2) {
        let next = if w[0].0 == 1024 { 1001 } else { w[0].0 + 1 };
        assert_eq!(w[1].0, next, "no frame skipped");
    }
    let rate = |s: &[(i64, Instant)]| (s.len() - 1) as f64 / s[s.len() - 1].1.duration_since(s[0].1).as_secs_f64();
    let (once, then) = (rate(&seen[..24]), rate(&seen[48..]));
    println!("the first time round {once:.1} fps, then {then:.1} of 24");
    assert_eq!(h.state().viewer.kept.len(), 24, "every frame is held for the next time round");
    assert!((then - 24.0).abs() < 1.0, "plays at the plate's rate: {then:.2} fps");
    shoot(&mut h, "time_playing");

    // Stopped, the frame it is on shows without rendering again, and it is
    // what a render of that frame gives.
    h.key_press(Key::P);
    steps(&mut h, 2);
    assert!(!h.state().playing() && h.state().viewer.settled());
    let played = h.state().viewer.read_back(0).unwrap().2;
    h.state_mut().viewer.reset();
    settle(&mut h);
    assert!(h.state().viewer.read_back(0).unwrap().2 == played, "a played frame is the frame");
}
