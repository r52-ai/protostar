// SPDX-License-Identifier: MIT OR Apache-2.0
//! The GPU executor: walks the engine's [`Plan`] and fills each step's
//! tiles on the GPU.
//!
//! Every layer of a step's output is a texture array, one array layer per
//! tile (ADR 0017), half float unless the layer asks for f32 (ADR 0015).
//! A node with a kernel gets one dispatch per layer it writes, covering
//! all its tiles (one per pass for a kernel of several, ADR 0020: an
//! earlier pass fills a wider set of tiles in f32, and the next reads it
//! as `read_pass`); the layers it doesn't write share its first input's
//! arrays. A node without one (Read, which decodes files) runs its CPU
//! reference, its inputs read back as needed, and its tiles are uploaded.
//! Only the asked-for node's tiles come back to the CPU.
//!
//! Tiles the GPU cache holds aren't rendered again, and their inputs
//! aren't asked for them. Once a step's missing tiles are rendered, any
//! layer whose tiles sit in more than one texture is copied into one, so
//! the steps after it read one array per layer, and every tile the step
//! used goes back into the cache from there.
//!
//! Each image a kernel reads comes with a tile table in one storage buffer:
//! the tile grid's origin and size, the image's data window, whether it is
//! connected, then the array layer of each tile or −1.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use protostar_engine::{
    CacheStats, Engine, EngineError, ImageInfo, Input, Plan, Plane, Precision, Rect, RenderStats, Rendered, Request,
    Result, TILE, Tile, TileId, shared_controls,
};
use protostar_graph::Manifest;
use wgpu::util::DeviceExt;

use crate::cache::{GTile, GpuCache};
use crate::half::{from_half, to_half};
use crate::kernel::{Kernel, Source, Src};
use crate::prelude::{EXTRA, MAX_READS, ParamsLayout, SYS_SIZE, TABLE_HEADER, entry, prelude};

const TILE_U: u32 = TILE as u32;

/// About how many reads one submit makes before the rest of a pass waits
/// for the next: well under the two seconds Windows allows a submit on a
/// modest graphics card.
const SUBMIT_TAPS: f64 = 1e9;

/// The default GPU cache budget: 2 GiB of textures.
pub const DEFAULT_GPU_CACHE: usize = 2 << 30;

/// Tells textures apart in the cache.
static NEXT_LAYER: AtomicU64 = AtomicU64::new(1);

/// The GPU: a wgpu device and its queue, with the instance and adapter
/// they came from, so a window (the app's eframe) can draw with the same
/// device (ADR 0010).
pub struct Gpu {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// Also held by the window while wgpu waits for the queue to go idle
    /// on resize. Decoding, recording and GPU execution remain concurrent.
    pub surface_lock: Arc<Mutex<()>>,
    /// The adapter's name, such as the graphics card's.
    pub name: String,
    /// Vulkan, DX12, Metal…
    pub backend: String,
}

impl std::fmt::Debug for Gpu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gpu").field("name", &self.name).field("backend", &self.backend).finish_non_exhaustive()
    }
}

impl Gpu {
    /// The fastest GPU on the primary backends (Vulkan, DX12, Metal), or
    /// those `WGPU_BACKEND` names, headless; `WGPU_POWER_PREF=low` picks a
    /// built-in GPU over a separate one.
    ///
    /// # Errors
    /// When there is no usable GPU.
    pub fn open() -> std::result::Result<Gpu, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::from_env().unwrap_or(wgpu::Backends::PRIMARY),
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::from_env().unwrap_or(wgpu::PowerPreference::HighPerformance),
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        }))
        .map_err(|e| format!("no GPU: {e}"))?;
        let info = adapter.get_info();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("protostar"),
            required_features: wgpu::Features::empty(),
            required_limits: adapter.limits(),
            ..Default::default()
        }))
        .map_err(|e| format!("can't open {}: {e}", info.name))?;
        Ok(Gpu {
            instance,
            adapter,
            device,
            queue,
            surface_lock: Arc::default(),
            name: info.name,
            backend: format!("{:?}", info.backend),
        })
    }

    pub(crate) fn submit(&self, commands: wgpu::CommandBuffer) {
        let _guard = self.surface_lock.lock().unwrap_or_else(PoisonError::into_inner);
        self.queue.submit([commands]);
    }
}

struct Registered {
    kernel: Arc<dyn Kernel>,
    params: ParamsLayout,
    /// `passes` in the manifest's `[kernel]`: 1 unless it says more.
    passes: u32,
}

struct Pipeline {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    /// OCIO's uniforms and LUTs, bind group 1.
    ocio: Option<wgpu::BindGroup>,
}

/// One layer of a step's output: its tiles, an array layer each.
pub(crate) struct GLayer {
    pub(crate) id: u64,
    pub(crate) view: wgpu::TextureView,
    texture: wgpu::Texture,
    pub(crate) tiles: Vec<TileId>,
    /// Each tile's array layer.
    index: HashMap<TileId, u32>,
    pub(crate) float: bool,
}

impl GLayer {
    /// The texture's size.
    pub(crate) fn bytes(&self) -> usize {
        self.tiles.len().max(1) * (TILE_U * TILE_U) as usize * if self.float { 16 } else { 8 }
    }

    fn holds(&self, tiles: &[TileId]) -> bool {
        tiles.iter().all(|t| self.index.contains_key(t))
    }
}

/// A node's output left on the GPU by [`GpuExecutor::render_on_gpu`]: each
/// layer a texture array holding the tiles of the region asked for.
pub struct GpuImage {
    /// Names for the layer picker even when only one was rendered.
    pub available_layers: Vec<String>,
    pub info: ImageInfo,
    /// The region asked for.
    pub region: Rect,
    pub stats: RenderStats,
    pub(crate) layers: HashMap<String, Arc<GLayer>>,
}

impl GpuImage {
    /// What its textures take. Some may be the executor's cache's too.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.layers.values().map(|l| l.bytes()).sum()
    }
}

impl std::fmt::Debug for GpuImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut layers: Vec<&String> = self.layers.keys().collect();
        layers.sort();
        f.debug_struct("GpuImage").field("region", &self.region).field("layers", &layers).finish_non_exhaustive()
    }
}

/// A step's output on the GPU, and on the CPU once something there needed
/// it.
#[derive(Default)]
struct GImage {
    layers: HashMap<String, Arc<GLayer>>,
    cpu: OnceLock<Input>,
}

/// Renders plans on the GPU.
pub struct GpuExecutor {
    gpu: Gpu,
    kernels: HashMap<String, Registered>,
    pipelines: Mutex<HashMap<u64, Arc<Pipeline>>>,
    cache: Mutex<GpuCache>,
    /// Bound for an image that isn't there.
    empty: wgpu::TextureView,
}

impl std::fmt::Debug for GpuExecutor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut kernels: Vec<&String> = self.kernels.keys().collect();
        kernels.sort();
        f.debug_struct("GpuExecutor").field("gpu", &self.gpu).field("kernels", &kernels).finish_non_exhaustive()
    }
}

pub(crate) fn gpu_error(e: impl std::fmt::Display) -> EngineError {
    EngineError::new(format!("the GPU: {e}"))
}

impl GpuExecutor {
    #[must_use]
    pub fn new(gpu: Gpu) -> Self {
        let empty = gpu
            .device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("empty"),
                size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            });
        Self {
            gpu,
            kernels: HashMap::new(),
            pipelines: Mutex::new(HashMap::new()),
            cache: Mutex::new(GpuCache::new(DEFAULT_GPU_CACHE)),
            empty,
        }
    }

    #[must_use]
    pub fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    /// An empty texture array, bound for an image that isn't there.
    pub(crate) fn empty_view(&self) -> &wgpu::TextureView {
        &self.empty
    }

    fn cache(&self) -> MutexGuard<'_, GpuCache> {
        self.cache.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What the GPU cache holds and how it has done.
    #[must_use]
    pub fn cache_stats(&self) -> CacheStats {
        self.cache().stats()
    }

    pub fn clear_cache(&self) {
        self.cache().clear();
    }

    /// Sets the GPU cache's budget in bytes, evicting down to it.
    pub fn set_cache_budget(&self, bytes: usize) {
        self.cache().set_budget(bytes);
    }

    /// Gives node type `manifest` its kernel.
    pub fn register(&mut self, manifest: &Manifest, kernel: Arc<dyn Kernel>) {
        let passes = manifest
            .kernel
            .as_ref()
            .and_then(|k| k.get("passes"))
            .and_then(|v| v.as_integer())
            .map_or(1, |n| n.clamp(1, 8) as u32);
        self.kernels.insert(
            manifest.type_ref().to_string(),
            Registered { kernel, params: ParamsLayout::new(manifest), passes },
        );
    }

    /// Whether node type `id@version` runs on the GPU.
    #[must_use]
    pub fn has_kernel(&self, type_ref: &str) -> bool {
        self.kernels.contains_key(type_ref)
    }

    /// Renders a node's output at a frame, as [`Engine::render`] does, on
    /// the GPU, with the GPU's own tile cache.
    pub fn render(&self, engine: &Engine, req: &Request<'_>) -> Result<Rendered> {
        let (plan, held) = engine.plan_with(req, |key, id| self.cache().get(key, id))?;
        let Some(top) = plan.top else {
            return Ok(Rendered::new(plan.info.clone(), plan.region, plan.stats, HashMap::new()));
        };
        let images = self.run(&plan, held)?;
        let tiles = self.download(&plan, top, &images[top])?;
        Ok(Rendered::new(plan.info.clone(), plan.region, plan.stats, tiles))
    }

    /// Renders a node's output as [`GpuExecutor::render`] does, but leaves
    /// it on the GPU, for the viewer to draw (ADR 0010).
    pub fn render_on_gpu(&self, engine: &Engine, req: &Request<'_>) -> Result<GpuImage> {
        let (plan, held) = engine.plan_with(req, |key, id| self.cache().get(key, id))?;
        let Some(top) = plan.top else {
            return Ok(GpuImage {
                available_layers: plan.available_layers,
                info: plan.info.clone(),
                region: plan.region,
                stats: plan.stats,
                layers: HashMap::new(),
            });
        };
        let mut images = self.run(&plan, held)?;
        let layers = std::mem::take(&mut images[top].layers);
        Ok(GpuImage {
            info: plan.info,
            available_layers: plan.available_layers,
            region: plan.region,
            stats: plan.stats,
            layers,
        })
    }

    /// Renders every step of a plan, in order.
    fn run(&self, plan: &Plan<'_>, mut held: Vec<HashMap<TileId, GTile>>) -> Result<Vec<GImage>> {
        let mut images: Vec<GImage> = Vec::with_capacity(plan.len());
        for (step, held) in held.drain(..).enumerate() {
            plan.check()?;
            let tiles = plan.todo(step);
            let image = if tiles.is_empty() {
                GImage::default()
            } else {
                let ctx = plan.ctx(step);
                let infos: Vec<Option<&ImageInfo>> =
                    plan.inputs(step).iter().map(|i| i.map(|i| plan.info(i))).collect();
                match self.kernels.get(&plan.type_ref(step)) {
                    Some(r) if r.kernel.on_gpu(&ctx, &infos) => self.run_kernel(plan, step, r, tiles, &images)?,
                    _ => self.run_cpu(plan, step, tiles, &images)?,
                }
            };
            let image = self.complete(plan, step, image, &held)?;
            images.push(image);
        }
        Ok(images)
    }

    /// Makes a step's output whole: each layer one array holding every
    /// tile of the step's region, from the tiles just rendered and those
    /// the cache held. Then the cache takes them all from there.
    fn complete(
        &self,
        plan: &Plan<'_>,
        step: usize,
        mut image: GImage,
        held: &HashMap<TileId, GTile>,
    ) -> Result<GImage> {
        let need = plan.need(step).tiles();
        if need.is_empty() {
            return Ok(image);
        }
        let info = plan.info(step);
        let d = &self.gpu.device;
        let scope = d.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("assemble") });
        let mut copied = false;
        for l in &info.layers {
            let fresh = image.layers.get(&l.name).cloned();
            if fresh.as_ref().is_some_and(|g| g.holds(&need)) {
                continue;
            }
            let source = |t: &TileId| -> Option<(Arc<GLayer>, u32)> {
                match held.get(t) {
                    Some(g) => g.layer(&l.name).map(|(g, z)| (Arc::clone(g), z)),
                    None => fresh.as_ref().and_then(|g| g.index.get(t).map(|z| (Arc::clone(g), *z))),
                }
            };
            let sources: Vec<Option<(Arc<GLayer>, u32)>> = need.iter().map(source).collect();
            // Every tile already in one array that holds them all: use it.
            if let Some(Some((first, _))) = sources.first()
                && first.holds(&need)
                && sources.iter().all(|s| s.as_ref().is_some_and(|(g, _)| g.id == first.id))
            {
                let first = Arc::clone(first);
                image.layers.insert(l.name.clone(), first);
                continue;
            }
            if sources.iter().all(Option::is_none) {
                continue;
            }
            let float = l.precision == Precision::Float;
            let layer = self.new_layer(&need, float, &l.name);
            for (z, s) in sources.iter().enumerate() {
                let Some((from, fz)) = s else { continue };
                if from.float != float {
                    return Err(plan.ctx(step).error("a cached tile's precision doesn't match its layer"));
                }
                enc.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &from.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d { x: 0, y: 0, z: *fz },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: &layer.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d { x: 0, y: 0, z: z as u32 },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::Extent3d { width: TILE_U, height: TILE_U, depth_or_array_layers: 1 },
                );
                copied = true;
            }
            image.layers.insert(l.name.clone(), Arc::new(layer));
        }
        if copied {
            self.gpu.submit(enc.finish());
        }
        if let Some(e) = pollster::block_on(scope.pop()) {
            return Err(gpu_error(e));
        }
        if !held.is_empty() {
            // What was read back covered only the tiles rendered.
            image.cpu = OnceLock::new();
        }

        let key = plan.key(step);
        let mut cache = self.cache();
        for t in &need {
            let mut tile = GTile::default();
            for (name, g) in &image.layers {
                if let Some(z) = g.index.get(t) {
                    tile.layers.push((name.clone(), Arc::clone(g), *z));
                }
            }
            cache.put(key, *t, tile);
        }
        Ok(image)
    }

    fn run_kernel(
        &self,
        plan: &Plan<'_>,
        step: usize,
        r: &Registered,
        tiles: &[TileId],
        images: &[GImage],
    ) -> Result<GImage> {
        let ctx = plan.ctx(step);
        let info = plan.info(step);
        let inputs = plan.inputs(step);
        let infos: Vec<Option<&ImageInfo>> = inputs.iter().map(|i| i.map(|i| plan.info(i))).collect();
        let mut jobs = r.kernel.jobs(&ctx, info, &infos)?;
        if plan.op(step).narrows() {
            // Only the layers asked for (a kernel may name its `layer`
            // parameter's whatever was asked).
            jobs.retain(|j| info.layer(&j.layer).is_some());
        }

        let mut out = GImage::default();
        if let Some(Some(first)) = inputs.first() {
            for l in &info.layers {
                if !jobs.iter().any(|j| j.layer == l.name)
                    && let Some(g) = images[*first].layers.get(&l.name)
                {
                    out.layers.insert(l.name.clone(), Arc::clone(g));
                }
            }
        }
        if jobs.is_empty() {
            return Ok(out);
        }

        let source = r.kernel.source(&ctx, &infos)?;
        let shared = plan.shared(step);
        let mut reads: Vec<&str> = r.kernel.reads().to_vec();
        let passes = r.passes;
        if passes > 1 {
            reads.push("pass");
        }
        if passes > 2 {
            reads.push("pass_before");
        }
        if shared {
            reads.push("shared_mask");
        }
        if reads.len() > MAX_READS {
            return Err(ctx.error(format!("reads {} images; a kernel reads {MAX_READS} at most", reads.len())));
        }
        let params = r.params.pack(ctx.params);
        let d = &self.gpu.device;
        let scope = d.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some(ctx.name) });
        let params_buf = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("params"),
            contents: &params,
            usage: wgpu::BufferUsages::UNIFORM,
        });
        // Each pass's tiles, the last pass's the node's: an earlier pass
        // fills the next one's, grown by how far the next reads around.
        let mut pass_tiles: Vec<Vec<TileId>> = vec![tiles.to_vec()];
        for pass in (0..passes - 1).rev() {
            let (dx, dy) = r.kernel.pass_reach(&ctx, pass)?;
            let next = &pass_tiles[0];
            let mut grown: Vec<TileId> = next.iter().flat_map(|t| t.rect().expand(dx, dy).tiles()).collect();
            grown.sort_by_key(|t| (t.ty, t.tx));
            grown.dedup();
            pass_tiles.insert(0, grown);
        }
        let most = self.gpu.device.limits().max_texture_array_layers as usize;
        if let Some(t) = pass_tiles.iter().find(|t| t.len() > most) {
            return Err(ctx.error(format!("needs {} tiles at once, more than this GPU holds in one array", t.len())));
        }
        let tiles_bufs: Vec<wgpu::Buffer> = pass_tiles
            .iter()
            .map(|tiles| {
                let ids: Vec<u8> =
                    tiles.iter().flat_map(|t| [t.tx.to_le_bytes(), t.ty.to_le_bytes()]).flatten().collect();
                d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("out tiles"),
                    contents: &ids,
                    usage: wgpu::BufferUsages::STORAGE,
                })
            })
            .collect();

        for job in &jobs {
            // The pass before's output, which `read_pass` reads, and the one
            // before that's, which `read_pass_before` does.
            let mut before: Option<GLayer> = None;
            let mut earlier: Option<GLayer> = None;
            for pass in 0..passes {
                let last = pass + 1 == passes;
                let tiles = &pass_tiles[pass as usize];
                // An earlier pass keeps f32, so only the last rounds to half.
                let float = !last || info.layer(&job.layer).is_some_and(|l| l.precision == Precision::Float);
                let pipe = self.pipeline(r, &reads, shared, &source, float)?;
                let layer = self.new_layer(tiles, float, &job.layer);

                let mut table: Vec<i32> = Vec::new();
                let mut offsets = [0i32; MAX_READS];
                let mut views: Vec<wgpu::TextureView> = Vec::new();
                for (k, name) in reads.iter().enumerate() {
                    if passes > 1 && (*name == "pass" || *name == "pass_before") {
                        offsets[k] = table.len() as i32;
                        match if *name == "pass" { &before } else { &earlier } {
                            Some(b) => {
                                let window = b.tiles.iter().fold(Rect::EMPTY, |w, t| w.union(&t.rect()));
                                push_table(&mut table, &b.tiles, window, true);
                                views.push(b.view.clone());
                            }
                            None => {
                                push_table(&mut table, &[], Rect::EMPTY, false);
                                views.push(self.empty.clone());
                            }
                        }
                        continue;
                    }
                    let source: Option<(usize, String)> = if shared && *name == "shared_mask" {
                        plan.mask(step).map(|m| (m, "rgba".to_owned()))
                    } else {
                        job.reads.get(k).cloned().flatten().and_then(|read| match read.src {
                            Src::Input(i) => inputs.get(i).copied().flatten().map(|s| (s, read.layer)),
                        })
                    };
                    offsets[k] = table.len() as i32;
                    let found = source.as_ref().and_then(|(s, l)| images[*s].layers.get(l).map(|g| (*s, g)));
                    match found {
                        Some((s, g)) => {
                            push_table(&mut table, &g.tiles, plan.info(s).data_window, true);
                            views.push(g.view.clone());
                        }
                        None => {
                            push_table(&mut table, &[], Rect::EMPTY, source.is_some());
                            views.push(self.empty.clone());
                        }
                    }
                }

                let mut sys = vec![0u8; SYS_SIZE];
                let mut put = |at: usize, b: [u8; 4]| sys[at..at + 4].copy_from_slice(&b);
                if shared && last {
                    let changes = changes(&ctx, info, &job.layer)?;
                    put(8, u32::from(plan.mask(step).is_some()).to_le_bytes());
                    put(12, 1u32.to_le_bytes());
                    for (s, c) in changes.iter().enumerate() {
                        put(16 + s * 4, u32::from(*c).to_le_bytes());
                    }
                    let slot: u32 = match ctx.str("mask_channel")? {
                        "red" => 0,
                        "green" => 1,
                        "blue" => 2,
                        _ => 3,
                    };
                    put(32, slot.to_le_bytes());
                    put(36, u32::from(ctx.bool("mask_invert")?).to_le_bytes());
                    put(40, ctx.f32("mix")?.to_le_bytes());
                }
                put(44, pass.to_le_bytes());
                for (k, o) in offsets.iter().enumerate() {
                    put(48 + k * 4, o.to_le_bytes());
                }
                for (k, v) in job.extra.iter().take(EXTRA).enumerate() {
                    for (c, x) in v.iter().enumerate() {
                        put(112 + k * 16 + c * 4, x.to_le_bytes());
                    }
                }
                if table.is_empty() {
                    table.push(0);
                }
                let table_bytes: Vec<u8> = table.iter().flat_map(|v| v.to_le_bytes()).collect();
                let table_buf = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("tile tables"),
                    contents: &table_bytes,
                    usage: wgpu::BufferUsages::STORAGE,
                });
                let mut entries = vec![
                    wgpu::BindGroupEntry { binding: 0, resource: params_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: table_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 3, resource: tiles_bufs[pass as usize].as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&layer.view) },
                ];
                for (k, v) in views.iter().enumerate() {
                    entries.push(wgpu::BindGroupEntry {
                        binding: 5 + k as u32,
                        resource: wgpu::BindingResource::TextureView(v),
                    });
                }
                let data: Vec<u8> = if job.data.is_empty() {
                    vec![0; 16]
                } else {
                    job.data.iter().flatten().flat_map(|x| x.to_le_bytes()).collect()
                };
                let data_buf = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("job data"),
                    contents: &data,
                    usage: wgpu::BufferUsages::STORAGE,
                });
                entries.push(wgpu::BindGroupEntry {
                    binding: 5 + views.len() as u32,
                    resource: data_buf.as_entire_binding(),
                });
                // A heavy pass goes a few tiles at a time, each its own submit.
                let work = r.kernel.taps(&ctx, pass).max(1.0) * f64::from(TILE_U * TILE_U);
                let at_once = ((SUBMIT_TAPS / work) as usize).clamp(1, tiles.len());
                for first in (0..tiles.len()).step_by(at_once) {
                    plan.check()?;
                    let count = at_once.min(tiles.len() - first);
                    sys[0..4].copy_from_slice(&(count as u32).to_le_bytes());
                    sys[4..8].copy_from_slice(&(first as u32).to_le_bytes());
                    let sys_buf = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("sys"),
                        contents: &sys,
                        usage: wgpu::BufferUsages::UNIFORM,
                    });
                    let mut entries = entries.clone();
                    entries.push(wgpu::BindGroupEntry { binding: 1, resource: sys_buf.as_entire_binding() });
                    let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some(ctx.name),
                        layout: &pipe.layout,
                        entries: &entries,
                    });
                    let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: Some(ctx.name),
                        timestamp_writes: None,
                    });
                    pass.set_pipeline(&pipe.pipeline);
                    pass.set_bind_group(0, &group, &[]);
                    if let Some(g) = &pipe.ocio {
                        pass.set_bind_group(1, g, &[]);
                    }
                    pass.dispatch_workgroups(TILE_U / 8, TILE_U / 8, count as u32);
                    drop(pass);
                    if count < tiles.len() {
                        let next = wgpu::CommandEncoderDescriptor { label: Some(ctx.name) };
                        let full = std::mem::replace(&mut enc, d.create_command_encoder(&next));
                        self.gpu.submit(full.finish());
                    }
                }
                if last {
                    out.layers.insert(job.layer.clone(), Arc::new(layer));
                } else {
                    earlier = before.replace(layer);
                }
            }
        }
        self.gpu.submit(enc.finish());
        if let Some(e) = pollster::block_on(scope.pop()) {
            return Err(ctx.error(format!("failed on the GPU: {e}")));
        }
        Ok(out)
    }

    /// Runs a step's CPU reference and uploads its tiles.
    fn run_cpu(&self, plan: &Plan<'_>, step: usize, tiles: &[TileId], images: &[GImage]) -> Result<GImage> {
        let ctx = plan.ctx(step);
        let info = plan.info(step);
        let inputs: Vec<Option<Input>> = plan
            .inputs(step)
            .iter()
            .map(|i| i.map(|i| self.cpu_of(plan, i, &images[i])).transpose())
            .collect::<Result<_>>()?;
        let mask = plan.mask(step).map(|m| self.cpu_of(plan, m, &images[m])).transpose()?;
        let op = plan.op(step);
        // Each tile rendered, and each of its layers as the texels to
        // upload, made on the same thread: converting to half on one
        // thread cost more than rendering (M6).
        let one = |id: TileId| -> Result<(Tile, Vec<Vec<u8>>)> {
            plan.check()?;
            let mut tile = op.render(&ctx, info, id, &inputs)?;
            if plan.shared(step) {
                tile = shared_controls(&ctx, info, id, tile, inputs.first().and_then(Option::as_ref), mask.as_ref())?;
            }
            if op.narrows() {
                tile.layers.retain(|name, _| info.layer(name).is_some());
            }
            let texels = info
                .layers
                .iter()
                .map(|l| texels(tile.layers.get(&l.name).map(AsRef::as_ref), l.precision == Precision::Float))
                .collect();
            Ok((tile, texels))
        };
        let threads = std::thread::available_parallelism().map_or(4, std::num::NonZero::get).min(tiles.len()).max(1);
        let chunk = tiles.len().div_ceil(threads);
        let made: Vec<(Tile, Vec<Vec<u8>>)> = std::thread::scope(|s| {
            let handles: Vec<_> = tiles
                .chunks(chunk)
                .map(|ids| s.spawn(|| ids.iter().map(|&id| one(id)).collect::<Result<Vec<_>>>()))
                .collect();
            let mut out = Vec::with_capacity(tiles.len());
            for h in handles {
                out.extend(h.join().map_err(|_| EngineError::new("a render thread panicked"))??);
            }
            Ok::<_, EngineError>(out)
        })?;

        let mut out = GImage::default();
        for (k, l) in info.layers.iter().enumerate() {
            let float = l.precision == Precision::Float;
            let layer = self.new_layer(tiles, float, &l.name);
            for (z, (_, texels)) in made.iter().enumerate() {
                self.upload(&layer, z as u32, &texels[k]);
            }
            out.layers.insert(l.name.clone(), Arc::new(layer));
        }
        let made: Vec<Tile> = made.into_iter().map(|(t, _)| t).collect();
        let cpu: HashMap<TileId, Arc<Tile>> = tiles.iter().copied().zip(made.into_iter().map(Arc::new)).collect();
        let _ = out.cpu.set(Input::new(info.clone(), cpu));
        Ok(out)
    }

    /// Step `step`'s output on the CPU, read back once.
    fn cpu_of(&self, plan: &Plan<'_>, step: usize, image: &GImage) -> Result<Input> {
        if let Some(i) = image.cpu.get() {
            return Ok(i.clone());
        }
        let tiles = self.download(plan, step, image)?;
        let input = Input::new(plan.info(step).clone(), tiles);
        Ok(image.cpu.get_or_init(|| input).clone())
    }

    /// Reads a step's tiles back from the GPU: those its region needs.
    fn download(&self, plan: &Plan<'_>, step: usize, image: &GImage) -> Result<HashMap<TileId, Arc<Tile>>> {
        let want: Vec<TileId> = plan.need(step).tiles();
        let mut tiles: HashMap<TileId, Tile> = want.iter().map(|t| (*t, Tile::default())).collect();
        let d = &self.gpu.device;
        let scope = d.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("read back") });
        let mut reads = Vec::new();
        for (name, layer) in &image.layers {
            let found: Vec<(TileId, u32)> = want.iter().filter_map(|t| layer.index.get(t).map(|z| (*t, *z))).collect();
            if found.is_empty() {
                continue;
            }
            let bpp = if layer.float { 16 } else { 8 };
            let tile_bytes = u64::from(TILE_U * TILE_U * bpp);
            let buf = d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("read back"),
                size: tile_bytes * found.len() as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            for (i, (_, z)) in found.iter().enumerate() {
                enc.copy_texture_to_buffer(
                    wgpu::TexelCopyTextureInfo {
                        texture: &layer.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d { x: 0, y: 0, z: *z },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyBufferInfo {
                        buffer: &buf,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: tile_bytes * i as u64,
                            bytes_per_row: Some(TILE_U * bpp),
                            rows_per_image: Some(TILE_U),
                        },
                    },
                    wgpu::Extent3d { width: TILE_U, height: TILE_U, depth_or_array_layers: 1 },
                );
            }
            reads.push((name.clone(), layer.float, found, buf, tile_bytes));
        }
        self.gpu.submit(enc.finish());
        for (_, _, _, buf, _) in &reads {
            buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        }
        d.poll(wgpu::PollType::wait_indefinitely()).map_err(gpu_error)?;
        if let Some(e) = pollster::block_on(scope.pop()) {
            return Err(gpu_error(e));
        }
        for (name, float, found, buf, tile_bytes) in reads {
            {
                let data = buf.slice(..).get_mapped_range().map_err(gpu_error)?;
                for (i, (id, _)) in found.iter().enumerate() {
                    let bytes = &data[(tile_bytes as usize) * i..(tile_bytes as usize) * (i + 1)];
                    let mut plane = Plane::zero();
                    if float {
                        for (p, c) in plane.px.iter_mut().zip(bytes.as_chunks::<16>().0) {
                            *p = std::array::from_fn(|k| {
                                f32::from_le_bytes([c[k * 4], c[k * 4 + 1], c[k * 4 + 2], c[k * 4 + 3]])
                            });
                        }
                    } else {
                        for (p, c) in plane.px.iter_mut().zip(bytes.as_chunks::<8>().0) {
                            *p = std::array::from_fn(|k| from_half(u16::from_le_bytes([c[k * 2], c[k * 2 + 1]])));
                        }
                    }
                    if let Some(t) = tiles.get_mut(id) {
                        t.layers.insert(name.clone(), Arc::new(plane));
                    }
                }
            }
            buf.unmap();
        }
        Ok(tiles.into_iter().map(|(k, v)| (k, Arc::new(v))).collect())
    }

    fn new_layer(&self, tiles: &[TileId], float: bool, name: &str) -> GLayer {
        let texture = self.gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(name),
            size: wgpu::Extent3d { width: TILE_U, height: TILE_U, depth_or_array_layers: tiles.len().max(1) as u32 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: if float { wgpu::TextureFormat::Rgba32Float } else { wgpu::TextureFormat::Rgba16Float },
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let index = tiles.iter().enumerate().map(|(z, t)| (*t, z as u32)).collect();
        GLayer { id: NEXT_LAYER.fetch_add(1, Ordering::Relaxed), view, texture, tiles: tiles.to_vec(), index, float }
    }

    /// Uploads one tile's texels, as [`texels`] makes them, to array layer `z`.
    fn upload(&self, layer: &GLayer, z: u32, bytes: &[u8]) {
        let bpp = if layer.float { 16 } else { 8 };
        self.gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &layer.texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 0, y: 0, z },
                aspect: wgpu::TextureAspect::All,
            },
            bytes,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(TILE_U * bpp), rows_per_image: Some(TILE_U) },
            wgpu::Extent3d { width: TILE_U, height: TILE_U, depth_or_array_layers: 1 },
        );
    }

    /// The pipeline for a kernel's WGSL, made once.
    fn pipeline(
        &self,
        r: &Registered,
        reads: &[&str],
        shared: bool,
        source: &Source,
        float: bool,
    ) -> Result<Arc<Pipeline>> {
        let format = if float { "rgba32float" } else { "rgba16float" };
        let mut text = prelude(&r.params, reads, format);
        text.push_str("\n// The kernel.\n");
        text.push_str(&source.body);
        text.push_str(&entry(shared, !float));
        if let Some(o) = &source.ocio {
            text.push_str("\n// The OCIO transform, bind group 1.\n");
            text.push_str(&o.text);
        }
        let mut h = DefaultHasher::new();
        text.hash(&mut h);
        if let Some(o) = &source.ocio {
            o.uniforms.hash(&mut h);
            for l in &o.luts {
                l.bytes.hash(&mut h);
            }
        }
        let key = h.finish();
        if let Some(p) = self.pipelines.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&key) {
            return Ok(Arc::clone(p));
        }

        let d = &self.gpu.device;
        let scope = d.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kernel"),
            source: wgpu::ShaderSource::Wgsl(text.clone().into()),
        });
        let storage_format = if float { wgpu::TextureFormat::Rgba32Float } else { wgpu::TextureFormat::Rgba16Float };
        let mut entries = vec![
            uniform_entry(0),
            uniform_entry(1),
            storage_entry(2),
            storage_entry(3),
            wgpu::BindGroupLayoutEntry {
                binding: 4,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format: storage_format,
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                },
                count: None,
            },
        ];
        for k in 0..reads.len() {
            entries.push(texture_entry(5 + k as u32, wgpu::TextureViewDimension::D2Array));
        }
        entries.push(storage_entry(5 + reads.len() as u32));
        let layout =
            d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("kernel"), entries: &entries });

        let mut ocio = None;
        let mut ocio_layout = None;
        if let Some(o) = &source.ocio {
            let (l, g) = self.ocio_group(o);
            ocio_layout = Some(l);
            ocio = Some(g);
        }
        let layouts: Vec<Option<&wgpu::BindGroupLayout>> =
            std::iter::once(Some(&layout)).chain(ocio_layout.as_ref().map(Some)).collect();
        let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("kernel"),
            layout: Some(&d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &layouts,
                immediate_size: 0,
            })),
            module: &module,
            entry_point: Some("main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        if let Some(e) = pollster::block_on(scope.pop()) {
            let info = pollster::block_on(module.get_compilation_info());
            let messages: Vec<String> = info.messages.iter().map(|m| m.message.clone()).collect();
            return Err(EngineError::new(format!(
                "a kernel didn't compile: {e}{}{}",
                if messages.is_empty() { "" } else { "\n" },
                messages.join("\n")
            )));
        }
        let p = Arc::new(Pipeline { pipeline, layout, ocio });
        self.pipelines.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(key, Arc::clone(&p));
        Ok(p)
    }

    /// An OCIO transform's uniforms and LUTs, as bind group 1.
    pub(crate) fn ocio_group(&self, o: &protostar_color::Wgsl) -> (wgpu::BindGroupLayout, wgpu::BindGroup) {
        let d = &self.gpu.device;
        let mut entries = Vec::new();
        let mut buffers = Vec::new();
        let mut views = Vec::new();
        if let Some(b) = o.uniform_binding {
            entries.push(uniform_entry(b));
            let contents = if o.uniforms.is_empty() { vec![0u8; 16] } else { o.uniforms.clone() };
            buffers.push((
                b,
                d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("ocio uniforms"),
                    contents: &contents,
                    usage: wgpu::BufferUsages::UNIFORM,
                }),
            ));
        }
        for l in &o.luts {
            let (dim, vdim) = match l.dimensions {
                1 => (wgpu::TextureDimension::D1, wgpu::TextureViewDimension::D1),
                2 => (wgpu::TextureDimension::D2, wgpu::TextureViewDimension::D2),
                _ => (wgpu::TextureDimension::D3, wgpu::TextureViewDimension::D3),
            };
            let tex = d.create_texture_with_data(
                &self.gpu.queue,
                &wgpu::TextureDescriptor {
                    label: Some("ocio lut"),
                    size: wgpu::Extent3d { width: l.size[0], height: l.size[1], depth_or_array_layers: l.size[2] },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: dim,
                    format: if l.rgba { wgpu::TextureFormat::Rgba32Float } else { wgpu::TextureFormat::R32Float },
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                },
                wgpu::util::TextureDataOrder::LayerMajor,
                &l.bytes,
            );
            entries.push(texture_entry(l.binding, vdim));
            views.push((l.binding, tex.create_view(&wgpu::TextureViewDescriptor::default())));
        }
        let layout =
            d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("ocio"), entries: &entries });
        let mut res: Vec<wgpu::BindGroupEntry<'_>> = buffers
            .iter()
            .map(|(b, buf)| wgpu::BindGroupEntry { binding: *b, resource: buf.as_entire_binding() })
            .collect();
        res.extend(
            views
                .iter()
                .map(|(b, v)| wgpu::BindGroupEntry { binding: *b, resource: wgpu::BindingResource::TextureView(v) }),
        );
        let group =
            d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("ocio"), layout: &layout, entries: &res });
        (layout, group)
    }
}

/// A tile's plane as `rgba32float` texels, or `rgba16float` rounded as the
/// GPU rounds; a missing plane is zero.
fn texels(plane: Option<&Plane>, float: bool) -> Vec<u8> {
    let n = (TILE_U * TILE_U) as usize;
    let Some(plane) = plane else {
        return vec![0; n * if float { 16 } else { 8 }];
    };
    if float {
        plane.px.iter().flatten().flat_map(|v| v.to_le_bytes()).collect()
    } else {
        let mut out = Vec::with_capacity(n * 8);
        for v in plane.px.iter().flatten() {
            out.extend_from_slice(&to_half(*v).to_le_bytes());
        }
        out
    }
}

/// Which slots of `layer` the effect changes, from the shared `channels`.
fn changes(ctx: &protostar_engine::Ctx<'_>, info: &ImageInfo, layer: &str) -> Result<[bool; 4]> {
    let alpha = info.layer(layer).and_then(|l| l.slot("a"));
    let channels = ctx.str("channels")?;
    Ok(std::array::from_fn(|s| match channels {
        "colour_alpha" => true,
        "alpha" => alpha == Some(s),
        _ => alpha != Some(s),
    }))
}

/// A read's tile table: grid origin and size, data window, connected, then
/// each tile's array layer or −1.
pub(crate) fn push_table(table: &mut Vec<i32>, tiles: &[TileId], window: Rect, connected: bool) {
    let start = table.len();
    table.extend(std::iter::repeat_n(0, TABLE_HEADER));
    table[start + 8] = i32::from(connected);
    if tiles.is_empty() {
        return;
    }
    let (tx0, ty0) = (tiles.iter().map(|t| t.tx).min().unwrap_or(0), tiles.iter().map(|t| t.ty).min().unwrap_or(0));
    let (tx1, ty1) = (tiles.iter().map(|t| t.tx).max().unwrap_or(0), tiles.iter().map(|t| t.ty).max().unwrap_or(0));
    let (tw, th) = (tx1 - tx0 + 1, ty1 - ty0 + 1);
    table[start..start + 8].copy_from_slice(&[tx0, ty0, tw, th, window.x0, window.y0, window.x1, window.y1]);
    let base = table.len();
    table.extend(std::iter::repeat_n(-1, (tw * th) as usize));
    for (z, t) in tiles.iter().enumerate() {
        table[base + ((t.ty - ty0) * tw + (t.tx - tx0)) as usize] = z as i32;
    }
}

pub(crate) fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

pub(crate) fn storage_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

pub(crate) fn texture_entry(binding: u32, dim: wgpu::TextureViewDimension) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: dim,
            multisampled: false,
        },
        count: None,
    }
}
