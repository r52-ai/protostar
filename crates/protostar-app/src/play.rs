// SPDX-License-Identifier: MIT OR Apache-2.0
//! Playback (ADR 0047): the clock that says when the next frame is due, and
//! the frames already played, kept so the next time round needs no render.
//!
//! Every frame is shown, in order, never faster than the comp's rate. A
//! frame that isn't ready holds the one before it, and the rate shown says
//! so; none is skipped, as an artist checking a key has to see each one.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use protostar_engine::{FrameJob, Play, ReadAhead};

/// Frames rendered at once, and held ready ahead of the playhead (ADR 0043).
pub const AT_ONCE: usize = 3;
pub const AHEAD: usize = 8;
/// What the kept frames may take, in bytes of textures, where the card
/// doesn't say how much memory it has.
pub const KEEP: usize = 2 << 30;

/// What to play, as the app asks for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Playing {
    /// The range, inclusive; playback loops in it.
    pub first: i64,
    pub last: i64,
    /// 1 forward, -1 backward.
    pub step: i64,
}

impl Playing {
    /// The frame after `frame`, looping.
    #[must_use]
    pub fn next(&self, frame: i64) -> i64 {
        let n = (self.last - self.first + 1).max(1);
        self.first + (frame - self.first + self.step).rem_euclid(n)
    }
}

/// Estimate how much of the range must be ready before we can play it
/// while the remaining frames render. Only new completions measure speed.
#[derive(Debug)]
pub(crate) struct Lead {
    start: Instant,
    initial: usize,
    samples: VecDeque<(Instant, usize)>,
}

impl Lead {
    pub(crate) fn new(now: Instant, held: usize) -> Self {
        Self { start: now, initial: held, samples: VecDeque::from([(now, held)]) }
    }

    /// A start threshold and the observed production rate. A cached
    /// island beyond a gap cannot cover that gap's deadline.
    pub(crate) fn target(&mut self, now: Instant, held: usize, frames: usize, fps: f64) -> (usize, Option<f64>) {
        if held >= frames {
            return (frames, None);
        }
        if held < self.samples.back().unwrap().1 {
            *self = Self::new(now, held);
        }
        if held > self.samples.back().unwrap().1 {
            self.samples.push_back((now, held));
            while self.samples.len() > 2 && held - self.samples[1].1 >= 24 {
                self.samples.pop_front();
            }
        }
        let made = held - self.initial;
        if made < AHEAD {
            return (frames, None);
        }
        let rate = |from, count: usize| count as f64 / now.duration_since(from).as_secs_f64().max(0.001);
        let (recent, count) = self.samples[0];
        let average = rate(self.start, made);
        // A difficult section should temper the estimate without making
        // the entire remaining shot look as expensive as those few frames.
        // Cap the effect of a fast burst at 5% of the cumulative rate.
        let speed = 0.8 * average + 0.2 * (1.25 * average).min(rate(recent, held - count));
        // Leave 20% of the measured throughput in reserve for complex
        // sections. The first advance is due immediately, hence the +1.
        let needed = 1.0 + (frames - 1) as f64 * (1.0 - 0.80 * speed / fps.max(1.0));
        ((needed.ceil() as usize).max(AHEAD + 1).min(frames), Some(speed))
    }
}

/// When the next frame is due, and how fast they have been coming.
#[derive(Clone, Debug)]
pub struct Clock {
    period: Duration,
    due: Instant,
    shown: VecDeque<Instant>,
}

impl Clock {
    #[must_use]
    pub fn new(fps: f64, now: Instant) -> Self {
        Self { period: Duration::from_secs_f64(1.0 / fps.clamp(1.0, 1000.0)), due: now, shown: VecDeque::new() }
    }

    /// How long until the next frame is due: zero when it is.
    #[must_use]
    pub fn wait(&self, now: Instant) -> Duration {
        self.due.saturating_duration_since(now)
    }

    /// A frame was shown at `now`. The next is due a period after this one
    /// was, so a small delay is made up and the rate holds; after a longer
    /// one the clock starts again from now, or it would rush to catch up.
    pub fn show(&mut self, now: Instant) {
        self.due = if now.saturating_duration_since(self.due) > self.period { now } else { self.due } + self.period;
        self.shown.push_back(now);
        while self.shown.len() > 25 {
            self.shown.pop_front();
        }
    }

    /// Frames a second over the last second or so; `None` until there are
    /// enough to say.
    #[must_use]
    pub fn rate(&self) -> Option<f64> {
        if self.shown.len() < 6 {
            return None;
        }
        let t = self.shown.back()?.duration_since(*self.shown.front()?).as_secs_f64();
        (t > 0.0).then(|| (self.shown.len() - 1) as f64 / t)
    }
}

/// Played frames, kept while nothing they were made from changes. When
/// full it keeps what it has: in a loop longer than it holds, letting go of
/// the oldest would mean none was ever still there when its turn came.
pub struct Kept<K, T> {
    key: Option<K>,
    frames: HashMap<i64, (T, usize)>,
    bytes: usize,
    budget: usize,
    /// A frame was turned away for want of room.
    full: bool,
}

impl<K, T> std::fmt::Debug for Kept<K, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Kept").field("frames", &self.frames.len()).field("bytes", &self.bytes).finish_non_exhaustive()
    }
}

impl<K: PartialEq, T: Clone> Kept<K, T> {
    #[must_use]
    pub fn new(budget: usize) -> Self {
        Self { key: None, frames: HashMap::new(), bytes: 0, budget, full: false }
    }

    /// Keeps frames made from `key`, dropping any made from another.
    pub fn start(&mut self, key: K) {
        if self.key.as_ref() != Some(&key) {
            self.clear();
            self.key = Some(key);
        }
    }

    pub fn clear(&mut self) {
        self.key = None;
        self.frames.clear();
        self.bytes = 0;
        self.full = false;
    }

    /// Changes what the frames may take. Those that no longer fit go, the
    /// last of the range first.
    pub fn set_budget(&mut self, budget: usize) {
        if budget == self.budget {
            return;
        }
        (self.budget, self.full) = (budget, false);
        let mut order: Vec<i64> = self.frames.keys().copied().collect();
        order.sort_unstable();
        while self.bytes > self.budget
            && let Some((_, b)) = order.pop().and_then(|f| self.frames.remove(&f))
        {
            (self.bytes, self.full) = (self.bytes - b, true);
        }
    }

    /// What the frames take, in bytes, and whether one didn't fit.
    #[must_use]
    pub fn room(&self) -> (usize, bool) {
        (self.bytes, self.full)
    }

    pub fn put(&mut self, key: &K, frame: i64, value: T, bytes: usize) {
        if self.key.as_ref() != Some(key) || self.frames.contains_key(&frame) {
            return;
        }
        if bytes > self.budget.saturating_sub(self.bytes) {
            self.full = true;
            return;
        }
        self.bytes += bytes;
        self.frames.insert(frame, (value, bytes));
    }

    #[must_use]
    pub fn get(&self, key: &K, frame: i64) -> Option<T> {
        if self.key.as_ref() != Some(key) {
            return None;
        }
        self.frames.get(&frame).map(|(v, _)| v.clone())
    }

    /// The frames held for `key`, in order.
    #[must_use]
    pub fn frames(&self, key: &K) -> Vec<i64> {
        if self.key.as_ref() != Some(key) {
            return Vec::new();
        }
        let mut f: Vec<i64> = self.frames.keys().copied().collect();
        f.sort_unstable();
        f
    }

    /// Count both total and consecutive held frames, starting at the
    /// playhead and wrapping once. Never scan a huge unrendered range.
    pub(crate) fn coverage(&self, key: &K, playing: Playing, from: i64) -> (usize, usize) {
        if self.key.as_ref() != Some(key) {
            return (0, 0);
        }
        let total = self.frames.keys().filter(|f| (playing.first..=playing.last).contains(*f)).count();
        let mut next = from;
        let mut ready = 0;
        while ready < total && self.frames.contains_key(&next) {
            ready += 1;
            next = playing.next(next);
        }
        (total, ready)
    }
}

/// A playback in progress: what it plays, and its clock.
pub struct Player<K, T: Send + 'static> {
    ahead: ReadAhead<T>,
    /// A paused playhead with its first window queued, but no running clock.
    primed: Option<(K, Playing, i64)>,
    now: Option<Run<K>>,
    filling: Option<Filling<K>>,
}

struct Run<K> {
    key: K,
    playing: Playing,
    at: i64,
    clock: Clock,
    /// The range fill owns the queue. Presentation reads the retained
    /// frames directly without rewinding the producer to the playhead.
    following: bool,
}

/// A range being cached: for what, the frame waited for, and how many are
/// left, that one included.
struct Filling<K> {
    key: K,
    playing: Playing,
    from: i64,
    next: i64,
    left: i64,
}

impl<K, T: Send + 'static> std::fmt::Debug for Player<K, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Player").field("ahead", &self.ahead).field("playing", &self.now.is_some()).finish()
    }
}

impl<K: PartialEq, T: Send + 'static> Player<K, T> {
    /// `done` is called on the render threads as each frame is ready.
    #[must_use]
    pub fn new(done: impl Fn() + Send + Sync + 'static) -> Self {
        Self { ahead: ReadAhead::new(AT_ONCE, done), primed: None, now: None, filling: None }
    }

    /// Without advancing the head the queue can render at most AHEAD frames.
    /// Play can inherit both ready frames and unfinished work from this window.
    pub fn prime(&mut self, key: K, playing: Playing, from: i64, job: FrameJob<T>) {
        if self.now.is_some() || self.filling.is_some() {
            return;
        }
        let Playing { first, last, step } = playing;
        self.ahead.play(Play { first, last, from: playing.next(from), step, ahead: AHEAD }, job);
        self.primed = Some((key, playing, from));
    }

    pub fn stop_priming(&mut self) {
        if self.primed.take().is_some() {
            self.ahead.stop();
        }
    }

    /// Plays `playing` from the frame after `from` with `job`, unless that
    /// is what is playing already.
    pub fn play(&mut self, key: K, playing: Playing, from: i64, fps: f64, job: impl FnOnce() -> FrameJob<T>) {
        if self.now.as_ref().is_some_and(|run| {
            run.key == key && run.playing == playing && run.at == from && run.following == self.filling.is_some()
        }) {
            return;
        }
        let following = self.now.is_none()
            && self
                .filling
                .as_ref()
                .is_some_and(|fill| fill.key == key && fill.playing == playing && fill.from == from);
        if !following && !self.primed.take().is_some_and(|(k, p, f)| k == key && p == playing && f == from) {
            self.filling = None;
            let Playing { first, last, step } = playing;
            self.ahead.play(Play { first, last, from: playing.next(from), step, ahead: AHEAD }, job());
        }
        // A changed comp plays on without losing the beat.
        let clock = match self.now.take() {
            Some(run) if run.playing == playing => run.clock,
            _ => Clock::new(fps, Instant::now()),
        };
        self.now = Some(Run { key, playing, at: from, clock, following });
    }

    pub fn stop(&mut self) {
        if self.now.take().is_some() {
            self.filling = None;
            self.ahead.stop();
        }
    }

    /// Renders every frame of `playing`'s range with `job`, from `from` on,
    /// as fast as they come and without showing them.
    pub fn fill(&mut self, key: K, playing: Playing, from: i64, job: FrameJob<T>) {
        let Playing { first, last, .. } = playing;
        self.primed = None;
        let next = from.clamp(first, last);
        self.now = None;
        self.ahead.play(Play { first, last, from: next, step: 1, ahead: AHEAD }, job);
        let playing = Playing { step: 1, ..playing };
        self.filling = Some(Filling { key, playing, from: next, next, left: last - first + 1 });
    }

    /// Whether a range is being cached.
    #[must_use]
    pub fn filling(&self) -> bool {
        self.filling.is_some()
    }

    pub fn stop_filling(&mut self) {
        if self.filling.take().is_some() {
            self.ahead.stop();
        }
    }

    /// Goes on caching the range for `key`, passing each frame that is
    /// ready to `goes_on`. It ends with the range, when `goes_on` says no,
    /// and when the key is another.
    pub fn go_on(&mut self, key: &K, mut goes_on: impl FnMut(T) -> bool) {
        while let Some(f) = &mut self.filling {
            if f.key != *key || f.left == 0 {
                self.stop_filling();
                return;
            }
            let Some(v) = self.ahead.take(f.next) else { return };
            (f.next, f.left) = (f.playing.next(f.next), f.left - 1);
            if !goes_on(v) {
                self.stop_filling();
            }
        }
    }

    /// The frame after `at`, when it is due and ready; or how long to wait
    /// before asking again. While a range fill owns the queue, `cached`
    /// supplies the retained frame, or None while it is still rendering.
    pub fn turn(&mut self, at: i64, cached: impl FnOnce(i64) -> Option<T>) -> Result<(i64, T), Duration> {
        let Some(run) = &mut self.now else { return Err(Duration::MAX) };
        let now = Instant::now();
        let wait = run.clock.wait(now);
        if !wait.is_zero() {
            return Err(wait);
        }
        let next = run.playing.next(at);
        let image = if run.following { cached(next) } else { self.ahead.take(next) };
        match image {
            Some(v) => {
                run.at = next;
                run.clock.show(now);
                Ok((next, v))
            }
            // The thread that finishes it asks for a repaint; this is only
            // in case that is missed.
            None => Err(Duration::from_millis(50)),
        }
    }

    /// Frames a second lately.
    #[must_use]
    pub fn rate(&self) -> Option<f64> {
        self.now.as_ref()?.clock.rate()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn playing_loops_either_way() {
        let p = Playing { first: 10, last: 12, step: 1 };
        assert_eq!([10, 11, 12].map(|f| p.next(f)), [11, 12, 10]);
        let p = Playing { step: -1, ..p };
        assert_eq!([10, 11, 12].map(|f| p.next(f)), [12, 10, 11]);
        // From outside the range it lands in it.
        assert!((10..=12).contains(&p.next(400)));
    }

    #[test]
    fn the_clock_makes_up_a_small_delay_and_not_a_long_one() {
        let t = Instant::now();
        let ms = Duration::from_millis;
        let mut c = Clock::new(25.0, t);
        assert_eq!(c.wait(t), Duration::ZERO);
        c.show(t);
        assert_eq!(c.wait(t), ms(40));
        // 10 ms late: the next comes 30 ms later, on the beat.
        c.show(t + ms(50));
        assert_eq!(c.wait(t + ms(50)), ms(30));
        // Half a second late: a whole period from now, no rush.
        c.show(t + ms(580));
        assert_eq!(c.wait(t + ms(580)), ms(40));
    }

    #[test]
    fn the_rate_is_of_the_frames_shown() {
        let t = Instant::now();
        let mut c = Clock::new(25.0, t);
        for i in 0..10 {
            assert_eq!(c.rate().is_some(), i > 5);
            c.show(t + Duration::from_millis(50 * i));
        }
        assert!((c.rate().unwrap() - 20.0).abs() < 0.01);
    }

    #[test]
    fn readiness_uses_new_work_and_a_safety_margin_at_the_shot_rate() {
        let start = Instant::now();
        let mut lead = Lead::new(start, 20);
        assert_eq!(lead.target(start, 20, 226, 24.0), (226, None));
        // Twenty existing hits don't count as throughput. 100 new frames
        // in 7.5s can cover 100 more frames over the next 225 intervals.
        let now = start + Duration::from_millis(7500);
        let (goal, speed) = lead.target(now, 120, 226, 24.0);
        assert_eq!(goal, 126);
        assert!((speed.unwrap() - 100.0 / 7.5).abs() < 0.001);
        assert!(lead.target(now, 120, 226, 48.0).0 > goal);
        assert_eq!(lead.target(now, 90, 226, 24.0), (226, None), "eviction discards the estimate");
        assert_eq!(lead.target(now, 226, 226, 24.0).0, 226);
        let mut fast = Lead::new(start, 1);
        assert_eq!(fast.target(start + Duration::from_millis(100), 9, 100, 24.0).0, AHEAD + 1);
        assert_eq!(fast.target(now, 4, 4, 24.0).0, 4);
    }

    #[test]
    fn coverage_counts_only_the_ordered_run_up_to_the_first_hole() {
        let range = Playing { first: 100, last: 105, step: 1 };
        let mut cache = Kept::new(16);
        cache.start("shot");
        for f in [99, 100, 102, 103, 104, 105, 106] {
            cache.put(&"shot", f, f, 1);
        }
        assert_eq!(cache.coverage(&"shot", range, 104), (5, 3));
        assert_eq!(cache.coverage(&"shot", range, 101), (5, 0));
        assert_eq!(cache.coverage(&"other", range, 104), (0, 0));
        cache.put(&"shot", 101, 101, 1);
        assert_eq!(cache.coverage(&"shot", range, 104), (6, 6));
    }

    #[test]
    fn presentation_does_not_restart_or_rewind_the_range_producer() {
        let mut player = Player::new(|| {});
        let range = Playing { first: 1, last: 48, step: 1 };
        player.fill("shot", range, 45, Arc::new(|f, _| f));
        let mut got = Vec::new();
        let start = Instant::now();
        // A handoff while the queue is active must not build a fresh job.
        player.play("shot", range, 45, 24.0, || panic!("discarded the fill"));
        assert!(player.turn(45, |_| None).is_err());
        assert_eq!(player.turn(45, |n| Some(n * 2)), Ok((46, 92)));
        // The playhead stays put but the producer can run far beyond AHEAD.
        while player.filling() {
            assert!(start.elapsed() < Duration::from_secs(10));
            player.go_on(&"shot", |f| {
                got.push(f);
                true
            });
            std::thread::yield_now();
        }
        assert_eq!(got, (45..=48).chain(1..45).collect::<Vec<_>>());
        player.play("shot", range, 46, 24.0, || Arc::new(|f, _| f));
        assert!(!player.now.as_ref().unwrap().following);
    }

    #[test]
    fn a_changed_view_seek_or_reversal_stops_following_the_old_fill() {
        let range = Playing { first: 1, last: 48, step: 1 };
        for (key, playing, at) in [
            ("edited", range, 10),
            ("shot", range, 11),
            ("shot", Playing { step: -1, ..range }, 10),
            ("shot", Playing { last: 20, ..range }, 10),
        ] {
            let mut player = Player::new(|| {});
            player.fill("shot", range, 10, Arc::new(|f, _| f));
            player.play("shot", range, 10, 24.0, || panic!("discarded fill"));
            player.play(key, playing, at, 24.0, || Arc::new(|f, _| -f));
            assert!(!player.filling());
            let start = Instant::now();
            loop {
                assert!(start.elapsed() < Duration::from_secs(10));
                if let Ok((frame, value)) = player.turn(at, |_| panic!("stale cache")) {
                    assert_eq!((frame, value), (playing.next(at), -playing.next(at)));
                    break;
                }
                std::thread::yield_now();
            }
        }
    }

    #[test]
    fn forward_play_inherits_the_paused_window_but_reverse_starts_fresh() {
        let mut player = Player::new(|| {});
        let range = Playing { first: 1, last: 24, step: 1 };
        player.prime("shot", range, 22, Arc::new(|f, _| f));
        let start = Instant::now();
        while player.ahead.ready() < AHEAD {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(player.ahead.ready(), AHEAD);
        assert!(player.rate().is_none());
        player.play("shot", range, 22, 24.0, || panic!("the next frame is already ready"));
        assert_eq!(player.turn(22, |_| None), Ok((23, 23)));
        player.stop();

        player.prime("shot", range, 22, Arc::new(|f, _| f));
        player.play("shot", Playing { step: -1, ..range }, 22, 24.0, || Arc::new(|f, _| -f));
        loop {
            if let Ok(frame) = player.turn(22, |_| None) {
                assert_eq!(frame, (21, -21));
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_range_is_filled_once_round_from_where_it_is() {
        let mut p: Player<&str, i64> = Player::new(|| {});
        let range = Playing { first: 1, last: 20, step: 1 };
        let run = |p: &mut Player<&str, i64>, most: usize| {
            let (mut got, start) = (Vec::new(), Instant::now());
            while p.filling() && start.elapsed() < Duration::from_secs(20) {
                p.go_on(&"a", |f| {
                    got.push(f);
                    got.len() < most
                });
                std::thread::sleep(Duration::from_millis(1));
            }
            got
        };
        p.fill("a", range, 18, Arc::new(|f, _: &_| f));
        assert_eq!(run(&mut p, 99), (18..=20).chain(1..=17).collect::<Vec<_>>());
        // No more than wanted, and none for another key.
        p.fill("a", range, 1, Arc::new(|f, _: &_| f));
        assert_eq!(run(&mut p, 5), [1, 2, 3, 4, 5]);
        p.fill("b", range, 1, Arc::new(|f, _: &_| f));
        assert!(run(&mut p, 99).is_empty() && !p.filling());
    }

    #[test]
    fn a_smaller_budget_lets_the_last_frames_go() {
        let mut k = Kept::new(100);
        k.start("a");
        for f in 0..4 {
            k.put(&"a", f, f, 25);
        }
        assert_eq!(k.room(), (100, false));
        k.set_budget(60);
        assert_eq!((k.frames(&"a"), k.room()), (vec![0, 1], (50, true)));
        k.set_budget(200);
        assert_eq!(k.room(), (50, false));
        k.clear();
        assert_eq!(k.room(), (0, false));
    }

    #[test]
    fn kept_frames_are_for_one_key_and_one_budget() {
        let mut k = Kept::new(100);
        k.start("a");
        for f in 0..4 {
            k.put(&"a", f, f * 10, 30);
        }
        // The fourth didn't fit; the first three stay.
        assert_eq!(k.frames(&"a"), [0, 1, 2]);
        assert_eq!(k.get(&"a", 2), Some(20));
        assert_eq!(k.get(&"b", 2), None);
        k.put(&"b", 9, 9, 1);
        assert_eq!(k.frames(&"a").len(), 3, "a frame of another key isn't kept");
        k.start("a");
        assert_eq!(k.frames(&"a").len(), 3);
        k.start("b");
        assert!(k.frames(&"b").is_empty());
    }
}
