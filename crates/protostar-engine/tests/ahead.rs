// SPDX-License-Identifier: MIT OR Apache-2.0
//! Frames read ahead for playback (ADR 0043): the frames after the
//! playhead, looping, several at once, dropped when passed or replayed.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use protostar_engine::{FrameJob, Play, ReadAhead, Stop};

fn until(what: &str, mut ok: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ok() {
        assert!(start.elapsed() < Duration::from_secs(10), "waited too long for {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

type Log = Arc<Mutex<Vec<i64>>>;

/// A job that takes `long` a frame, or less when stopped, noting each
/// frame begun; it gives `tag` and the frame.
fn job(tag: u32, long: Duration, log: &Log) -> FrameJob<(u32, i64)> {
    let log = Arc::clone(log);
    Arc::new(move |frame, stop: &Stop| {
        log.lock().unwrap().push(frame);
        let start = Instant::now();
        while start.elapsed() < long && !stop.is_stopped() {
            std::thread::sleep(Duration::from_millis(1));
        }
        (tag, frame)
    })
}

fn sorted(log: &Log) -> Vec<i64> {
    let mut v = log.lock().unwrap().clone();
    v.sort_unstable();
    v
}

fn play(first: i64, last: i64, from: i64, step: i64, ahead: usize) -> Play {
    Play { first, last, from, step, ahead }
}

#[test]
fn it_reads_the_frames_after_the_playhead() {
    let log = Log::default();
    let ra = ReadAhead::new(2, || {});
    ra.play(play(1, 10, 1, 1, 4), job(0, Duration::ZERO, &log));
    until("four ready", || ra.ready() == 4);
    assert_eq!(sorted(&log), [1, 2, 3, 4], "no further than asked");
    assert_eq!(ra.take(1), Some((0, 1)));
    until("the next one", || ra.ready() == 4);
    assert_eq!(sorted(&log), [1, 2, 3, 4, 5]);
    assert_eq!(ra.take(2), Some((0, 2)));
}

#[test]
fn it_loops_and_plays_backwards() {
    let log = Log::default();
    let ra = ReadAhead::new(2, || {});
    ra.play(play(1, 10, 9, 1, 4), job(0, Duration::ZERO, &log));
    until("four ready", || ra.ready() == 4);
    assert_eq!(sorted(&log), [1, 2, 9, 10], "past the last frame, the first");

    let log = Log::default();
    ra.play(play(1, 10, 2, -1, 3), job(1, Duration::ZERO, &log));
    until("three ready", || ra.ready() == 3);
    assert_eq!(sorted(&log), [1, 2, 10]);
    assert_eq!(ra.take(2), Some((1, 2)));
    assert_eq!(ra.take(1), Some((1, 1)));
    until("the frame before the first: the last", || ra.ready() == 3);
    assert_eq!(ra.take(10), Some((1, 10)));

    // A range shorter than the read-ahead reads each frame once.
    let log = Log::default();
    ra.play(play(5, 6, 5, 1, 24), job(2, Duration::ZERO, &log));
    until("both ready", || ra.ready() == 2);
    assert_eq!(sorted(&log), [5, 6]);
}

#[test]
fn playing_again_drops_what_was_read() {
    let log = Log::default();
    let ra = ReadAhead::new(2, || {});
    ra.play(play(1, 10, 1, 1, 3), job(0, Duration::ZERO, &log));
    until("three ready", || ra.ready() == 3);
    // The comp changed: the same frames with the new job.
    ra.play(play(1, 10, 1, 1, 3), job(1, Duration::ZERO, &log));
    until("three ready again", || ra.ready() == 3);
    assert_eq!(ra.take(1), Some((1, 1)), "from the new job");
    ra.stop();
    assert_eq!(ra.ready(), 0);
    assert_eq!(ra.take(2), None);
}

#[test]
fn frames_render_side_by_side() {
    let log = Log::default();
    let ra = ReadAhead::new(4, || {});
    let start = Instant::now();
    ra.play(play(1, 100, 1, 1, 4), job(0, Duration::from_millis(200), &log));
    until("four ready", || ra.ready() == 4);
    assert!(start.elapsed() < Duration::from_millis(700), "four at once, not one after another: {:?}", start.elapsed());
}

#[test]
fn a_jump_stops_what_it_passes_and_renders_its_frame_first() {
    let begun = Log::default();
    let stopped = Log::default();
    let go = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let job: FrameJob<i64> = {
        let (begun, stopped, go) = (Arc::clone(&begun), Arc::clone(&stopped), Arc::clone(&go));
        Arc::new(move |frame, stop: &Stop| {
            begun.lock().unwrap().push(frame);
            loop {
                if stop.is_stopped() {
                    stopped.lock().unwrap().push(frame);
                    return frame;
                }
                if go.load(std::sync::atomic::Ordering::Relaxed) {
                    return frame;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        })
    };
    let ra = ReadAhead::new(3, || {});
    ra.play(play(1, 100, 1, 1, 3), job);
    until("frame 1 begun", || begun.lock().unwrap().len() == 1);
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(sorted(&begun), [1], "the first frame renders alone");
    go.store(true, std::sync::atomic::Ordering::Relaxed);
    until("three ready", || ra.ready() == 3);
    go.store(false, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(ra.take(1), Some(1));
    until("frame 4 begun", || sorted(&begun).contains(&4));

    // Frame 50 isn't ready: the playhead jumps there, frame 4, now behind
    // it, is stopped, and frame 50 renders alone until it is ready.
    assert_eq!(ra.take(50), None);
    until("frame 4 stopped", || sorted(&stopped) == [4]);
    until("frame 50 begun", || sorted(&begun).contains(&50));
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(sorted(&begun), [1, 2, 3, 4, 50]);
    go.store(true, std::sync::atomic::Ordering::Relaxed);
    until("three ready", || ra.ready() == 3);
    assert_eq!(sorted(&begun), [1, 2, 3, 4, 50, 51, 52]);
}

#[test]
fn a_frame_that_panics_is_skipped() {
    let ra: ReadAhead<i64> = ReadAhead::new(1, || {});
    ra.play(
        play(1, 10, 1, 1, 3),
        Arc::new(|frame, _: &Stop| {
            assert!(frame != 2, "frame 2 panics");
            frame
        }),
    );
    until("frame 1 ready", || ra.ready() == 1);
    assert_eq!(ra.take(1), Some(1));
    assert_eq!(ra.take(2), None);
    until("frame 3", || ra.take(3).is_some());
}
