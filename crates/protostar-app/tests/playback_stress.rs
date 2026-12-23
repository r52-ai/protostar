// SPDX-License-Identifier: MIT OR Apache-2.0
//! Local playback measurement on an artist-provided comp. No edits, journal or output files.
mod common;

use common::{settle, shoot, started, steps};
use egui::{Key, Modifiers, vec2};
use egui_kittest::kittest::Queryable;
use protostar_app::Options;
use protostar_engine::Proxy;
use std::time::{Duration, Instant};

#[test]
#[ignore = "requires a GPU and PROTOSTAR_PLAY_COMP pointing to a comp with footage"]
fn play_and_resize() {
    let path = std::env::var_os("PROTOSTAR_PLAY_COMP").unwrap();
    let count = std::env::var("PROTOSTAR_PLAY_COUNT").ok().map(|x| x.parse::<usize>().unwrap()).unwrap_or(24);
    let resize = std::env::var_os("PROTOSTAR_PLAY_RESIZE").is_some();
    let adaptive = std::env::var_os("PROTOSTAR_PLAY_READY").is_some();
    let proxy_dir = std::env::var_os("PROTOSTAR_PLAY_DISK_DIR").map(std::path::PathBuf::from);
    let with_disk = proxy_dir.is_some();
    let opening = Instant::now();
    let mut h = started(Options { comp: Some(path.into()), proxy_dir, ..Options::default() }, [1600., 900.]).unwrap();
    eprintln!("open through initial settled view {:?}", opening.elapsed());
    if with_disk {
        h.state_mut().viewer.room.set_disk_budget(8);
        let disk = h.state().viewer.room.disk.as_ref().unwrap();
        let t = Instant::now();
        while !disk.status().ready {
            assert!(disk.status().error.is_none() && t.elapsed() < Duration::from_secs(30), "{:?}", disk.status());
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    let range = h.state().session().comp().settings.frames;
    let cancel_after = std::env::var("PROTOSTAR_PLAY_CANCEL_AFTER").ok().map(|v| v.parse::<usize>().unwrap());
    let expect_limit = std::env::var_os("PROTOSTAR_PLAY_EXPECT_LIMIT").is_some();
    assert!(cancel_after.is_none() || (adaptive && !expect_limit), "choose one adaptive cancellation test");
    assert!(!expect_limit || adaptive, "a limit check requires Play when ready");
    if let Ok(proxy) = std::env::var("PROTOSTAR_PLAY_PROXY") {
        h.state_mut().viewer.proxy = match proxy.as_str() {
            "full" => Proxy::Full,
            "half" => Proxy::Half,
            "quarter" => Proxy::Quarter,
            _ => panic!("unknown proxy {proxy}"),
        };
    }
    if let Ok(gb) = std::env::var("PROTOSTAR_PLAY_BUDGET_GB") {
        let gb = gb.parse().unwrap();
        assert!((0.5..=256.).contains(&gb));
        h.state_mut().viewer.room.gb = gb;
    }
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
            let v = &h.state().viewer;
            let bytes = v.cached([range.first, range.last]).bytes;
            assert!(bytes <= v.room.bytes());
            let limited = h.query_by_label_contains("Cache too small").is_some();
            if limited || cancel_after.is_some_and(|n| v.kept.len() >= n) {
                assert_eq!(limited, expect_limit, "unexpected cache limit");
                assert!(v.preparing() && !h.state().playing());
                let reason = if limited { "limited" } else { "cancel requested" };
                eprintln!("{reason} at {} frames, {bytes} bytes of {}", v.kept.len(), v.room.bytes());
                let cancel = Instant::now();
                h.key_press(Key::Escape);
                steps(&mut h, 3);
                assert!(!h.state().viewer.preparing() && !h.state().playing());
                eprintln!("cancelled in {:?}", cancel.elapsed());
                settle(&mut h);
                assert_eq!(h.state().viewer.shown_frame(), Some(last as f64));
                assert!(!h.state().playing());
                return;
            }
            if !captured && h.state().viewer.kept.len() >= 24 {
                shoot(&mut h, "preparing");
                captured = true;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(!expect_limit && cancel_after.is_none(), "playback began before intended cancellation");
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
            assert!(v.cached([range.first, range.last]).bytes <= v.room.bytes());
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
    if let Ok(passes) = std::env::var("PROTOSTAR_PLAY_SWEEPS") {
        // Alternate opposite ends of the range to exercise long jumps.
        // Measure app acknowledgement, independent of monitor refresh.
        let passes: usize = passes.parse().unwrap();
        let range = [range.first, range.last];
        let held = h.state().viewer.cached(range);
        assert!(passes > 0 && held.of > 1);
        assert_eq!(held.frames, held.of, "play the entire range first");
        let mut samples = Vec::new();
        for _ in 0..passes {
            let mut targets = range[0]..=range[1];
            let mut high = h.state().frame == range[0] as f64;
            while let Some(target) = if high { targets.next_back() } else { targets.next() } {
                high = !high;
                assert_ne!(h.state().frame, target as f64);
                let then = Instant::now();
                h.state_mut().frame = target as f64;
                loop {
                    h.step();
                    let v = &h.state().viewer;
                    assert!(v.error.is_none() && then.elapsed() < Duration::from_secs(5), "seek failed at {target}");
                    if v.shown_frame() == Some(target as f64) {
                        samples.push(then.elapsed());
                        let now = v.cached(range);
                        assert_eq!((now.frames, now.bytes), (held.frames, held.bytes));
                        assert!(now.bytes <= v.room.bytes());
                        break;
                    }
                }
            }
        }
        samples.sort_unstable();
        let n = samples.len();
        assert_eq!(n, passes * held.of);
        eprintln!(
            "cached seeks {n}, p95 {:?}, worst {:?}, held {} bytes",
            samples[(n * 95).div_ceil(100) - 1],
            samples[n - 1],
            held.bytes
        );
    }
    if let Some(disk) = &h.state().viewer.room.disk {
        let t = Instant::now();
        while disk.status().queued > 0 {
            assert!(t.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(5));
        }
        let result = disk.status();
        eprintln!("disk {result:?}");
        assert!(result.error.is_none() && result.bytes <= (8u64 << 30));
        if h.state().viewer.proxy == Proxy::Full {
            assert_eq!(result.hits + result.misses, 0);
        } else {
            assert!(result.hits + result.writes > 0);
        }
    }
}
