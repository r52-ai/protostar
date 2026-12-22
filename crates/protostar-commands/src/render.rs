// SPDX-License-Identifier: MIT OR Apache-2.0
//! Renders and the frame queries (command-api.md, Renders and Queries):
//! `frame.sample`, `frame.stats` and `frame.thumbnail` read a node's output
//! at a frame; `render.frame` and `render.range` write files. They run the
//! built-in nodes on the GPU when there is one and the CPU when not (see
//! [`Device`]), each with its tile cache, so asking about the same frame
//! twice renders it once. Results say which did the work.
//!
//! A range is a job on its own thread, working from a copy of the comp as
//! it was when the job began; `render.status` follows it and
//! `render.cancel` stops it after the frame it is on.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread::JoinHandle;

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use protostar_color::Colour;
use protostar_engine::{Engine, EngineError, ImageInfo, LayerInfo, Rect, Rendered, Request as Job0, Stop};
use protostar_gpu::{Gpu, GpuExecutor};
use protostar_graph::{
    Comp, ErrorCode, Graph, Id, Level, ModelError, Node, ParamValue, Plain, PortType, Registry, Result, Source, TypeRef,
};
use protostar_io::image::ImageFile;
use protostar_io::movie::MovieWriter;
use protostar_io::sequence::Sequence;
use protostar_nodes::write::{finish, is_srgb, write_frame_with};
use serde_json::{Map, Value as Json, json};

use crate::request::{FrameSample, FrameSheet, FrameStats, FrameThumbnail, RenderFrame, RenderRange, Request};

mod output;
use output::Plan;
pub use output::{encoding, preflight};

const WRITE: &str = "protostar.write@1";
/// `frame.thumbnail`'s longest side when none is asked for.
const THUMBNAIL: u32 = 512;

fn err(code: ErrorCode, message: impl Into<String>) -> ModelError {
    ModelError::new(code, message)
}

fn render_error(e: &EngineError) -> ModelError {
    err(ErrorCode::RenderError, format!("{e}."))
}

/// Where renders run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Device {
    /// The GPU when one opens, the CPU when not.
    #[default]
    Auto,
    /// The CPU engine: f32 throughout, the reference the GPU is checked
    /// against.
    Cpu,
    /// The GPU, half float between nodes; an error when there is none.
    Gpu,
}

impl std::str::FromStr for Device {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, String> {
        match s {
            "auto" => Ok(Self::Auto),
            "cpu" => Ok(Self::Cpu),
            "gpu" => Ok(Self::Gpu),
            _ => Err(format!("{s} isn't a device: auto, cpu or gpu")),
        }
    }
}

/// What renders: the engine, and the GPU executor when it is used.
#[derive(Clone)]
struct Backend {
    engine: Arc<Engine>,
    gpu: Option<Arc<GpuExecutor>>,
}

impl Backend {
    fn render(&self, req: &Job0<'_>) -> protostar_engine::Result<Rendered> {
        match &self.gpu {
            Some(g) => g.render(&self.engine, req),
            None => self.engine.render(req),
        }
    }

    /// Writes one frame, a movie's into `movie`.
    fn write(&self, req: &Job0<'_>, movie: &mut Option<MovieWriter>) -> protostar_engine::Result<PathBuf> {
        write_frame_with(&self.engine, req, &|r| self.render(r), movie)
    }

    /// Writes one frame to a file of its own.
    fn write_one(&self, req: &Job0<'_>) -> protostar_engine::Result<PathBuf> {
        let mut movie = None;
        let path = self.write(req, &mut movie)?;
        finish(req, movie)?;
        Ok(path)
    }

    fn device(&self) -> &'static str {
        if self.gpu.is_some() { "gpu" } else { "cpu" }
    }
}

/// What a render's Cryptomattes say is under pixel `at`: for each, its
/// objects' names (or IDs, as `#` and eight hex digits, where the manifest
/// has no name) and coverages, the most first. Null when there are none.
fn objects(info: &ImageInfo, rendered: &Rendered, at: Rect) -> Json {
    use protostar_nodes::cryptomatte::{held, levels, manifest};
    let mut out = Map::new();
    for name in held(info) {
        let names = manifest(&info.attributes, &name);
        let mut under = Vec::new();
        for l in levels(info, &name) {
            let [a, ca, b, cb] = rendered.pixels(&l, at)[0];
            for (id, coverage) in [(a.to_bits(), ca), (b.to_bits(), cb)] {
                if coverage > 0.0 {
                    let n =
                        names.iter().find(|(_, i)| **i == id).map_or_else(|| format!("#{id:08x}"), |(n, _)| n.clone());
                    under.push(json!({ "name": n, "coverage": coverage }));
                }
            }
        }
        out.insert(name, json!(under));
    }
    if out.is_empty() { Json::Null } else { Json::Object(out) }
}

/// One frame of one output, `rgba` over the format, rows top first.
#[derive(Clone, Debug)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub px: Vec<[f32; 4]>,
}

/// The engine, the OCIO configs and the render jobs of a session.
#[derive(Default)]
pub struct Renderer {
    device: Device,
    engine: OnceLock<Arc<Engine>>,
    /// The GPU executor, or why there is none; opened when first needed.
    gpu: OnceLock<std::result::Result<Arc<GpuExecutor>, String>>,
    colours: Mutex<HashMap<String, Arc<Colour>>>,
    jobs: BTreeMap<String, Job>,
    next_job: u32,
}

impl std::fmt::Debug for Renderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Renderer").field("jobs", &self.jobs.keys().collect::<Vec<_>>()).finish_non_exhaustive()
    }
}

/// How a job stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Running,
    Done,
    Failed,
    Cancelled,
}

impl State {
    fn as_str(self) -> &'static str {
        match self {
            State::Running => "running",
            State::Done => "done",
            State::Failed => "failed",
            State::Cancelled => "cancelled",
        }
    }
}

#[derive(Debug)]
struct Progress {
    state: State,
    done: u64,
    current: Option<i64>,
    last_path: Option<PathBuf>,
    error: Option<String>,
}

struct Job {
    node: Id,
    first: i64,
    last: i64,
    device: &'static str,
    progress: Arc<Mutex<Progress>>,
    cancel: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    files: std::sync::Weak<Plan>,
}

impl Job {
    fn status(&self, id: &str) -> Json {
        let p = self.progress.lock().unwrap_or_else(PoisonError::into_inner);
        json!({
            "job": id,
            "node": self.node,
            "state": p.state.as_str(),
            "first": self.first,
            "last": self.last,
            "frames": self.last - self.first + 1,
            "frames_done": p.done,
            "current": p.current,
            "last_path": p.last_path.as_ref().map(|p| p.to_string_lossy().replace('\\', "/")),
            "error": p.error,
            "device": self.device,
        })
    }

    fn wait(&mut self) {
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Every Read in `graph`, in its groups too.
fn reads(graph: &Graph) -> Vec<&Node> {
    let inside = graph.groups().into_iter().flat_map(|(_, g)| g.nodes.values());
    graph.nodes.values().chain(inside).filter(|n| n.ty.is("protostar.read")).collect()
}

/// The Reads Write `id` gets its picture from: those upstream of it, at its
/// level and above.
/// Upstream footage, including Reads reached through groups.
pub fn sources(comp: &Comp, id: Id) -> Vec<&Node> {
    let mut out = Vec::new();
    let mut at = id;
    while let Some(level) = comp.level_of(at) {
        let Ok(g) = comp.graph_at(level) else { break };
        for n in g.upstream(at).iter().filter_map(|id| g.nodes.get(id)) {
            if n.ty.is("protostar.read") {
                out.push(n);
            }
            out.extend(n.graph.as_ref().map(reads).unwrap_or_default());
        }
        let Level::In(group) = level else { break };
        at = group;
    }
    out
}

/// The frame a request asks for: the comp's first if it names none.
fn frame_of(comp: &Comp, frame: Option<f64>) -> f64 {
    frame.unwrap_or(comp.settings.frames.first as f64)
}

fn unknown_node(id: Id) -> ModelError {
    err(ErrorCode::UnknownNode, format!("There is no node {id} in this comp."))
}

fn rect_of(r: [i32; 4], what: &str) -> Result<Rect> {
    let rect = Rect::new(r[0], r[1], r[2], r[3]);
    if rect.is_empty() {
        return Err(err(
            ErrorCode::InvalidValue,
            format!("The {what} {r:?} is empty: it is [x0, y0, x1, y1], with x1 past x0 and y1 past y0."),
        ));
    }
    Ok(rect)
}

fn rect_json(r: Rect) -> Json {
    json!([r.x0, r.y0, r.x1, r.y1])
}

/// The layers `names` picks from `info`, or all of them.
fn layers<'a>(info: &'a ImageInfo, node: &str, names: Option<&Vec<String>>) -> Result<Vec<&'a LayerInfo>> {
    let Some(names) = names else { return Ok(info.layers.iter().collect()) };
    names
        .iter()
        .map(|n| {
            info.layer(n).ok_or_else(|| {
                let have: Vec<&str> = info.layers.iter().map(|l| l.name.as_str()).collect();
                err(ErrorCode::InvalidValue, format!("{node} has no layer {n}; it has {}.", have.join(", ")))
            })
        })
        .collect()
}

/// A pixel's values for a layer's channels.
fn values(px: [f32; 4], layer: &LayerInfo) -> Json {
    json!(px[..layer.channels.len().min(4)])
}

impl Renderer {
    /// Sets where renders run from now on; jobs running keep theirs.
    pub fn set_device(&mut self, device: Device) {
        self.device = device;
    }

    #[must_use]
    pub fn device(&self) -> Device {
        self.device
    }

    /// Renders on `engine` and `gpu` from now on, an app's own, so the
    /// session's frame queries share its device and tile caches; `None`
    /// renders on the CPU.
    pub fn share(&mut self, engine: Arc<Engine>, gpu: Option<Arc<GpuExecutor>>) {
        self.engine = OnceLock::from(engine);
        self.gpu = OnceLock::from(gpu.ok_or_else(|| "no GPU".to_owned()));
    }

    /// A renderer on the CPU with an engine and a small cache of its own,
    /// for what nobody has vouched for.
    pub(crate) fn of_its_own() -> Self {
        let mut engine = Engine::with_cache(256 << 20);
        protostar_nodes::register(&mut Registry::new(), &mut engine);
        Self { device: Device::Cpu, engine: OnceLock::from(Arc::new(engine)), ..Self::default() }
    }

    /// Another renderer on this one's engine, GPU and configs, with no jobs:
    /// for reading frames on another thread.
    pub(crate) fn reader(&self) -> Self {
        let colours = self.colours.lock().unwrap_or_else(PoisonError::into_inner).clone();
        Self {
            device: self.device,
            engine: self.engine.clone(),
            gpu: self.gpu.clone(),
            colours: Mutex::new(colours),
            jobs: BTreeMap::new(),
            next_job: 0,
        }
    }

    /// The built-in nodes' code, made the first time it is needed.
    fn engine(&self) -> Arc<Engine> {
        Arc::clone(self.engine.get_or_init(|| Arc::new(protostar_nodes::standard().1)))
    }

    /// What renders, by the device setting; the GPU is opened the first
    /// time it is wanted.
    fn backend(&self) -> Result<Backend> {
        let engine = self.engine();
        if self.device == Device::Cpu {
            return Ok(Backend { engine, gpu: None });
        }
        let gpu = self.gpu.get_or_init(|| Gpu::open().map(|g| Arc::new(protostar_nodes::gpu::executor(g))));
        match (gpu, self.device) {
            (Ok(g), _) => Ok(Backend { engine, gpu: Some(Arc::clone(g)) }),
            (Err(e), Device::Gpu) => Err(err(ErrorCode::RenderError, format!("The device is gpu, but there is {e}."))
                .hint("Set the device to auto or cpu to render on the CPU.")),
            (Err(_), _) => Ok(Backend { engine, gpu: None }),
        }
    }

    /// The comp's OCIO config, loaded once.
    fn colour(&self, comp: &Comp) -> Result<Arc<Colour>> {
        let spec = &comp.settings.colour.config;
        let mut colours = self.colours.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(c) = colours.get(spec).filter(|c| c.is_current()) {
            return Ok(Arc::clone(c));
        }
        let c = Arc::new(Colour::load(spec).map_err(|e| {
            err(ErrorCode::IoError, format!("Can't load the OCIO config {spec}: {e}."))
                .hint("comp.set_settings sets colour.config: builtin:aces-cg or a config file's path.")
        })?);
        colours.insert(spec.clone(), Arc::clone(&c));
        Ok(c)
    }

    /// Answers a `frame.*` query about `comp`.
    pub fn query(&self, comp: &Comp, reg: &Registry, req: &Request) -> Result<Json> {
        let mut out = match req {
            Request::FrameSample(a) => self.sample(comp, reg, a),
            Request::FrameStats(a) => self.stats(comp, reg, a),
            Request::FrameThumbnail(a) => self.thumbnail(comp, reg, a),
            Request::FrameSheet(a) => self.sheet(comp, reg, a),
            _ => Err(err(ErrorCode::InvalidValue, format!("{} isn't a frame query.", req.name()))),
        }?;
        out["device"] = json!(self.backend()?.device());
        Ok(out)
    }

    /// `footage.info`: what the files at `path` hold, as a Read would take
    /// them.
    pub(crate) fn footage_info(&self, comp: &Comp, path: &str) -> Result<Json> {
        let io = |e: protostar_io::IoError| err(ErrorCode::IoError, format!("{e}."));
        let full = PathBuf::from(protostar_engine::expand(path, &comp.settings.variables));
        let seq = Sequence::parse(&full);
        let frames = seq.frames().map_err(io)?;
        let first = frames.first().copied();
        if !seq.is_single() && first.is_none() {
            return Err(err(ErrorCode::IoError, format!("There are no frames of {path}."))
                .hint("#### stands for the frame number, as in plate.####.exr."));
        }
        let at = seq.path(first.unwrap_or(1));
        let file = ImageFile::open(&at).map_err(io)?;
        let parts = file.parts().map_err(io)?;
        let part = parts.first().ok_or_else(|| err(ErrorCode::IoError, format!("{path} holds no picture.")))?;
        let mut layers: Vec<&str> = Vec::new();
        for c in parts.iter().flat_map(|p| &p.channels) {
            let l = c.name.rsplit_once('.').map_or(if c.name == "Z" { "depth" } else { "rgba" }, |(l, _)| l);
            if !layers.contains(&l) {
                layers.push(l);
            }
        }
        let missing = match (first, frames.last()) {
            (Some(a), Some(b)) => (b - a + 1) - frames.len() as i64,
            _ => 0,
        };
        let w = part.display_window;
        let mut result = json!({
            "path": path,
            "kind": file.kind(),
            "still": seq.is_single(),
            "frames": first.zip(frames.last()).map(|(a, b)| json!({ "first": a, "last": b })),
            "missing": missing,
            "format": { "width": w.width(), "height": w.height() },
            "fps": part.fps,
            "layers": layers,
            "colour_space": self.colour(comp)?.input_space(&at.to_string_lossy(), &part.text).space,
        });
        if let ImageFile::Movie(m) = &file {
            result["audio_tracks"] = json!(m.movie.info.audio_tracks);
            result["alpha"] = json!(m.movie.info.alpha);
        }
        Ok(result)
    }

    /// Runs a `render.*` call on `comp`.
    pub fn call(&mut self, comp: &Comp, reg: &Registry, req: Request) -> Result<Json> {
        match req {
            Request::RenderFrame(a) => self.frame(comp, reg, &a),
            Request::RenderRange(a) => self.range(comp, reg, &a),
            Request::RenderStatus(a) => Ok(self.job(&a.job)?.status(&a.job)),
            Request::RenderCancel(a) => {
                let job = self.job(&a.job)?;
                job.cancel.store(true, Ordering::Relaxed);
                Ok(job.status(&a.job))
            }
            _ => Err(err(ErrorCode::InvalidValue, format!("{} isn't a render call.", req.name()))),
        }
    }

    /// Waits for every running job to finish.
    pub fn wait_all(&mut self) {
        for job in self.jobs.values_mut() {
            job.wait();
        }
    }

    fn job(&self, id: &str) -> Result<&Job> {
        self.jobs.get(id).ok_or_else(|| err(ErrorCode::UnknownId, format!("There is no render job {id}.")))
    }

    /// Renders `node` over `region` and returns it with the image's info.
    fn render(
        &self,
        comp: &Comp,
        reg: &Registry,
        colour: &Colour,
        (node, port): (Id, &str),
        frame: f64,
        region: Option<Rect>,
    ) -> Result<(ImageInfo, Rendered)> {
        if comp.node(node).is_none() {
            return Err(unknown_node(node));
        }
        let backend = self.backend()?;
        let req = Job0 {
            comp,
            registry: reg,
            colour,
            node,
            output: port,
            frame,
            region,
            layers: None,
            stop: None,
            proxy: protostar_engine::Proxy::Full,
        };
        let info = backend.engine.info(&req).map_err(|e| render_error(&e))?;
        let rendered = backend.render(&req).map_err(|e| render_error(&e))?;
        Ok((info, rendered))
    }

    /// Output `port` of `node` at `frame` over the comp's format, as `rgba`,
    /// rows top first: what analysis functions and checks measure.
    pub fn image(&self, comp: &Comp, reg: &Registry, node: Id, port: &str, frame: f64) -> Result<Image> {
        self.image_until(comp, reg, node, port, frame, None)
    }

    /// As [`Self::image`], given up when `stop` says so.
    pub(crate) fn image_until(
        &self,
        comp: &Comp,
        reg: &Registry,
        node: Id,
        port: &str,
        frame: f64,
        stop: Option<&Stop>,
    ) -> Result<Image> {
        if comp.node(node).is_none() {
            return Err(unknown_node(node));
        }
        let colour = self.colour(comp)?;
        let backend = self.backend()?;
        let f = comp.settings.format;
        let rect = Rect { x0: 0, y0: 0, x1: f.width as i32, y1: f.height as i32 };
        let req = Job0 {
            comp,
            registry: reg,
            colour: &colour,
            node,
            output: port,
            frame,
            region: Some(rect),
            layers: Some(&["rgba"]),
            stop,
            proxy: protostar_engine::Proxy::Full,
        };
        let rendered = backend.render(&req).map_err(|e| render_error(&e))?;
        Ok(Image { width: f.width as usize, height: f.height as usize, px: rendered.pixels("rgba", rect) })
    }

    /// Asks the engine about an output at the comp's first frame, without
    /// rendering it.
    fn ask<T>(
        &self,
        comp: &Comp,
        reg: &Registry,
        (node, output): (Id, &str),
        about: impl Fn(&Engine, &Job0<'_>) -> protostar_engine::Result<T>,
    ) -> Result<T> {
        if comp.node(node).is_none() {
            return Err(unknown_node(node));
        }
        let colour = self.colour(comp)?;
        let req = Job0 {
            comp,
            registry: reg,
            colour: &colour,
            node,
            output,
            frame: comp.settings.frames.first as f64,
            region: None,
            layers: None,
            stop: None,
            proxy: protostar_engine::Proxy::Full,
        };
        about(&self.backend()?.engine, &req).map_err(|e| render_error(&e))
    }

    /// The comp frames the footage behind an output covers, `None` for a
    /// still or a generated image.
    ///
    /// # Errors
    /// When a node on the way can't be described.
    pub fn footage(&self, comp: &Comp, reg: &Registry, at: (Id, &str)) -> Result<Option<[f64; 2]>> {
        self.ask(comp, reg, at, |engine, req| engine.frame_range(req))
    }

    /// The names of an output's layers.
    ///
    /// # Errors
    /// When a node on the way can't be described.
    pub fn layers(&self, comp: &Comp, reg: &Registry, at: (Id, &str)) -> Result<Vec<String>> {
        self.ask(comp, reg, at, |engine, req| Ok(engine.info(req)?.layers.into_iter().map(|l| l.name).collect()))
    }

    fn sample(&self, comp: &Comp, reg: &Registry, a: &FrameSample) -> Result<Json> {
        if a.points.is_empty() && a.area.is_none() {
            return Err(err(ErrorCode::InvalidValue, "frame.sample needs points, a box or both.")
                .hint("points: [[x, y], ...] from the format's top-left, y down; box: [x0, y0, x1, y1]."));
        }
        let colour = self.colour(comp)?;
        let frame = frame_of(comp, a.frame);
        let name = comp.node(a.node).ok_or_else(|| unknown_node(a.node))?.name.clone();
        let mut out: Map<String, Json> = Map::new();
        let mut info_out = None;
        let mut points: Vec<(Rect, Rendered)> = Vec::new();
        for [x, y] in &a.points {
            let r = Rect::new(*x, *y, x + 1, y + 1);
            let (info, rendered) = self.render(comp, reg, &colour, (a.node, port_of(&a.port)), frame, Some(r))?;
            info_out.get_or_insert(info);
            points.push((r, rendered));
        }
        let area = match a.area {
            Some(b) => {
                let r = rect_of(b, "box")?;
                let (info, rendered) = self.render(comp, reg, &colour, (a.node, port_of(&a.port)), frame, Some(r))?;
                info_out.get_or_insert(info);
                Some((r, rendered))
            }
            None => None,
        };
        let info = info_out.unwrap_or_else(|| ImageInfo::empty(comp.settings.format, &comp.settings.colour.working));
        for l in layers(&info, &name, a.layers.as_ref())? {
            let mut entry = Map::new();
            entry.insert("channels".into(), json!(l.channels));
            if !points.is_empty() {
                let at: Vec<Json> = points
                    .iter()
                    .map(|(r, rendered)| json!({ "at": [r.x0, r.y0], "value": values(rendered.pixels(&l.name, *r)[0], l) }))
                    .collect();
                entry.insert("points".into(), json!(at));
            }
            if let Some((r, rendered)) = &area {
                let px = rendered.pixels(&l.name, *r);
                let n = l.channels.len().min(4);
                let mean: Vec<Json> = (0..n)
                    .map(|s| {
                        let finite: Vec<f64> = px.iter().map(|p| f64::from(p[s])).filter(|v| v.is_finite()).collect();
                        if finite.is_empty() {
                            Json::Null
                        } else {
                            json!(finite.iter().sum::<f64>() / finite.len() as f64)
                        }
                    })
                    .collect();
                entry.insert("box".into(), json!({ "rect": rect_json(*r), "mean": mean }));
            }
            out.insert(l.name.clone(), Json::Object(entry));
        }
        let mut answer = json!({
            "node": a.node,
            "frame": frame,
            "colour_space": info.colour_space,
            "data_window": rect_json(info.data_window),
            "layers": out,
        });
        let under: Vec<Json> = points.iter().map(|(r, rendered)| objects(&info, rendered, *r)).collect();
        if under.iter().any(|o| !o.is_null()) {
            answer["cryptomatte"] = json!(under);
        }
        Ok(answer)
    }

    fn stats(&self, comp: &Comp, reg: &Registry, a: &FrameStats) -> Result<Json> {
        let colour = self.colour(comp)?;
        let frame = frame_of(comp, a.frame);
        let name = comp.node(a.node).ok_or_else(|| unknown_node(a.node))?.name.clone();
        let region = match a.region {
            Some(r) => rect_of(r, "region")?,
            None => Rect::size(comp.settings.format.width, comp.settings.format.height),
        };
        // The node's own format, which a Reformat changes.
        let (info, rendered) = match a.region {
            Some(_) => self.render(comp, reg, &colour, (a.node, port_of(&a.port)), frame, Some(region))?,
            None => {
                let (info, _) =
                    self.render(comp, reg, &colour, (a.node, port_of(&a.port)), frame, Some(Rect::EMPTY))?;
                let r = info.format_rect();
                self.render(comp, reg, &colour, (a.node, port_of(&a.port)), frame, Some(r))?
            }
        };
        let region = if a.region.is_some() { region } else { info.format_rect() };
        let mut out = Map::new();
        for l in layers(&info, &name, a.layers.as_ref())? {
            let px = rendered.pixels(&l.name, region);
            let mut channels = Map::new();
            for (s, c) in l.channels.iter().enumerate().take(4) {
                let (mut min, mut max, mut sum, mut finite) = (f64::INFINITY, f64::NEG_INFINITY, 0.0, 0u64);
                let histogram = a.coverage && c == "a";
                let mut bins = [0u64; 32];
                let (mut negative, mut nan, mut infinite, mut above_one) = (0u64, 0u64, 0u64, 0u64);
                for p in &px {
                    let v = f64::from(p[s]);
                    if v.is_nan() {
                        nan += 1;
                        continue;
                    }
                    if v.is_infinite() {
                        infinite += 1;
                    } else {
                        min = min.min(v);
                        max = max.max(v);
                        sum += v;
                        finite += 1;
                        if histogram {
                            bins[((v.clamp(0.0, 1.0) * 32.0) as usize).min(31)] += 1;
                        }
                    }
                    negative += u64::from(v < 0.0);
                    above_one += u64::from(v > 1.0);
                }
                let some = |v: f64| if finite == 0 { Json::Null } else { json!(v) };
                channels.insert(
                    c.clone(),
                    json!({
                        "min": some(min),
                        "max": some(max),
                        "mean": some(sum / finite.max(1) as f64),
                        "negative": negative,
                        "nan": nan,
                        "infinite": infinite,
                        "above_one": above_one,
                    }),
                );
                if histogram {
                    channels[c]["coverage"] = json!(bins);
                }
            }
            out.insert(l.name.clone(), Json::Object(channels));
        }
        Ok(json!({
            "node": a.node,
            "frame": frame,
            "region": rect_json(region),
            "pixels": px_count(region),
            "colour_space": info.colour_space,
            "data_window": rect_json(info.data_window),
            "layers": out,
        }))
    }

    fn thumbnail(&self, comp: &Comp, reg: &Registry, a: &FrameThumbnail) -> Result<Json> {
        let size = a.size.unwrap_or(THUMBNAIL);
        if size == 0 {
            return Err(err(ErrorCode::InvalidValue, "A thumbnail's size is at least 1 pixel."));
        }
        let view = View { layer: a.layer.clone(), display: a.display.clone(), view: a.view.clone() };
        self.picture(comp, reg, (a.node, port_of(&a.port)), frame_of(comp, a.frame), Some(size), &view)
    }

    /// A node's output through a display and view, shrunk so its longest side
    /// is at most `size`, ready to write as a PNG.
    fn shown(
        &self,
        comp: &Comp,
        reg: &Registry,
        (node, port): (Id, &str),
        frame: f64,
        size: Option<u32>,
        v: &View,
    ) -> Result<Shown> {
        let colour = self.colour(comp)?;
        let name = comp.node(node).ok_or_else(|| unknown_node(node))?.name.clone();
        let (info, _) = self.render(comp, reg, &colour, (node, port), frame, Some(Rect::EMPTY))?;
        let rect = info.format_rect();
        let (_, rendered) = self.render(comp, reg, &colour, (node, port), frame, Some(rect))?;
        let layer_name = v.layer.as_deref().unwrap_or("rgba");
        let layer = layers(&info, &name, Some(&vec![layer_name.to_owned()]))?[0];
        let (w, h) = (rect.width(), rect.height());
        let longest = w.max(h).max(1);
        let size = size.unwrap_or(longest).min(longest);
        let (ow, oh) = (
            ((u64::from(w) * u64::from(size)).div_ceil(u64::from(longest)) as u32).max(1),
            ((u64::from(h) * u64::from(size)).div_ceil(u64::from(longest)) as u32).max(1),
        );
        let px = rendered.pixels(layer_name, rect);
        let mut small = shrink(&px, w, h, ow, oh);

        let display = v.display.clone().unwrap_or_else(|| colour.default_display());
        let view = v.view.clone().unwrap_or_else(|| colour.default_view(&display));
        let slots: Option<[usize; 3]> = (|| Some([layer.slot("r")?, layer.slot("g")?, layer.slot("b")?]))();
        match slots {
            Some([r, g, b]) => {
                for p in &mut small {
                    *p = [p[r], p[g], p[b], 1.0];
                }
                let t = colour.view(&info.colour_space, &display, &view).map_err(|e| {
                    err(ErrorCode::InvalidValue, format!("Can't show {name} through {display}, {view}: {e}."))
                        .hint("The OCIO config's displays and views are in its config file.")
                })?;
                if !t.is_no_op() {
                    t.apply_rgba_slice(small.as_flattened_mut());
                }
            }
            // A matte or other data: its first channel as grey.
            None => {
                for p in &mut small {
                    *p = [p[0], p[0], p[0], 1.0];
                }
            }
        }
        let srgb = slots.is_some() && is_srgb(&display);
        Ok(Shown { px: small, w: ow, h: oh, layer: layer_name.to_owned(), display, view, srgb })
    }

    /// A node's output through a display and view as a PNG, shrunk so its
    /// longest side is at most `size`.
    fn picture(
        &self,
        comp: &Comp,
        reg: &Registry,
        (node, port): (Id, &str),
        frame: f64,
        size: Option<u32>,
        v: &View,
    ) -> Result<Json> {
        let s = self.shown(comp, reg, (node, port), frame, size, v)?;
        Ok(json!({
            "node": node,
            "frame": frame,
            "layer": s.layer,
            "display": s.display,
            "view": s.view,
            "width": s.w,
            "height": s.h,
            "png": png(s.w, s.h, &s.px, s.srgb)?,
        }))
    }

    /// `frame.sheet`: several frames in a grid, with a thin gap between.
    fn sheet(&self, comp: &Comp, reg: &Registry, a: &FrameSheet) -> Result<Json> {
        const MOST: usize = 36;
        const GAP: u32 = 4;
        let size = a.size.unwrap_or(320);
        if !(16..=1024).contains(&size) {
            return Err(err(
                ErrorCode::InvalidValue,
                "A sheet's pictures are 16 to 1024 pixels on their longest side.",
            ));
        }
        let frames = match &a.frames {
            Some(f) => f.clone(),
            None => {
                let r = comp.settings.frames;
                let n = a.count.unwrap_or(9).clamp(1, MOST as u32);
                let mut f: Vec<f64> = (0..n)
                    .map(|i| {
                        (r.first as f64 + (r.last - r.first) as f64 * f64::from(i) / f64::from((n - 1).max(1))).round()
                    })
                    .collect();
                f.dedup();
                f
            }
        };
        if frames.is_empty() || frames.len() > MOST {
            return Err(err(ErrorCode::InvalidValue, format!("A sheet shows 1 to {MOST} frames.")));
        }
        let v = View { layer: a.layer.clone(), display: a.display.clone(), view: a.view.clone() };
        let cells = frames
            .iter()
            .map(|f| self.shown(comp, reg, (a.node, port_of(&a.port)), *f, Some(size), &v))
            .collect::<Result<Vec<_>>>()?;
        let columns = (frames.len() as f64).sqrt().ceil() as u32;
        let rows = (frames.len() as u32).div_ceil(columns);
        let (cw, ch) = (cells.iter().map(|c| c.w).max().unwrap_or(1), cells.iter().map(|c| c.h).max().unwrap_or(1));
        let (w, h) = (columns * (cw + GAP) - GAP, rows * (ch + GAP) - GAP);
        let mut px = vec![[0.0, 0.0, 0.0, 1.0]; w as usize * h as usize];
        for (i, c) in cells.iter().enumerate() {
            let (x0, y0) = (i as u32 % columns * (cw + GAP), i as u32 / columns * (ch + GAP));
            for y in 0..c.h {
                let from = (y * c.w) as usize;
                let to = ((y0 + y) * w + x0) as usize;
                px[to..to + c.w as usize].copy_from_slice(&c.px[from..from + c.w as usize]);
            }
        }
        Ok(json!({
            "node": a.node,
            "frames": frames,
            "columns": columns,
            "rows": rows,
            "display": cells[0].display,
            "view": cells[0].view,
            "width": w,
            "height": h,
            "png": png(w, h, &px, cells[0].srgb)?,
        }))
    }

    fn plan(&self, comp: &Comp, id: Id, first: i64, last: i64, single_frame: bool) -> Result<Arc<Plan>> {
        let plan = Plan::new(comp, id, first, last, single_frame)?;
        for (job, running) in &self.jobs {
            if let Some(files) = running.files.upgrade()
                && plan.conflicts(&files)
            {
                return Err(err(ErrorCode::InvalidValue, format!("These files overlap a render in progress ({job})."))
                    .hint("Wait for it to finish or choose a separate destination."));
            }
        }
        Ok(Arc::new(plan))
    }

    /// Each bake pins a freshly parsed cube for the whole job, even if
    /// another job opens a replacement at the same path mid-render.
    fn write_colour(&self, comp: &Comp, node: &protostar_graph::Node) -> Result<Arc<Colour>> {
        if !protostar_nodes::write::bakes_lut(node) {
            return self.colour(comp);
        }
        let settings = &comp.settings.colour;
        let colour = Colour::load(&settings.config).map_err(|e| err(ErrorCode::InvalidValue, e.to_string()))?;
        protostar_nodes::write::display_lut(comp, &colour, &settings.working).map_err(|e| render_error(&e))?;
        Ok(Arc::new(colour))
    }

    fn frame(&self, comp: &Comp, reg: &Registry, a: &RenderFrame) -> Result<Json> {
        let node = comp.node(a.node).ok_or_else(|| unknown_node(a.node))?;
        let frame = frame_of(comp, a.frame);
        let port = port_of(&a.port);
        let written = match &a.path {
            None if node.ty.is("protostar.write") && port == "out" => {
                let f = frame.round() as i64;
                self.plan(comp, a.node, f, f, true)?;
                let colour = self.write_colour(comp, node)?;
                let req = Job0 {
                    comp,
                    registry: reg,
                    colour: &colour,
                    node: a.node,
                    output: "out",
                    frame,
                    region: None,
                    layers: None,
                    stop: None,
                    proxy: protostar_engine::Proxy::Full,
                };
                self.backend()?.write_one(&req).map_err(|e| render_error(&e))?
            }
            None => {
                let mut out = self.picture(comp, reg, (a.node, port), frame, None, &View::default())?;
                out["note"] = json!("No path, so the image comes back as a PNG: path writes it to a file.");
                out["device"] = json!(self.backend()?.device());
                return Ok(out);
            }
            // Any node, through a Write with its defaults.
            Some(path) => {
                let mut c = comp.clone();
                let level = c.level_of(a.node).unwrap_or(Level::Root);
                let ty: TypeRef = WRITE.parse().map_err(|_| err(ErrorCode::UnknownType, "No Write type."))?;
                let w = c.add_node(reg, level, &ty, Some("render_frame_write"))?;
                // A matte is an rgba layer with the matte in every channel
                // (ADR 0018), so it writes as one, though a Write takes images.
                let source = Source { node: a.node, port: port.to_owned() };
                match c.ports(reg, a.node)?.output(port) {
                    Some(PortType::Matte) => {
                        if let Some(n) = c.node_mut(w) {
                            n.inputs.insert("in".to_owned(), Some(source));
                        }
                    }
                    Some(_) => c.connect(reg, w, "in", source)?,
                    None => {
                        return Err(err(
                            ErrorCode::InvalidValue,
                            format!("{} has no output called {port}.", node.name),
                        ));
                    }
                }
                c.set_param(reg, w, "path", ParamValue::Const(Plain::Str(path.clone())))?;
                let f = frame.round() as i64;
                self.plan(&c, w, f, f, true)?;
                let colour = self.colour(&c)?;
                let req = Job0 {
                    comp: &c,
                    registry: reg,
                    colour: &colour,
                    node: w,
                    output: "out",
                    frame,
                    region: None,
                    layers: None,
                    stop: None,
                    proxy: protostar_engine::Proxy::Full,
                };
                self.backend()?.write_one(&req).map_err(|e| render_error(&e))?
            }
        };
        Ok(json!({
            "node": a.node,
            "port": port,
            "frame": frame,
            "path": written.to_string_lossy().replace('\\', "/"),
            "device": self.backend()?.device(),
        }))
    }

    fn range(&mut self, comp: &Comp, reg: &Registry, a: &RenderRange) -> Result<Json> {
        let node = comp.node(a.node).ok_or_else(|| unknown_node(a.node))?;
        if !node.ty.is("protostar.write") {
            return Err(err(
                ErrorCode::InvalidValue,
                format!("render.range renders a Write; {} is a {}.", node.name, node.ty),
            )
            .hint("Connect a Write to it, or use render.frame with a path for one frame."));
        }
        let first = a.first.unwrap_or(comp.settings.frames.first);
        let last = a.last.unwrap_or(comp.settings.frames.last);
        if last < first {
            return Err(err(ErrorCode::InvalidValue, format!("The range {first} to {last} runs backwards.")));
        }
        let plan = self.plan(comp, a.node, first, last, false)?;
        let files = Arc::downgrade(&plan);
        let colour = self.write_colour(comp, node)?;
        let backend = self.backend()?;
        let device = backend.device();
        let progress = Arc::new(Mutex::new(Progress {
            state: State::Running,
            done: 0,
            current: None,
            last_path: None,
            error: None,
        }));
        let cancel = Arc::new(AtomicBool::new(false));
        let thread = {
            let (comp, reg, progress, cancel, node) =
                (comp.clone(), reg.clone(), Arc::clone(&progress), Arc::clone(&cancel), a.node);
            std::thread::spawn(move || {
                let _reservation = plan;
                // Dropped unfinished, when it stops or fails, it leaves no file
                // and keeps the movie that was there.
                let mut movie = None;
                let set = |f: &dyn Fn(&mut Progress)| f(&mut progress.lock().unwrap_or_else(PoisonError::into_inner));
                for frame in first..=last {
                    if cancel.load(Ordering::Relaxed) {
                        set(&|p| p.state = State::Cancelled);
                        return;
                    }
                    set(&|p| p.current = Some(frame));
                    let req = Job0 {
                        comp: &comp,
                        registry: &reg,
                        colour: &colour,
                        node,
                        output: "out",
                        frame: frame as f64,
                        region: None,
                        layers: None,
                        stop: None,
                        proxy: protostar_engine::Proxy::Full,
                    };
                    let written = backend.write(&req, &mut movie).and_then(|path| {
                        if frame == last {
                            finish(&req, movie.take())?;
                        }
                        Ok(path)
                    });
                    match written {
                        Ok(path) => set(&|p| {
                            p.done += 1;
                            p.last_path = Some(path.clone());
                        }),
                        Err(e) => {
                            set(&|p| {
                                p.state = State::Failed;
                                p.error = Some(format!("Frame {frame}: {e}."));
                            });
                            return;
                        }
                    }
                }
                set(&|p| {
                    p.state = State::Done;
                    p.current = None;
                });
            })
        };
        let id = format!("job_{:04}", self.next_job + 1);
        self.next_job += 1;
        let mut job = Job { node: a.node, first, last, device, progress, cancel, thread: Some(thread), files };
        if a.wait.unwrap_or(false) {
            job.wait();
        }
        let status = job.status(&id);
        self.jobs.insert(id, job);
        Ok(status)
    }
}

fn px_count(r: Rect) -> u64 {
    r.width() as u64 * r.height() as u64
}

/// What a picture shows: a layer through a display and view.
#[derive(Debug, Default)]
struct View {
    layer: Option<String>,
    display: Option<String>,
    view: Option<String>,
}

/// `px` (`w` × `h`) averaged down to `ow` × `oh`: each output pixel the mean
/// of the input pixels whose centres fall in it, in scene-linear light.
fn shrink(px: &[[f32; 4]], w: u32, h: u32, ow: u32, oh: u32) -> Vec<[f32; 4]> {
    if (ow, oh) == (w, h) {
        return px.to_vec();
    }
    let span = |o: u32, n: u32, on: u32| {
        let a = (u64::from(o) * u64::from(n) / u64::from(on)) as usize;
        let b = ((u64::from(o) + 1) * u64::from(n) / u64::from(on)) as usize;
        a..b.max(a + 1)
    };
    let mut out = Vec::with_capacity(ow as usize * oh as usize);
    for oy in 0..oh {
        let ys = span(oy, h, oh);
        for ox in 0..ow {
            let xs = span(ox, w, ow);
            let mut sum = [0.0f64; 4];
            let mut n = 0.0;
            for y in ys.clone() {
                for x in xs.clone() {
                    let p = px[y * w as usize + x];
                    for s in 0..4 {
                        sum[s] += f64::from(p[s]);
                    }
                    n += 1.0;
                }
            }
            out.push(std::array::from_fn(|s| (sum[s] / n) as f32));
        }
    }
    out
}

/// A picture as the viewer would show it.
struct Shown {
    px: Vec<[f32; 4]>,
    w: u32,
    h: u32,
    layer: String,
    display: String,
    view: String,
    srgb: bool,
}

fn png(w: u32, h: u32, px: &[[f32; 4]], srgb: bool) -> Result<String> {
    let png = protostar_io::write::encode_png(w, h, px, false, false, srgb)
        .map_err(|e| err(ErrorCode::RenderError, format!("Can't make the PNG: {e}.")))?;
    Ok(BASE64_STANDARD.encode(png))
}

/// The output a frame request reads: `out` unless it names another.
fn port_of(port: &Option<String>) -> &str {
    port.as_deref().unwrap_or("out")
}
