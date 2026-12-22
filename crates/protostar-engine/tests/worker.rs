// SPDX-License-Identifier: MIT OR Apache-2.0
//! The render worker (ADR 0042): the newest job wins, a job overtaken
//! while it waits is skipped, and a running job gives way once it has had
//! its grace.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use protostar_engine::{Stop, Worker};

/// A job that works for `long`, or until it is stopped, noting that it
/// ran: `Some(name)` when it finished, `None` when stopped.
fn job(
    name: &'static str,
    long: Duration,
    ran: &Arc<Mutex<Vec<&'static str>>>,
) -> impl FnOnce(&Stop) -> Option<&'static str> + Send + 'static {
    let ran = Arc::clone(ran);
    move |stop: &Stop| {
        ran.lock().unwrap().push(name);
        let start = Instant::now();
        while start.elapsed() < long {
            if stop.is_stopped() {
                return None;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Some(name)
    }
}

/// The worker and a receiver told each time a result is ready.
fn worker(grace: Duration) -> (Worker<Option<&'static str>>, mpsc::Receiver<()>) {
    let (tx, rx) = mpsc::channel();
    (Worker::new(grace, move || tx.send(()).unwrap()), rx)
}

fn wait(rx: &mpsc::Receiver<()>) {
    rx.recv_timeout(Duration::from_secs(10)).expect("a result in time");
}

#[test]
fn a_slow_job_gives_way_to_the_newest() {
    let ran = Arc::new(Mutex::new(Vec::new()));
    let (w, rx) = worker(Duration::from_millis(50));
    w.submit(job("slow", Duration::from_secs(30), &ran));
    while ran.lock().unwrap().is_empty() {
        std::thread::sleep(Duration::from_millis(1));
    }
    let start = Instant::now();
    w.submit(job("skipped", Duration::ZERO, &ran));
    let last = w.submit(job("newest", Duration::ZERO, &ran));
    wait(&rx);
    assert!(start.elapsed() < Duration::from_secs(5), "the slow job stopped after its grace");
    assert_eq!(w.take(), Some((last, Some("newest"))));
    assert_eq!(*ran.lock().unwrap(), ["slow", "newest"], "the job overtaken while it waited never ran");
    assert!(!w.busy());
    assert_eq!(w.take(), None, "a result is taken once");
}

#[test]
fn a_quick_job_finishes_before_the_next() {
    let ran = Arc::new(Mutex::new(Vec::new()));
    let (w, rx) = worker(Duration::from_secs(30));
    let first = w.submit(job("first", Duration::from_millis(40), &ran));
    while ran.lock().unwrap().is_empty() {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(w.busy());
    let second = w.submit(job("second", Duration::ZERO, &ran));
    wait(&rx);
    // Within its grace a job finishes: a dragged slider shows each step.
    let got = w.take();
    assert!(got == Some((first, Some("first"))) || got == Some((second, Some("second"))), "{got:?}");
    if got.is_some_and(|(n, _)| n == first) {
        wait(&rx);
        assert_eq!(w.take(), Some((second, Some("second"))));
    }
    assert_eq!(*ran.lock().unwrap(), ["first", "second"]);
}

#[test]
fn dropping_the_worker_stops_its_job() {
    let ran = Arc::new(Mutex::new(Vec::new()));
    let calls = Arc::new(AtomicUsize::new(0));
    let w = {
        let calls = Arc::clone(&calls);
        Worker::new(Duration::from_secs(30), move || {
            calls.fetch_add(1, Ordering::Relaxed);
        })
    };
    w.submit(job("long", Duration::from_secs(30), &ran));
    while ran.lock().unwrap().is_empty() {
        std::thread::sleep(Duration::from_millis(1));
    }
    let start = Instant::now();
    drop(w);
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(calls.load(Ordering::Relaxed), 0, "a stopped job gives no result");
}

#[test]
fn a_job_that_panics_leaves_the_worker_running() {
    let (w, rx) = worker(Duration::from_millis(50));
    w.submit(|_: &Stop| -> Option<&'static str> { panic!("a job that panics") });
    let n = w.submit(|_: &Stop| Some("after"));
    wait(&rx);
    assert_eq!(w.take(), Some((n, Some("after"))));
}

#[test]
fn discard_drops_ready_running_and_waiting_work() {
    let (worker, done) = worker(Duration::from_secs(10));
    worker.submit(|_| Some("ready"));
    wait(&done);
    let (tx, rx) = mpsc::channel();
    let (finish, wait_for_finish) = mpsc::channel();
    worker.submit(move |_| {
        tx.send(()).unwrap();
        wait_for_finish.recv_timeout(Duration::from_secs(3)).unwrap();
        Some("late")
    });
    wait(&rx);
    worker.submit(|_| Some("queued"));
    worker.discard();
    assert!(worker.take().is_none());
    finish.send(()).unwrap();
    let start = Instant::now();
    while worker.busy() {
        assert!(start.elapsed() < Duration::from_secs(3));
        std::thread::yield_now();
    }
    assert!(worker.take().is_none());
    worker.submit(|_| Some("new"));
    wait(&done);
    assert_eq!(worker.take().unwrap().1, Some("new"));
}

#[test]
fn a_stop_after_its_grace() {
    let stop = Stop::new();
    assert!(!stop.is_stopped());
    stop.stop_after(Duration::from_secs(3600));
    assert!(!stop.is_stopped(), "not before its grace");
    stop.stop_after(Duration::ZERO);
    assert!(stop.is_stopped(), "a shorter grace wins");
    assert!(stop.check().unwrap_err().stopped);
    let clone = Stop::new();
    let shared = clone.clone();
    clone.stop();
    assert!(shared.is_stopped(), "clones share one flag");
}
