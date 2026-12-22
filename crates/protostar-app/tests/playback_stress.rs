// SPDX-License-Identifier: MIT OR Apache-2.0
//! Local playback measurement on an artist-provided comp. No edits, journal or output files.
mod common;

use common::{settle, shoot, started, steps};
use egui::{Key, Modifiers, vec2};
use egui_kittest::kittest::Queryable;
use protostar_app::Options;
use std::time::{Duration, Instant};

#[test]
#[ignore = "requires a GPU and PROTOSTAR_PLAY_COMP pointing to a comp with footage"]
fn play_and_resize() {
    let path = std::env::var_os("PROTOSTAR_PLAY_COMP").unwrap();
    let count = std::env::var("PROTOSTAR_PLAY_COUNT").ok().map(|x| x.parse::<usize>().unwrap()).unwrap_or(24);
    let resize = std::env::var_os("PROTOSTAR_PLAY_RESIZE").is_some();
    let adaptive = std::env::var_os("PROTOSTAR_PLAY_READY").is_some();
    let mut h = started(Options { comp: Some(path.into()), ..Options::default() }, [1600., 900.]).unwrap();
    let range = h.state().session().comp().settings.frames;
    if let Ok(at) = std::env::var("PROTOSTAR_PLAY_FROM") {
        h.state_mut().frame = at.parse().unwrap();
    }
    steps(&mut h, 3);
    settle(&mut h);
    assert!(h.state().viewer.error.is_none(), "{:?}", h.state().viewer.error);
    let scopes = std::env::var_os("PROTOSTAR_PLAY_SCOPES").is_some();
    if scopes {
        h.get_by_label("Scopes").click();
        steps(&mut h, 4);
        settle(&mut h);
        h.get_by_label("Scope layout");
    }
    let mut last = h.state().viewer.shown_frame().unwrap() as i64;
    let preparing = Instant::now();
    let start = if adaptive {
        let ctrl = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
        h.key_press_modifiers(ctrl, Key::P);
        let mut captured = false;
        while !h.state().playing() {
            h.step();
            assert!(h.state().viewer.error.is_none(), "{:?}", h.state().viewer.error);
            assert!(preparing.elapsed() < Duration::from_secs(90), "preparation stalled or cache too small");
            if !captured && h.state().viewer.kept.len() >= 24 {
                shoot(&mut h, "preparing");
                captured = true;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        eprintln!("prepared {} frames in {:.3}s", h.state().viewer.kept.len(), preparing.elapsed().as_secs_f64());
        Instant::now()
    } else {
        h.key_press(Key::P);
        preparing
    };
    let mut frames = 0;
    let mut changes = 0;
    let mut prev = Instant::now();
    eprintln!("start {last} resize {resize}, range {range:?}");
    while frames < count || resize && changes < 120 {
        if resize && frames >= 2 && changes < 120 {
            let f = ((changes as f32 * 0.11).cos() + 1.) * 0.5;
            h.set_size(vec2(705. + 1350. * f, 460. + 750. * f));
            changes += 1;
        }
        h.step();
        assert!(h.state().playing(), "stopped at {last}, {:?}", h.state().viewer.error);
        assert!(prev.elapsed() < Duration::from_secs(90), "stalled at {last}");
        let v = &h.state().viewer;
        let frame = v.shown_frame().unwrap() as i64;
        if frame != last {
            assert_eq!(frame, if last == range.last { range.first } else { last + 1 });
            frames += 1;
            eprintln!(
                "{frame} n={frames} elapsed={:.3} dt={:.3} changes={changes} cached={} bytes={}",
                start.elapsed().as_secs_f64(),
                prev.elapsed().as_secs_f64(),
                v.kept.len(),
                v.cached([range.first, range.last]).bytes
            );
            prev = Instant::now();
            last = frame;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    h.key_press(Key::P);
    steps(&mut h, 3);
    assert!(!h.state().playing());
    settle(&mut h);
    assert!(h.state().viewer.error.is_none());
    assert_eq!(h.state().viewer.shown_frame(), Some(h.state().frame));
    if scopes {
        h.set_size(vec2(1600., 900.));
        settle(&mut h);
        let at = format!(" · f{}", h.state().frame);
        let now = Instant::now();
        while h.query_by_label_contains(&at).is_none() {
            assert!(now.elapsed() < Duration::from_secs(5), "could not refresh the scopes at {at}");
            h.step();
            std::thread::sleep(Duration::from_millis(5));
        }
        h.get_by_label_contains("Above 1");
    }
}
