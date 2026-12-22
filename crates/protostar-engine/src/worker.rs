// SPDX-License-Identifier: MIT OR Apache-2.0
//! Renders off the caller's thread (ADR 0042). A [`Stop`] is a flag a
//! render checks before each step and each tile. A [`Worker`] is one
//! thread that renders the newest job it is given, skips jobs overtaken
//! while they waited, and stops a running job once a newer one is waiting
//! and the running one has had its grace.

use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::{EngineError, Result};

/// Asks a render to stop. A render given one ([`Request::stop`]) checks it
/// before each step and each tile, and when it is set fails with
/// [`EngineError::stopped`]. The steps it finished stay cached: their
/// tiles are right, and their keys hash what made them. Clones share one
/// flag.
///
/// [`Request::stop`]: crate::Request::stop
#[derive(Clone, Debug)]
pub struct Stop(Arc<Flag>);

#[derive(Debug)]
struct Flag {
    made: Instant,
    /// Nanoseconds after `made` from which the render is stopped;
    /// `u64::MAX` for never.
    at: AtomicU64,
}

impl Stop {
    #[must_use]
    pub fn new() -> Self {
        Self(Arc::new(Flag { made: Instant::now(), at: AtomicU64::new(u64::MAX) }))
    }

    /// Stops the render now.
    pub fn stop(&self) {
        self.0.at.store(0, Ordering::Relaxed);
    }

    /// Stops the render once `grace` has passed since this stop was made:
    /// now, if it has.
    pub fn stop_after(&self, grace: Duration) {
        let at = u64::try_from(grace.as_nanos()).unwrap_or(u64::MAX - 1);
        self.0.at.fetch_min(at, Ordering::Relaxed);
    }

    /// Whether the render should stop.
    #[must_use]
    pub fn is_stopped(&self) -> bool {
        match self.0.at.load(Ordering::Relaxed) {
            u64::MAX => false,
            0 => true,
            at => self.0.made.elapsed().as_nanos() >= u128::from(at),
        }
    }

    /// [`EngineError::stopped`] if the render should stop.
    pub fn check(&self) -> Result<()> {
        if self.is_stopped() { Err(EngineError::stopped()) } else { Ok(()) }
    }
}

impl Default for Stop {
    fn default() -> Self {
        Self::new()
    }
}

type Job<T> = Box<dyn FnOnce(&Stop) -> T + Send>;

struct State<T> {
    /// The newest job not yet begun, and its number.
    next: Option<(u64, Job<T>)>,
    /// The running job's stop.
    running: Option<Stop>,
    /// The newest result not yet taken, and its job's number.
    done: Option<(u64, T)>,
    jobs: u64,
    quit: bool,
}

type Shared<T> = Arc<(Mutex<State<T>>, Condvar)>;

fn lock<T>(shared: &Shared<T>) -> MutexGuard<'_, State<T>> {
    shared.0.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One thread that renders the newest job it is given (ADR 0042), so the
/// thread that asks, such as the app's, never waits for a render.
///
/// A job is a closure given the job's [`Stop`]; it returns what the caller
/// will [take](Worker::take), such as a rendered image. A job submitted
/// while another waits replaces it. A job submitted while another runs
/// stops that one once it has had `grace`, so a quick render still shows
/// each step of a dragged slider and a slow one gives way. A stopped job's
/// result is dropped.
pub struct Worker<T: Send + 'static> {
    shared: Shared<T>,
    grace: Duration,
    thread: Option<JoinHandle<()>>,
}

impl<T: Send + 'static> std::fmt::Debug for Worker<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = lock(&self.shared);
        f.debug_struct("Worker")
            .field("grace", &self.grace)
            .field("jobs", &s.jobs)
            .field("waiting", &s.next.as_ref().map(|(n, _)| *n))
            .field("running", &s.running.is_some())
            .finish()
    }
}

impl<T: Send + 'static> Worker<T> {
    /// Starts the thread. `done` is called on it each time a result is
    /// ready, such as to ask the app to repaint.
    #[must_use]
    pub fn new(grace: Duration, done: impl Fn() + Send + 'static) -> Self {
        let shared: Shared<T> = Arc::new((
            Mutex::new(State { next: None, running: None, done: None, jobs: 0, quit: false }),
            Condvar::new(),
        ));
        let thread = {
            let shared = Arc::clone(&shared);
            std::thread::Builder::new()
                .name("protostar-render".to_owned())
                .spawn(move || run(&shared, &done))
                .expect("can't start the render thread")
        };
        Self { shared, grace, thread: Some(thread) }
    }

    /// Gives the worker a job, which replaces any job still waiting and
    /// stops the running one once it has had its grace. Returns the job's
    /// number, which rises with each job.
    pub fn submit(&self, job: impl FnOnce(&Stop) -> T + Send + 'static) -> u64 {
        let mut s = lock(&self.shared);
        s.jobs += 1;
        let n = s.jobs;
        s.next = Some((n, Box::new(job)));
        if let Some(running) = &s.running {
            running.stop_after(self.grace);
        }
        drop(s);
        self.shared.1.notify_one();
        n
    }

    /// Retire the running job, the waiting job and any unread result together.
    /// A late finish cannot put a pre-invalidation answer back into the UI.
    pub fn discard(&self) {
        let mut s = lock(&self.shared);
        if let Some(running) = &s.running {
            running.stop();
        }
        s.next = None;
        s.done = None;
    }

    /// The newest result not yet taken, and its job's number.
    pub fn take(&self) -> Option<(u64, T)> {
        lock(&self.shared).done.take()
    }

    /// Whether a job is running or waiting: the app shows a spinner.
    #[must_use]
    pub fn busy(&self) -> bool {
        let s = lock(&self.shared);
        s.next.is_some() || s.running.is_some()
    }
}

fn run<T>(shared: &Shared<T>, done: &dyn Fn()) {
    loop {
        let (n, job, stop) = {
            let mut s = lock(shared);
            let (n, job) = loop {
                if s.quit {
                    return;
                }
                if let Some(next) = s.next.take() {
                    break next;
                }
                s = shared.1.wait(s).unwrap_or_else(PoisonError::into_inner);
            };
            let stop = Stop::new();
            s.running = Some(stop.clone());
            (n, job, stop)
        };
        // A job that panics gives no result; the thread goes on.
        let out = std::panic::catch_unwind(AssertUnwindSafe(|| job(&stop))).ok();
        let mut s = lock(shared);
        s.running = None;
        let kept = match out {
            Some(out) if !stop.is_stopped() => {
                s.done = Some((n, out));
                true
            }
            _ => false,
        };
        drop(s);
        if kept {
            done();
        }
    }
}

impl<T: Send + 'static> Drop for Worker<T> {
    fn drop(&mut self) {
        let mut s = lock(&self.shared);
        s.quit = true;
        s.next = None;
        if let Some(running) = &s.running {
            running.stop();
        }
        drop(s);
        self.shared.1.notify_one();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
