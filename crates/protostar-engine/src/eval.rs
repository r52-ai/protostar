// SPDX-License-Identifier: MIT OR Apache-2.0
//! Evaluating a comp at a frame (ADR 0008):
//!
//! 1. **Resolve.** From the node asked for, walk upstream. Disabled nodes,
//!    nodes outside their time range, groups and their Input and Output
//!    nodes pass through to what feeds them, so only nodes that do work are
//!    left, each at the frame it is asked for.
//! 2. **Describe.** Each of those works out its output's description
//!    (windows, layers, colour space) and its key, inputs first.
//! 3. **Request.** From the output back upstream, each node turns the region
//!    it must fill into the regions it needs from its inputs.
//! 4. **Render.** Downstream, each node fills the tiles of its region that
//!    the cache doesn't hold, in parallel on the CPU.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

use protostar_color::Colour;
use protostar_graph::registry::{DOT, GROUP, INPUT, OUTPUT};
use protostar_graph::{Comp, Id, Manifest, Node, Plain, PortType, Registry, Source};

use crate::cache::{CacheStats, NodeKey, TileCache};
use crate::geom::{Rect, TileId};
use crate::image::{ImageInfo, Input, Plane, Tile};
use crate::op::{Ctx, LayerSet, Op};
use crate::proxy::Proxy;
use crate::worker::Stop;
use crate::{EngineError, Result};

/// The default cache budget: 2 GiB of f32 tiles.
pub const DEFAULT_CACHE: usize = 2 << 30;

/// The node types' code and the tiles they have rendered.
pub struct Engine {
    ops: HashMap<String, Arc<dyn Op>>,
    cache: Mutex<TileCache>,
    threads: usize,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut types: Vec<&String> = self.ops.keys().collect();
        types.sort();
        f.debug_struct("Engine").field("types", &types).field("threads", &self.threads).finish()
    }
}

/// What to render: a node's output at a frame, over a region.
#[derive(Clone, Copy, Debug)]
pub struct Request<'a> {
    pub comp: &'a Comp,
    pub registry: &'a Registry,
    /// The comp's OCIO config, loaded from its settings.
    pub colour: &'a Colour,
    pub node: Id,
    /// Which of the node's outputs: `out` for most nodes; a Keyer also
    /// has `matte`.
    pub output: &'a str,
    pub frame: f64,
    /// The region to fill; the format when `None`.
    pub region: Option<Rect>,
    /// The layers wanted, such as the one a viewer shows; every layer when
    /// `None`. Nodes that [narrow](Op::narrows) render only these, and ask
    /// their inputs only for what these need.
    pub layers: Option<&'a [&'a str]>,
    /// Checked before each step and each tile; once it is set the render
    /// fails with [`EngineError::stopped`] (ADR 0042).
    pub stop: Option<&'a Stop>,
    /// The scale to render at (ADR 0044): at ½ or ¼, `region` and the
    /// image's windows are in proxy pixels.
    pub proxy: Proxy,
}

/// A rendered image: its description and the tiles over the region asked
/// for.
#[derive(Clone, Debug)]
pub struct Rendered {
    pub info: ImageInfo,
    /// The region asked for (not clipped to the data window).
    pub region: Rect,
    pub stats: RenderStats,
    tiles: Arc<Tiles>,
}

/// How much work a render did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderStats {
    /// Nodes that did work, after pass-throughs were resolved.
    pub nodes: usize,
    pub tiles_rendered: usize,
    pub tiles_cached: usize,
}

impl Rendered {
    /// The pixels of `layer` over `rect`, rows from the top, zero outside
    /// the data window and the region rendered.
    #[must_use]
    pub fn pixels(&self, layer: &str, rect: Rect) -> Vec<[f32; 4]> {
        let input = self.as_input();
        let mut out = Vec::with_capacity((rect.width() * rect.height()) as usize);
        for y in rect.y0..rect.y1 {
            for x in rect.x0..rect.x1 {
                out.push(input.pixel(layer, x, y));
            }
        }
        out
    }

    /// A render made elsewhere, such as on the GPU.
    #[must_use]
    pub fn new(info: ImageInfo, region: Rect, stats: RenderStats, tiles: HashMap<TileId, Arc<Tile>>) -> Self {
        Self { info, region, stats, tiles: Arc::new(tiles) }
    }

    /// The image as a node input sees it.
    #[must_use]
    pub fn as_input(&self) -> Input {
        Input { info: self.info.clone(), tiles: Arc::clone(&self.tiles) }
    }
}

/// One node's tiles at one frame.
type Tiles = HashMap<TileId, Arc<Tile>>;

/// A node that does work, one of its outputs (its place in the manifest's
/// outputs), at the frame it is asked for. A node whose two outputs are
/// both used is two units, each rendered on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Unit {
    node: Id,
    output: usize,
    frame: u64,
}

impl Unit {
    fn new(node: Id, output: usize, frame: f64) -> Self {
        Self { node, output, frame: frame.to_bits() }
    }
}

struct Prep<'c> {
    id: Id,
    node: &'c Node,
    /// The output rendered, by name.
    output: &'c str,
    op: Arc<dyn Op>,
    frame: f64,
    /// `frame` less the node's time offset.
    source_frame: f64,
    params: BTreeMap<String, Plain>,
    /// The op's inputs, in manifest order, the shared mask left out.
    inputs: Vec<Option<Unit>>,
    /// The shared controls' mask, when the node has them and it is wired.
    mask: Option<Unit>,
    shared: bool,
    info: ImageInfo,
    key: NodeKey,
}

struct Walk<'c> {
    comp: &'c Comp,
    registry: &'c Registry,
    colour: &'c Colour,
    stop: Option<&'c Stop>,
    proxy: Proxy,
    /// The comp's format at the proxy scale.
    format: protostar_graph::comp::Format,
    /// Every node, and the group it sits in.
    index: HashMap<Id, (&'c Node, Option<Id>)>,
    preps: HashMap<Unit, Prep<'c>>,
    /// Inputs before the nodes that use them.
    order: Vec<Unit>,
    busy: HashSet<Unit>,
}

impl Engine {
    #[must_use]
    pub fn new() -> Self {
        Self::with_cache(DEFAULT_CACHE)
    }

    #[must_use]
    pub fn with_cache(bytes: usize) -> Self {
        let threads = std::thread::available_parallelism().map_or(4, std::num::NonZero::get);
        Self { ops: HashMap::new(), cache: Mutex::new(TileCache::new(bytes)), threads }
    }

    /// Gives node type `id@version` its code.
    pub fn register(&mut self, type_ref: &str, op: Arc<dyn Op>) {
        self.ops.insert(type_ref.to_owned(), op);
    }

    /// Renders on the CPU tiles at a time: those threads at most.
    pub fn set_threads(&mut self, threads: usize) {
        self.threads = threads.max(1);
    }

    #[must_use]
    pub fn cache_stats(&self) -> CacheStats {
        self.cache().stats()
    }

    pub fn clear_cache(&self) {
        for op in self.ops.values() {
            op.clear_cache();
        }
        self.cache().clear();
    }

    fn cache(&self) -> std::sync::MutexGuard<'_, TileCache> {
        self.cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The description of a node's output at a frame, without rendering.
    pub fn info(&self, req: &Request<'_>) -> Result<ImageInfo> {
        let mut walk = Walk::new(req);
        match walk.resolve(self, req.node, req.output, req.frame)? {
            Some(u) => Ok(walk.preps[&u].info.clone()),
            None => Ok(walk.empty()),
        }
    }

    /// The comp frames the footage behind a node's output covers, first and
    /// last: the sequence of the nearest Read up its main line, moved by the
    /// time offsets between them. `None` when there is none: a still, or a
    /// generated image.
    pub fn frame_range(&self, req: &Request<'_>) -> Result<Option<[f64; 2]>> {
        let mut walk = Walk::new(req);
        let Some(top) = walk.resolve(self, req.node, req.output, req.frame)? else { return Ok(None) };
        let mut ranges: HashMap<Unit, Option<[f64; 2]>> = HashMap::new();
        for u in &walk.order {
            let prep = &walk.preps[u];
            let input = prep.inputs.iter().flatten().find_map(|i| ranges[i]);
            ranges.insert(*u, prep.op.frame_range(&walk.ctx(prep), input)?);
        }
        Ok(ranges[&top])
    }

    /// Renders a node's output at a frame.
    pub fn render(&self, req: &Request<'_>) -> Result<Rendered> {
        let (plan, mut held) = self.plan_with(req, |key, id| self.cache().get(key, id))?;
        let Some(top) = plan.top else {
            return Ok(Rendered { info: plan.info, region: plan.region, stats: plan.stats, tiles: Arc::default() });
        };
        // Render pass: tiles flow downstream.
        let mut done: HashMap<Unit, Arc<Tiles>> = HashMap::new();
        for (step, mut tiles) in held.drain(..).enumerate() {
            plan.check()?;
            let unit = plan.unit(step);
            let prep = plan.prep(step);
            let todo = plan.todo(step);
            let made = self.render_tiles(&plan.walk, prep, todo, &done)?;
            let mut cache = self.cache();
            for (id, t) in todo.iter().zip(made) {
                cache.put(prep.key, *id, Arc::clone(&t));
                tiles.insert(*id, t);
            }
            drop(cache);
            done.insert(unit, Arc::new(tiles));
        }
        let tiles = done.remove(&plan.unit(top)).unwrap_or_default();
        Ok(Rendered { info: plan.info, region: plan.region, stats: plan.stats, tiles })
    }

    fn render_tiles(
        &self,
        walk: &Walk<'_>,
        prep: &Prep<'_>,
        todo: &[TileId],
        done: &HashMap<Unit, Arc<Tiles>>,
    ) -> Result<Vec<Arc<Tile>>> {
        if todo.is_empty() {
            return Ok(Vec::new());
        }
        let as_input =
            |u: &Unit| Input { info: walk.preps[u].info.clone(), tiles: done.get(u).cloned().unwrap_or_default() };
        let inputs: Vec<Option<Input>> = prep.inputs.iter().map(|i| i.as_ref().map(as_input)).collect();
        let mask = prep.mask.as_ref().map(as_input);
        let ctx = walk.ctx(prep);
        let one = |id: TileId| -> Result<Arc<Tile>> {
            walk.check()?;
            let mut tile = prep.op.render(&ctx, &prep.info, id, &inputs)?;
            if prep.shared {
                tile = shared_controls(
                    &ctx,
                    &prep.info,
                    id,
                    tile,
                    inputs.first().and_then(Option::as_ref),
                    mask.as_ref(),
                )?;
            }
            if prep.op.narrows() {
                tile.layers.retain(|name, _| prep.info.layer(name).is_some());
            }
            Ok(Arc::new(tile))
        };
        let threads = self.threads.min(todo.len());
        if threads <= 1 {
            return todo.iter().map(|&id| one(id)).collect();
        }
        let chunk = todo.len().div_ceil(threads);
        std::thread::scope(|s| {
            let handles: Vec<_> = todo
                .chunks(chunk)
                .map(|ids| s.spawn(|| ids.iter().map(|&id| one(id)).collect::<Result<Vec<_>>>()))
                .collect();
            let mut out = Vec::with_capacity(todo.len());
            for h in handles {
                out.extend(h.join().map_err(|_| EngineError::new("a render thread panicked"))??);
            }
            Ok(out)
        })
    }
}

/// A render worked out but not done: the nodes that do work, inputs
/// first, each with its context, its inputs and the region it must fill.
/// The CPU path renders a plan itself; another executor, such as the GPU
/// one, walks the same plan, so both see the same graph, parameters and
/// regions.
pub struct Plan<'c> {
    walk: Walk<'c>,
    index: HashMap<Unit, usize>,
    regions: HashMap<Unit, Rect>,
    /// Each step's tiles to fill: its region's, less those taken from a
    /// cache.
    todo: Vec<Vec<TileId>>,
    /// Tiles to fill, and tiles taken from a cache.
    pub stats: RenderStats,
    /// The step that gives the output; `None` for an empty image.
    pub top: Option<usize>,
    /// The output's description.
    pub info: ImageInfo,
    /// All selectable output layers, including those omitted from this render.
    pub available_layers: Vec<String>,
    /// The region asked for.
    pub region: Rect,
}

impl std::fmt::Debug for Plan<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Plan").field("steps", &self.len()).field("top", &self.top).finish_non_exhaustive()
    }
}

impl Plan<'_> {
    fn unit(&self, step: usize) -> Unit {
        self.walk.order[step]
    }

    fn prep(&self, step: usize) -> &Prep<'_> {
        &self.walk.preps[&self.unit(step)]
    }

    /// How many steps: nodes that do work.
    #[must_use]
    pub fn len(&self) -> usize {
        self.walk.order.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.walk.order.is_empty()
    }

    /// [`EngineError::stopped`] once the request's [`Stop`] is set: an
    /// executor checks before each step and each tile.
    pub fn check(&self) -> Result<()> {
        self.walk.check()
    }

    /// Step `step` as its code sees it.
    #[must_use]
    pub fn ctx(&self, step: usize) -> Ctx<'_> {
        self.walk.ctx(self.prep(step))
    }

    #[must_use]
    pub fn op(&self, step: usize) -> &Arc<dyn Op> {
        &self.prep(step).op
    }

    /// The node's type, as `id@version`.
    #[must_use]
    pub fn type_ref(&self, step: usize) -> String {
        self.prep(step).node.ty.to_string()
    }

    #[must_use]
    pub fn info(&self, step: usize) -> &ImageInfo {
        &self.prep(step).info
    }

    /// The step's inputs, in manifest order, the shared mask left out: the
    /// steps that feed them.
    #[must_use]
    pub fn inputs(&self, step: usize) -> Vec<Option<usize>> {
        self.prep(step).inputs.iter().map(|u| u.map(|u| self.index[&u])).collect()
    }

    /// The shared controls' mask, when wired.
    #[must_use]
    pub fn mask(&self, step: usize) -> Option<usize> {
        self.prep(step).mask.map(|u| self.index[&u])
    }

    /// Whether the node has the shared controls.
    #[must_use]
    pub fn shared(&self, step: usize) -> bool {
        self.prep(step).shared
    }

    /// The region the step must fill: what its consumers need of it,
    /// within its data window.
    #[must_use]
    pub fn need(&self, step: usize) -> Rect {
        let u = self.unit(step);
        self.regions.get(&u).copied().unwrap_or(Rect::EMPTY).intersect(&self.prep(step).info.data_window)
    }

    /// The tiles the step must fill: those of [`Plan::need`] that weren't
    /// taken from a cache.
    #[must_use]
    pub fn todo(&self, step: usize) -> &[TileId] {
        &self.todo[step]
    }

    /// The step's cache key.
    #[must_use]
    pub fn key(&self, step: usize) -> NodeKey {
        self.prep(step).key
    }
}

impl Engine {
    /// Works out a render without doing it: every tile of every step's
    /// region is to be filled, whatever the cache holds.
    pub fn plan<'c>(&self, req: &Request<'c>) -> Result<Plan<'c>> {
        Ok(self.plan_with(req, |_, _| None::<()>)?.0)
    }

    /// Works out a render, taking from a cache what it holds: `take` gives
    /// a step's tile when the cache has it. Only the tiles left to fill ask
    /// anything of their inputs, so a cached node's inputs may not be
    /// rendered at all. The tiles taken come back by step, held so a
    /// cache's evictions during the render can't lose them.
    pub fn plan_with<'c, T>(
        &self,
        req: &Request<'c>,
        mut take: impl FnMut(NodeKey, TileId) -> Option<T>,
    ) -> Result<(Plan<'c>, Vec<HashMap<TileId, T>>)> {
        let mut walk = Walk::new(req);
        let top = walk.resolve(self, req.node, req.output, req.frame)?;
        let info = top.map_or_else(|| walk.empty(), |u| walk.preps[&u].info.clone());
        let region = req.region.unwrap_or_else(|| info.format_rect());
        let index: HashMap<Unit, usize> = walk.order.iter().enumerate().map(|(i, u)| (*u, i)).collect();
        let mut regions: HashMap<Unit, Rect> = HashMap::new();
        // The layers each step is asked for; every one when `None`.
        let mut wants: HashMap<Unit, Option<LayerSet>> = HashMap::new();
        if let Some(t) = top {
            regions.insert(t, region);
            wants.insert(t, req.layers.map(|l| l.iter().map(|s| (*s).to_owned()).collect()));
        }
        let steps = walk.order.len();
        let mut todo: Vec<Vec<TileId>> = vec![Vec::new(); steps];
        let mut held: Vec<HashMap<TileId, T>> = (0..steps).map(|_| HashMap::new()).collect();
        let mut stats = RenderStats { nodes: steps, ..RenderStats::default() };
        for (step, unit) in walk.order.iter().enumerate().rev() {
            let asked = narrow(walk.preps.get_mut(unit).expect("prepared"), wants.get(unit).cloned().flatten());
            let prep = &walk.preps[unit];
            let need = regions.get(unit).copied().unwrap_or(Rect::EMPTY).intersect(&prep.info.data_window);
            for id in need.tiles() {
                match take(prep.key, id) {
                    Some(t) => {
                        held[step].insert(id, t);
                    }
                    None => todo[step].push(id),
                }
            }
            stats.tiles_cached += held[step].len();
            stats.tiles_rendered += todo[step].len();
            // Cache entries are whole tiles. Even a one-pixel Viewer probe
            // must supply enough input to fill the rest of each missing tile.
            // Otherwise a later hit can return the plate in place of a title.
            let missing =
                todo[step].iter().fold(Rect::EMPTY, |r, id| r.union(&id.rect())).intersect(&prep.info.data_window);
            if missing.is_empty() {
                continue;
            }
            let ctx = walk.ctx(prep);
            for (i, input) in prep.inputs.iter().enumerate() {
                let Some(u) = input else { continue };
                let mut r = prep.op.request(&ctx, missing, i, &walk.preps[u].info);
                if prep.shared && i == 0 {
                    r = r.union(&missing); // the mix and the layers passed through
                }
                let e = regions.entry(*u).or_insert(Rect::EMPTY);
                *e = e.union(&r);
                let layers = asked.as_ref().map(|a| {
                    let mut l = prep.op.input_layers(&ctx, a, i, &walk.preps[u].info);
                    if prep.shared && i == 0 {
                        l.extend(a.iter().cloned()); // the layers passed through
                    }
                    l
                });
                want(&mut wants, *u, layers);
            }
            if let Some(m) = prep.mask {
                let e = regions.entry(m).or_insert(Rect::EMPTY);
                *e = e.union(&missing);
                want(&mut wants, m, Some(LayerSet::from(["rgba".to_owned()])));
            }
        }
        // The output's description, as narrowed.
        let available_layers = info.layers.iter().map(|l| l.name.clone()).collect();
        let info = top.map_or(info, |u| walk.preps[&u].info.clone());
        let top = top.map(|u| index[&u]);
        Ok((Plan { walk, index, regions, todo, stats, top, info, available_layers, region }, held))
    }
}

/// Narrows a step to the layers asked of it, when its node can: its
/// description keeps only those, and its key changes when that drops a
/// layer, so its tiles aren't mistaken for whole ones. Gives the layers it
/// renders, or `None` when it renders all of them.
fn narrow(prep: &mut Prep<'_>, asked: Option<LayerSet>) -> Option<LayerSet> {
    let asked = asked?;
    if !prep.op.narrows() {
        return None;
    }
    let before = prep.info.layers.len();
    prep.info.layers.retain(|l| asked.contains(&l.name));
    let kept: LayerSet = prep.info.layers.iter().map(|l| l.name.clone()).collect();
    if kept.len() != before {
        let mut h = DefaultHasher::new();
        prep.key.hash(&mut h);
        kept.hash(&mut h);
        prep.key = h.finish();
    }
    Some(kept)
}

/// Adds `layers` to what step `unit` is asked for; `None`, every layer,
/// takes in any set.
fn want(wants: &mut HashMap<Unit, Option<LayerSet>>, unit: Unit, layers: Option<LayerSet>) {
    match wants.get_mut(&unit) {
        None => {
            wants.insert(unit, layers);
        }
        Some(w) => match (w.as_mut(), layers) {
            (Some(have), Some(more)) => have.extend(more),
            _ => *w = None,
        },
    }
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl<'c> Walk<'c> {
    fn new(req: &Request<'c>) -> Self {
        let mut index = HashMap::new();
        fn add<'c>(
            index: &mut HashMap<Id, (&'c Node, Option<Id>)>,
            graph: &'c protostar_graph::Graph,
            parent: Option<Id>,
        ) {
            for (id, node) in &graph.nodes {
                index.insert(*id, (node, parent));
                if let Some(g) = &node.graph {
                    add(index, g, Some(*id));
                }
            }
        }
        add(&mut index, &req.comp.graph, None);
        Self {
            comp: req.comp,
            registry: req.registry,
            colour: req.colour,
            stop: req.stop,
            proxy: req.proxy,
            format: req.proxy.format(req.comp.settings.format),
            index,
            preps: HashMap::new(),
            order: Vec::new(),
            busy: HashSet::new(),
        }
    }

    fn check(&self) -> Result<()> {
        self.stop.map_or(Ok(()), Stop::check)
    }

    fn empty(&self) -> ImageInfo {
        ImageInfo::empty(self.format, &self.comp.settings.colour.working)
    }

    fn ctx<'p>(&'p self, prep: &'p Prep<'c>) -> Ctx<'p> {
        Ctx {
            id: prep.id,
            name: &prep.node.name,
            output: prep.output,
            frame: prep.frame,
            source_frame: prep.source_frame,
            fps: self.comp.settings.fps,
            first_frame: self.comp.settings.frames.first,
            params: &prep.params,
            colour: self.colour,
            working: &self.comp.settings.colour.working,
            format: &self.format,
            proxy: self.proxy,
            variables: &self.comp.settings.variables,
        }
    }

    fn node(&self, id: Id) -> Result<(&'c Node, Option<Id>)> {
        self.index.get(&id).copied().ok_or_else(|| EngineError::new(format!("there is no node {id}")))
    }

    fn manifest(&self, node: &Node) -> Result<&'c Arc<Manifest>> {
        self.registry
            .get(&node.ty)
            .ok_or_else(|| EngineError::node(&node.name, format!("is a {}, which this build doesn't know", node.ty)))
    }

    /// The first input that isn't the shared mask: what a disabled node
    /// passes through.
    fn first_input(m: &Manifest) -> Option<&str> {
        m.inputs
            .iter()
            .find(|(name, spec)| !(m.shared && name == "mask") && spec.ty != PortType::Data)
            .map(|(name, _)| name.as_str())
    }

    fn source(&mut self, engine: &Engine, src: Option<&Source>, frame: f64) -> Result<Option<Unit>> {
        match src {
            Some(s) => self.resolve(engine, s.node, &s.port, frame),
            None => Ok(None),
        }
    }

    /// The node that does the work for output `port` of `id` at `frame`,
    /// prepared; `None` for an empty image. A node passed through (disabled,
    /// outside its time range) gives its first input whichever output is
    /// asked for; a group's output `port` is its Output node for that port.
    fn resolve(&mut self, engine: &Engine, id: Id, port: &str, frame: f64) -> Result<Option<Unit>> {
        let (node, parent) = self.node(id)?;
        let manifest = self.manifest(node)?;
        if node.ty.is(GROUP) {
            let inner = node
                .graph
                .as_ref()
                .and_then(|g| g.nodes.values().find(|n| n.ty.is(OUTPUT) && protostar_graph::output_port(n) == port));
            let src = inner.and_then(|o| o.inputs.get("in")).and_then(Option::as_ref);
            return self.source(engine, src, frame);
        }
        if node.ty.is(OUTPUT) || node.ty.is(DOT) {
            let src = node.inputs.get("in").and_then(Option::as_ref);
            return self.source(engine, src, frame);
        }
        if node.ty.is(INPUT) {
            let Some(group) = parent else { return Ok(None) };
            let (g, _) = self.node(group)?;
            let src = g.inputs.get(&node.name).and_then(Option::as_ref);
            return self.source(engine, src, frame);
        }
        let first = || Self::first_input(manifest).and_then(|n| node.inputs.get(n)).and_then(Option::as_ref);
        if node.disabled {
            return self.source(engine, first(), frame);
        }
        if let Some(t) = node.time
            && !(t.first as f64 <= frame && frame <= t.last as f64)
        {
            return self.source(engine, first(), frame - t.offset as f64);
        }
        let output = manifest
            .outputs
            .iter()
            .position(|(name, _)| name == port)
            .ok_or_else(|| EngineError::node(&node.name, format!("has no output called {port}")))?;
        let unit = Unit::new(id, output, frame);
        if !self.preps.contains_key(&unit) {
            self.prepare(engine, unit, node, manifest)?;
        }
        Ok(Some(unit))
    }

    fn prepare(&mut self, engine: &Engine, unit: Unit, node: &'c Node, manifest: &'c Arc<Manifest>) -> Result<()> {
        if !self.busy.insert(unit) {
            return Err(EngineError::node(&node.name, "feeds itself"));
        }
        let op = engine.ops.get(&node.ty.to_string()).cloned().ok_or_else(|| {
            EngineError::node(&node.name, format!("is a {}, which has no code in this build", node.ty))
        })?;
        let frame = f64::from_bits(unit.frame);
        let mut params = params_at(self.comp, self.registry, unit.node, manifest, frame)?;
        self.proxy.params(manifest, &mut params).map_err(|e| EngineError::node(&node.name, e.message))?;
        let offset = node.time.map_or(0.0, |t| t.offset as f64);
        let mut prep = Prep {
            id: unit.node,
            node,
            output: &manifest.outputs[unit.output].0,
            op,
            frame,
            source_frame: frame - offset,
            params,
            inputs: Vec::new(),
            mask: None,
            shared: manifest.shared,
            info: self.empty(),
            key: 0,
        };
        if let Some(prepared) = prep.op.prepare_frame(&self.ctx(&prep))? {
            prep.op = prepared;
        }
        let mut inputs = Vec::new();
        for (name, spec) in &manifest.inputs {
            let src = node.inputs.get(name).and_then(Option::as_ref);
            if manifest.shared && name == "mask" {
                prep.mask = self.source(engine, src, prep.source_frame)?;
                continue;
            }
            if src.is_none() && !spec.optional {
                return Err(EngineError::node(&node.name, format!("needs its {name} input connected")));
            }
            inputs.push(src);
        }
        let mut units = Vec::new();
        for (i, &src) in inputs.iter().enumerate() {
            let asked = prep.op.input_frame(&self.ctx(&prep), i);
            units.push(self.source(engine, src, asked)?);
        }
        if let Some(&src) = inputs.first()
            && let Some(frame) = prep.op.adjacent_frame(&self.ctx(&prep))
        {
            units.push(self.source(engine, src, frame)?);
        }
        for &(index, time) in prep.op.extra_frames() {
            let src = inputs.get(index).ok_or_else(|| EngineError::node(&node.name, "invalid sample input"))?;
            units.push(self.source(engine, *src, time)?);
        }
        prep.inputs = units;
        let infos: Vec<Option<&ImageInfo>> =
            prep.inputs.iter().map(|u| u.as_ref().map(|u| &self.preps[u].info)).collect();
        let ctx = self.ctx(&prep);
        let info = prep.op.info(&ctx, &infos)?;

        let mut h = DefaultHasher::new();
        node.ty.to_string().hash(&mut h);
        prep.output.hash(&mut h);
        for (name, value) in &prep.params {
            name.hash(&mut h);
            hash_plain(value, &mut h);
        }
        // A generator can move inside the same tile when the comp is resized.
        // The image description also changes which pixels and layers are valid.
        for format in [ctx.format, &info.format] {
            format.width.hash(&mut h);
            format.height.hash(&mut h);
            format.aspect.to_bits().hash(&mut h);
        }
        info.data_window.hash(&mut h);
        info.layers.hash(&mut h);
        info.colour_space.hash(&mut h);
        prep.op.key(&ctx, &mut h)?;
        for u in prep.inputs.iter().chain(std::iter::once(&prep.mask)) {
            u.map(|u| self.preps[&u].key).hash(&mut h);
        }
        self.colour.spec().hash(&mut h);
        self.colour.revision().hash(&mut h);
        self.comp.settings.colour.working.hash(&mut h);
        self.proxy.hash(&mut h);
        prep.info = info;
        prep.key = h.finish();

        self.busy.remove(&unit);
        self.preps.insert(unit, prep);
        self.order.push(unit);
        Ok(())
    }
}

fn hash_plain(v: &Plain, h: &mut impl Hasher) {
    match v {
        Plain::Bool(b) => (0u8, b).hash(h),
        Plain::Int(i) => (1u8, i).hash(h),
        Plain::Float(f) => (2u8, f.to_bits()).hash(h),
        Plain::Str(s) => (3u8, s).hash(h),
        Plain::List(items) => {
            (4u8, items.len()).hash(h);
            for i in items {
                hash_plain(i, h);
            }
        }
        Plain::Map(m) => {
            (5u8, m.len()).hash(h);
            for (k, v) in m {
                k.hash(h);
                hash_plain(v, h);
            }
        }
    }
}

/// Every parameter of `node` at `frame`, defaults filled in: what its
/// code sees in [`Ctx::params`].
///
/// # Errors
/// When an expression fails; the message names the parameter.
pub fn params_at(
    comp: &Comp,
    registry: &Registry,
    id: Id,
    manifest: &Manifest,
    frame: f64,
) -> Result<BTreeMap<String, Plain>> {
    let node = comp.node(id).ok_or_else(|| EngineError::new(format!("there is no node {id}")))?;
    let mut params = BTreeMap::new();
    for (name, spec) in &manifest.params {
        let value = match node.params.get(name) {
            None => spec.default.clone(),
            // Constants and keys need nothing of the comp.
            Some(v) => match v.at(frame) {
                Some(v) => v,
                None => comp.value_at(registry, id, name, frame).map_err(|e| {
                    // "Grade1.gain: …" is said of Grade1 as "Grade1 gain: …".
                    let own = format!("{}.", node.name);
                    let why = e.message.strip_prefix(&own).unwrap_or(&e.message);
                    EngineError::node(&node.name, why.trim_end_matches('.'))
                })?,
            },
        };
        params.insert(name.clone(), value);
    }
    Ok(params)
}

/// The shared controls (data model, Node types): the effect changes only
/// `layer`, and of it only the `channels` chosen (colour, colour and alpha,
/// or alpha alone), and `out = in + (f(in) − in) × mix × mask`. Other
/// layers come from `in`. In a layer with no `a` channel every channel is
/// colour.
pub fn shared_controls(
    ctx: &Ctx<'_>,
    info: &ImageInfo,
    id: TileId,
    mut tile: Tile,
    input: Option<&Input>,
    mask: Option<&Input>,
) -> Result<Tile> {
    let Some(input) = input else { return Ok(tile) };
    let layer = ctx.str("layer")?;
    let channels = ctx.str("channels")?;
    let mix = ctx.f32("mix")?;
    let slot = match ctx.str("mask_channel")? {
        "red" => 0,
        "green" => 1,
        "blue" => 2,
        _ => 3,
    };
    let invert = ctx.bool("mask_invert")?;
    for l in &info.layers {
        if l.name != layer && input.info.layer(&l.name).is_some() {
            tile.layers.insert(l.name.clone(), input.plane(&l.name, id));
        }
    }
    let alpha_slot = info.layer(layer).and_then(|l| l.slot("a"));
    let changes: [bool; 4] = std::array::from_fn(|s| {
        let is_alpha = alpha_slot == Some(s);
        match channels {
            "colour_alpha" => true,
            "alpha" => is_alpha,
            _ => !is_alpha,
        }
    });
    if mix == 1.0 && mask.is_none() && changes == [true; 4] {
        return Ok(tile);
    }
    let Some(effect) = tile.layers.get(layer).cloned() else { return Ok(tile) };
    let before = input.plane(layer, id);
    let r = id.rect();
    let mut out = Plane::zero();
    for y in r.y0..r.y1 {
        for x in r.x0..r.x1 {
            let i = Plane::index(id, x, y);
            let mut m = mix;
            if let Some(mask) = mask {
                let v = mask.pixel("rgba", x, y)[slot].clamp(0.0, 1.0);
                m *= if invert { 1.0 - v } else { v };
            }
            let (a, f) = (before.px[i], effect.px[i]);
            out.px[i] = std::array::from_fn(|c| if changes[c] { a[c] + (f[c] - a[c]) * m } else { a[c] });
        }
    }
    tile.layers.insert(layer.to_owned(), Arc::new(out));
    Ok(tile)
}
