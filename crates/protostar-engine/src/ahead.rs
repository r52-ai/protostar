// SPDX-License-Identifier: MIT OR Apache-2.0
//! Frames read ahead for playback (ADR 0043): threads that render the
//! frames after the playhead, several at once, and hold each until it is
//! shown.
//!
//! One frame doesn't use every core: Read decodes each band of 256 rows on
//! one thread, and a 4K frame has nine bands. Rendering frames side by
//! side uses the rest, so playback can run faster than one frame's time.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use crate::worker::Stop;

/// What renders one frame, given the frame and the job's stop.
pub type FrameJob<T> = Arc<dyn Fn(i64, &Stop) -> T + Send + Sync>;

/// How to play: the frames, the direction and how far ahead to read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Play {
    /// The first and last frames, inclusive. Playback loops within them.
    pub first: i64,
    pub last: i64,
    /// The frame to show first.
    pub from: i64,
    /// 1 forward, -1 backward.
    pub step: i64,
    /// Frames held ready ahead of the playhead, the playhead's included.
    pub ahead: usize,
}

impl Play {
    fn len(&self) -> i64 {
        (self.last - self.first + 1).max(1)
    }

    /// The frame `n` frames after `frame`, looping.
    fn after(&self, frame: i64, n: i64) -> i64 {
        self.first + (frame - self.first + n * self.step).rem_euclid(self.len())
    }

    /// How many frames after `head` `frame` is, looping.
    fn distance(&self, head: i64, frame: i64) -> i64 {
        ((frame - head) * self.step).rem_euclid(self.len())
    }

    fn window(&self) -> i64 {
        (self.ahead as i64).clamp(1, self.len())
    }
}

struct State<T> {
    /// Rises each time playback starts or stops, so a frame begun before
    /// is never kept after.
    generation: u64,
    job: Option<FrameJob<T>>,
    play: Play,
    /// The next frame to be shown.
    head: i64,
    done: HashMap<i64, T>,
    /// Frames being rendered, each with its stop and generation.
    flight: HashMap<i64, (Stop, u64)>,
    /// Frames whose job panicked: not tried again until playback starts
    /// again.
    failed: HashSet<i64>,
    /// Playback has just started or the playhead jumped: the playhead's
    /// frame renders alone, so it comes as soon as it can, and the rest
    /// begin once it is ready.
    starting: bool,
    quit: bool,
}

impl<T> State<T> {
    fn wanted(&self, frame: i64) -> bool {
        self.job.is_some()
            && (self.play.first..=self.play.last).contains(&frame)
            && self.play.distance(self.head, frame) < self.play.window()
    }

    /// The nearest frame to the playhead that is neither ready nor being
    /// rendered.
    fn next(&self) -> Option<i64> {
        self.job.as_ref()?;
        if self.starting && !self.done.contains_key(&self.head) {
            let head = self.head;
            return (!self.flight.contains_key(&head) && !self.failed.contains(&head)).then_some(head);
        }
        (0..self.play.window())
            .map(|n| self.play.after(self.head, n))
            .find(|f| !self.done.contains_key(f) && !self.flight.contains_key(f) && !self.failed.contains(f))
    }

    /// Lets go of frames the playhead has passed, and stops their renders.
    fn trim(&mut self) {
        let keep: Vec<i64> = self.done.keys().copied().filter(|f| self.wanted(*f)).collect();
        self.done.retain(|f, _| keep.contains(f));
        let gone: Vec<i64> = self.flight.keys().copied().filter(|f| !self.wanted(*f)).collect();
        for f in gone {
            if let Some((stop, _)) = self.flight.remove(&f) {
                stop.stop();
            }
        }
    }

    fn clear(&mut self) {
        self.generation += 1;
        self.job = None;
        self.done.clear();
        self.failed.clear();
        for (stop, _) in self.flight.values() {
            stop.stop();
        }
        self.flight.clear();
    }
}

type Shared<T> = Arc<(Mutex<State<T>>, Condvar)>;

fn lock<T>(shared: &Shared<T>) -> MutexGuard<'_, State<T>> {
    shared.0.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Threads that render the frames ahead of the playhead (ADR 0043), as
/// many at once as it has threads, and hold each until it is
/// [taken](ReadAhead::take).
///
/// [`ReadAhead::play`] starts from a frame with a job that renders one
/// frame, such as a closure holding a copy of the comp. A change to the
/// comp plays again with a new job, which drops every frame made with the
/// old one. Frames behind the playhead are let go, and their renders
/// stopped.
pub struct ReadAhead<T: Send + 'static> {
    shared: Shared<T>,
    threads: Vec<JoinHandle<()>>,
}

impl<T: Send + 'static> std::fmt::Debug for ReadAhead<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = lock(&self.shared);
        f.debug_struct("ReadAhead")
            .field("threads", &self.threads.len())
            .field("play", &s.job.as_ref().map(|_| s.play))
            .field("head", &s.head)
            .field("ready", &s.done.len())
            .field("rendering", &s.flight.len())
            .finish()
    }
}

impl<T: Send + 'static> ReadAhead<T> {
    /// Starts `threads` threads, each rendering one frame at a time. `done`
    /// is called on them each time a frame is ready.
    #[must_use]
    pub fn new(threads: usize, done: impl Fn() + Send + Sync + 'static) -> Self {
        let shared: Shared<T> = Arc::new((
            Mutex::new(State {
                generation: 0,
                job: None,
                play: Play { first: 0, last: 0, from: 0, step: 1, ahead: 1 },
                head: 0,
                done: HashMap::new(),
                flight: HashMap::new(),
                failed: HashSet::new(),
                starting: false,
                quit: false,
            }),
            Condvar::new(),
        ));
        let done: Arc<dyn Fn() + Send + Sync> = Arc::new(done);
        let threads = (0..threads.max(1))
            .map(|i| {
                let (shared, done) = (Arc::clone(&shared), Arc::clone(&done));
                std::thread::Builder::new()
                    .name(format!("protostar-ahead-{i}"))
                    .spawn(move || run(&shared, &*done))
                    .expect("can't start a read-ahead thread")
            })
            .collect();
        Self { shared, threads }
    }

    /// Plays from `play.from` with `job`, dropping every frame read before.
    pub fn play(&self, play: Play, job: FrameJob<T>) {
        assert!(play.step == 1 || play.step == -1, "a step of 1 or -1");
        let mut s = lock(&self.shared);
        s.clear();
        s.job = Some(job);
        s.play = play;
        s.head = play.from.clamp(play.first, play.last);
        s.starting = true;
        drop(s);
        self.shared.1.notify_all();
    }

    /// Stops playing: drops every frame and stops every render.
    pub fn stop(&self) {
        lock(&self.shared).clear();
    }

    /// Frame `frame`, if it is ready; the playhead moves past it. When it
    /// isn't ready the playhead moves to it, and it is rendered first: a
    /// jump renders it alone before the frames after it.
    pub fn take(&self, frame: i64) -> Option<T> {
        let mut s = lock(&self.shared);
        let out = s.done.remove(&frame);
        if out.is_none() && frame != s.head {
            s.starting = true;
        }
        s.head = if out.is_some() { s.play.after(frame, 1) } else { frame };
        s.trim();
        drop(s);
        self.shared.1.notify_all();
        out
    }

    /// How many frames from the playhead on are ready, without a gap.
    #[must_use]
    pub fn ready(&self) -> usize {
        let s = lock(&self.shared);
        if s.job.is_none() {
            return 0;
        }
        (0..s.play.window()).take_while(|n| s.done.contains_key(&s.play.after(s.head, *n))).count()
    }
}

fn run<T>(shared: &Shared<T>, done: &dyn Fn()) {
    loop {
        let (frame, job, stop, generation) = {
            let mut s = lock(shared);
            let frame = loop {
                if s.quit {
                    return;
                }
                if let Some(f) = s.next() {
                    break f;
                }
                s = shared.1.wait(s).unwrap_or_else(PoisonError::into_inner);
            };
            let stop = Stop::new();
            let generation = s.generation;
            s.flight.insert(frame, (stop.clone(), generation));
            (frame, Arc::clone(s.job.as_ref().expect("a job")), stop, generation)
        };
        // A job that panics gives no frame; the thread goes on.
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(frame, &stop))).ok();
        let mut s = lock(shared);
        if s.flight.get(&frame).is_some_and(|(_, g)| *g == generation) {
            s.flight.remove(&frame);
        }
        let current = s.generation == generation;
        let kept = match out {
            Some(out) if current && !stop.is_stopped() && s.wanted(frame) => {
                s.done.insert(frame, out);
                if frame == s.head {
                    s.starting = false;
                }
                true
            }
            None if current => {
                s.failed.insert(frame);
                if frame == s.head {
                    s.starting = false;
                }
                false
            }
            _ => false,
        };
        drop(s);
        shared.1.notify_all();
        if kept {
            done();
        }
    }
}

impl<T: Send + 'static> Drop for ReadAhead<T> {
    fn drop(&mut self) {
        let mut s = lock(&self.shared);
        s.quit = true;
        s.clear();
        drop(s);
        self.shared.1.notify_all();
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}
