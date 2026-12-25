// SPDX-License-Identifier: MIT OR Apache-2.0
//! Interaction state lives in the UI. Only a finished batch or a manual
//! edit writes to the command layer. Rendering a Tracker2D never starts a job.

mod export;
mod overlay;
mod panel;
mod surface;

use std::sync::{
    Arc,
    atomic::{AtomicI64, Ordering},
};
use std::time::Duration;

use egui::Context;
use protostar_engine::{Proxy, Request, Worker};
use protostar_graph::{Comp, Id, tracking::Tracks};
use protostar_nodes::tracker::{Outcome, analyse};
use serde_json::{Value as Json, json};

use crate::images::With;

pub(crate) use overlay::overlay;
pub(crate) use panel::panel;

#[derive(Default, Clone)]
struct State {
    surface: surface::Tools,
    selected: usize,
    placing: bool,
    message: Option<(String, bool)>,
    progress: Option<(i64, i64)>,
    retry: Option<i64>,
    roto: Option<Id>,
    insert: Option<Id>,
}
impl State {
    fn key(id: Id) -> egui::Id {
        egui::Id::unique("Tracker2D controls").with(id)
    }
    fn load(ctx: &Context, id: Id) -> Self {
        ctx.data(|d| d.get_temp(Self::key(id))).unwrap_or_default()
    }
    fn save(self, ctx: &Context, id: Id) {
        ctx.data_mut(|d| d.insert_temp(Self::key(id), self));
    }
    fn show(&mut self, message: String, warning: bool) {
        self.placing = false;
        self.progress = None;
        self.retry = None;
        self.message = Some((message, warning));
    }
}

fn set(id: Id, tracks: &Tracks) -> Json {
    json!({"cmd":"param.set","node":id,"param":"tracks","value":{"const":tracks}})
}

pub(crate) fn notify(ctx: &Context, id: Id, message: String, warning: bool) {
    let mut state = State::load(ctx, id);
    state.show(message, warning);
    state.save(ctx, id);
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Stamp {
    pub doc: (u64, u64),
    pub frame: f64,
    pub node: Id,
}

struct Run {
    stamp: Stamp,
    end: i64,
    current: Arc<AtomicI64>,
    job: u64,
}

#[derive(Default)]
pub(crate) struct Jobs {
    worker: Option<Worker<Result<Outcome, String>>>,
    active: Option<Run>,
}

impl Jobs {
    pub fn running(&self) -> bool {
        self.active.is_some()
    }

    pub fn start(&mut self, ctx: &Context, stamp: Stamp, end: i64, comp: Comp, with: With) {
        self.cancel(ctx);
        let worker = self.worker.get_or_insert_with(|| {
            let repaint = ctx.clone();
            Worker::new(Duration::ZERO, move || repaint.request_repaint())
        });
        let current = Arc::new(AtomicI64::new(stamp.frame as i64));
        let progress = current.clone();
        let job = worker.submit(move |stop| {
            let req = Request {
                comp: &comp,
                registry: &with.registry,
                colour: &with.colour,
                node: stamp.node,
                output: "out",
                frame: stamp.frame,
                region: None,
                layers: None,
                stop: Some(stop),
                proxy: Proxy::Full,
            };
            let update = |f| progress.store(f, Ordering::Relaxed);
            if comp.node(stamp.node).is_some_and(|n| n.ty.is("protostar.planar-tracker")) {
                protostar_nodes::planar::analyse(&with.engine, &req, end, update)
            } else {
                analyse(&with.engine, &req, end, update)
            }
        });
        self.active = Some(Run { stamp, end, current, job });
        ctx.request_repaint();
    }

    pub fn cancel(&mut self, ctx: &Context) {
        if let Some(run) = self.active.take() {
            if let Some(w) = &self.worker {
                w.discard();
            }
            notify(ctx, run.stamp.node, "Tracking cancelled. Your track is unchanged.".into(), false);
        }
    }

    pub fn invalidate(&mut self) {
        if let Some(run) = &mut self.active {
            run.job = 0;
        }
    }

    pub fn poll(&mut self, ctx: &Context, now: Option<Stamp>) -> Option<(Id, i64, Json)> {
        let run = self.active.as_ref()?;
        let Stamp { node, frame, .. } = run.stamp;
        if Some(run.stamp) != now || run.job == 0 {
            self.cancel(ctx);
            return None;
        }
        let Some((job, result)) = self.worker.as_ref()?.take() else {
            let mut state = State::load(ctx, node);
            state.placing = false;
            state.message = None;
            state.progress = Some((run.current.load(Ordering::Relaxed), run.end));
            state.save(ctx, node);
            ctx.request_repaint_after(Duration::from_millis(60));
            return None;
        };
        if job != run.job {
            self.cancel(ctx);
            return None;
        }
        let end = run.end;
        self.active = None;
        match result {
            Ok(Outcome { tracks, last, lost }) => {
                let warning = lost.is_some();
                let text = lost.map_or_else(
                    || format!("Tracked {} frames to {last}.", (frame as i64).abs_diff(last)),
                    |reason| format!("{reason} Stopped at {last}. Correct the track and resume."),
                );
                let mut state = State::load(ctx, node);
                state.show(text, warning);
                state.retry = warning.then(|| last + (end - last).signum());
                state.save(ctx, node);
                (last != frame as i64).then(|| (node, last, set(node, &tracks)))
            }
            Err(reason) => {
                notify(ctx, node, reason, true);
                None
            }
        }
    }
}
