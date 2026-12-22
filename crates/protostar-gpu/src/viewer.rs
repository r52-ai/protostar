// SPDX-License-Identifier: MIT OR Apache-2.0
//! The viewer pass (ADR 0010): a node's output, left on the GPU by
//! [`GpuExecutor::render_on_gpu`], drawn into a viewer-sized image through
//! exposure, the OCIO display and view, and gamma, in one dispatch. The
//! tiles never come back to the CPU.
//!
//! A [`Viewport`] says which part of the image the viewer shows: its size
//! in screen pixels, its zoom and the image point at its centre.
//! [`Viewport::region`] is the region of interest to ask the engine for
//! (ADR 0008), so a viewer zoomed in renders only what it shows. Each
//! screen pixel takes the image pixel under its centre (nearest), as at
//! any zoom. A viewer zoomed out can render at a proxy scale (ADR 0044):
//! [`Viewport::at`] gives the same view in proxy pixels.

use protostar_color::Transform;
use protostar_engine::{EngineError, Proxy, Rect, Result};
use wgpu::util::DeviceExt;

use crate::exec::{GpuExecutor, GpuImage, gpu_error, push_table, storage_entry, texture_entry, uniform_entry};

/// The part of an image a viewer shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    /// The viewer's size in screen pixels.
    pub width: u32,
    pub height: u32,
    /// Screen pixels per image pixel: 1 is 1:1, 0.5 shows twice as much.
    pub zoom: f32,
    /// The image point, in format pixels from the top left, at the
    /// viewer's centre.
    pub centre: [f32; 2],
}

impl Viewport {
    /// A viewer of `width` × `height` showing all of a `format_w` ×
    /// `format_h` format, as large as fits.
    #[must_use]
    pub fn fit(format_w: u32, format_h: u32, width: u32, height: u32) -> Self {
        let zoom = (width as f32 / format_w.max(1) as f32).min(height as f32 / format_h.max(1) as f32);
        Self { width, height, zoom, centre: [format_w as f32 / 2.0, format_h as f32 / 2.0] }
    }

    /// A viewer of `width` × `height` at `zoom`, centred on the format.
    #[must_use]
    pub fn centred(format_w: u32, format_h: u32, width: u32, height: u32, zoom: f32) -> Self {
        Self { width, height, zoom, centre: [format_w as f32 / 2.0, format_h as f32 / 2.0] }
    }

    /// The same view of an image rendered at `proxy` (ADR 0044): its
    /// region and its drawing in proxy pixels, the picture on screen the
    /// same.
    #[must_use]
    pub fn at(self, proxy: Proxy) -> Self {
        let k = proxy.factor() as f32;
        Self { zoom: self.zoom * k, centre: [self.centre[0] / k, self.centre[1] / k], ..self }
    }

    /// The image point at screen pixel (0, 0)'s top-left corner.
    pub(crate) fn origin(&self) -> [f32; 2] {
        let s = 1.0 / self.zoom;
        [self.centre[0] - self.width as f32 * s / 2.0, self.centre[1] - self.height as f32 * s / 2.0]
    }

    /// The image pixels the viewer shows: the region to ask the engine for.
    #[must_use]
    pub fn region(&self) -> Rect {
        let [ox, oy] = self.origin();
        let s = 1.0 / self.zoom;
        Rect {
            x0: ox.floor() as i32,
            y0: oy.floor() as i32,
            x1: (ox + self.width as f32 * s).ceil() as i32,
            y1: (oy + self.height as f32 * s).ceil() as i32,
        }
    }
}

/// The viewer's own settings, which change the picture but not the comp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// In stops, applied in scene linear before the view.
    pub exposure: f32,
    /// Applied to the display values after the view.
    pub gamma: f32,
    /// Which channels show: all of them, or one as grey.
    pub channels: Channels,
    /// The colour, in display values 0 to 1, of the viewer's surround:
    /// pixels outside both the format and the data window. `None` draws
    /// them black, as the image.
    pub surround: Option<[f32; 3]>,
    /// Keeps the image's alpha, premultiplied on the display values, with
    /// nothing outside the format: a picture to lay over a pattern. The
    /// surround isn't drawn then. A layer with no alpha channel is solid
    /// where it has pixels.
    pub alpha: bool,
}

impl Default for Look {
    fn default() -> Self {
        Self { exposure: 0.0, gamma: 1.0, channels: Channels::Rgb, surround: None, alpha: false }
    }
}

/// The viewer's channel keys (ui-design.md, Viewer): a single channel shows
/// as grey through the view, as in Nuke.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Channels {
    #[default]
    Rgb,
    Red,
    Green,
    Blue,
    Alpha,
    /// Luminance, with these weights for red, green and blue: the working
    /// space's.
    Luma([f32; 3]),
    /// Inspect a premultiplied cutout over unit white before the view transform.
    OverWhite,
}

impl Channels {
    fn code(self) -> u32 {
        match self {
            Channels::Rgb => 0,
            Channels::Red => 1,
            Channels::Green => 2,
            Channels::Blue => 3,
            Channels::Alpha => 4,
            Channels::Luma(_) => 5,
            Channels::OverWhite => 6,
        }
    }
}

/// A display and view made into the viewer pass's pipeline, once per
/// transform.
pub struct ViewPass {
    serial: u64,
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    ocio: Option<wgpu::BindGroup>,
}

impl ViewPass {
    /// A new pipeline (including an explicitly reloaded LUT) starts a new display sample.
    #[must_use]
    pub fn serial(&self) -> u64 {
        self.serial
    }
}

impl std::fmt::Debug for ViewPass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ViewPass").finish_non_exhaustive()
    }
}

/// The viewer's picture: an `rgba8unorm` texture of display values.
pub struct ViewerImage {
    pub width: u32,
    pub height: u32,
    pub texture: wgpu::Texture,
    pub(crate) view: wgpu::TextureView,
}

impl std::fmt::Debug for ViewerImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ViewerImage").field("width", &self.width).field("height", &self.height).finish()
    }
}

/// The uniforms' size: origin, scale, gain, gamma, size, channels, then
/// the luma weights, the surround and the format, a vec4 each.
const UNIFORMS: usize = 80;

const SHADER: &str = "
struct View {
    origin: vec2<f32>,
    scale: f32,
    gain: f32,
    inv_gamma: f32,
    width: u32,
    height: u32,
    channels: u32,
    luma: vec4<f32>,
    // rgb, and w 1 when the surround is drawn, 2 when alpha is kept,
    // 3 when it would be and there is none.
    surround: vec4<f32>,
    format: vec4<i32>,
}
@group(0) @binding(0) var<uniform> v: View;
@group(0) @binding(1) var<storage, read> tables: array<i32>;
@group(0) @binding(2) var img: texture_2d_array<f32>;
@group(0) @binding(3) var out_img: texture_storage_2d<rgba8unorm, write>;

";

pub(crate) const TILE_LOOKUP: &str = "
// The array layer holding pixel p, or -1 (as the kernel prelude's).
fn tile_layer(p: vec2<i32>) -> i32 {
    if (p.x < tables[4] || p.y < tables[5] || p.x >= tables[6] || p.y >= tables[7]) {
        return -1;
    }
    let t = (p >> vec2<u32>(8u)) - vec2<i32>(tables[0], tables[1]);
    if (t.x < 0 || t.y < 0 || t.x >= tables[2] || t.y >= tables[3]) {
        return -1;
    }
    return tables[9 + t.y * tables[2] + t.x];
}

";
const DRAW: &str = "
@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= v.width || gid.y >= v.height) {
        return;
    }
    let at = v.origin + (vec2<f32>(gid.xy) + vec2<f32>(0.5)) * v.scale;
    let p = vec2<i32>(floor(at));
    if (v.surround.w > 0.5) {
        let in_format = p.x >= v.format.x && p.y >= v.format.y && p.x < v.format.z && p.y < v.format.w;
        let in_data = p.x >= tables[4] && p.y >= tables[5] && p.x < tables[6] && p.y < tables[7];
        if (!in_format && !in_data) {
            let clear = select(1.0, 0.0, v.surround.w > 1.5);
            textureStore(out_img, vec2<i32>(gid.xy), vec4<f32>(v.surround.rgb, 1.0) * clear);
            return;
        }
    }
    let keep = v.surround.w > 1.5;
    var c = vec4<f32>(0.0, 0.0, 0.0, select(1.0, 0.0, keep));
    let l = tile_layer(p);
    if (l >= 0) {
        c = textureLoad(img, p & vec2<i32>(255), l, 0);
        if (v.surround.w > 2.5) {
            c.a = 1.0;
        }
    }
    switch v.channels {
        case 1u: { c = vec4<f32>(c.rrr, 1.0); }
        case 2u: { c = vec4<f32>(c.ggg, 1.0); }
        case 3u: { c = vec4<f32>(c.bbb, 1.0); }
        case 4u: { c = vec4<f32>(c.aaa, 1.0); }
        case 5u: { c = vec4<f32>(vec3<f32>(dot(c.rgb, v.luma.xyz)), 1.0); }
        case 6u: {
            let coverage = select(0.0, clamp(c.a, 0.0, 1.0), l >= 0);
            c = vec4<f32>(c.rgb + vec3<f32>(1.0 - coverage), 1.0);
        }
        default: {}
    }
    let alpha = select(1.0, clamp(c.a, 0.0, 1.0), keep);
    c = vec4<f32>(c.rgb * v.gain, 1.0);
    c = ocio_view(c);
    var rgb = clamp(c.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    if (v.inv_gamma != 1.0) {
        rgb = pow(rgb, vec3<f32>(v.inv_gamma));
    }
    textureStore(out_img, vec2<i32>(gid.xy), vec4<f32>(rgb, alpha));
}
";

impl GpuExecutor {
    /// The viewer pass for a display and view: `transform` from the image's
    /// colour space through them, as [`protostar_color::Colour::view`] gives.
    ///
    /// # Errors
    /// When the transform has no WGSL or the pass doesn't compile.
    pub fn view_pass(&self, transform: &Transform) -> Result<ViewPass> {
        let d = &self.gpu().device;
        let mut text = [SHADER, TILE_LOOKUP, DRAW].concat();
        let mut ocio = None;
        let mut ocio_layout = None;
        if transform.is_no_op() {
            text.push_str("\nfn ocio_view(c: vec4<f32>) -> vec4<f32> { return c; }\n");
        } else {
            let w = transform.wgsl("ocio_view", 1).map_err(|e| EngineError::new(format!("the view: {e}")))?;
            text.push_str("\n// The OCIO display and view, bind group 1.\n");
            text.push_str(&w.text);
            let (l, g) = self.ocio_group(&w);
            ocio_layout = Some(l);
            ocio = Some(g);
        }
        let scope = d.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viewer"),
            source: wgpu::ShaderSource::Wgsl(text.into()),
        });
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viewer"),
            entries: &[
                uniform_entry(0),
                storage_entry(1),
                texture_entry(2, wgpu::TextureViewDimension::D2Array),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });
        let layouts: Vec<Option<&wgpu::BindGroupLayout>> =
            std::iter::once(Some(&layout)).chain(ocio_layout.as_ref().map(Some)).collect();
        let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("viewer"),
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
            return Err(EngineError::new(format!("the viewer pass didn't compile: {e}")));
        }
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Ok(ViewPass { serial: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed), pipeline, layout, ocio })
    }

    /// A viewer image of `width` × `height` to draw into.
    #[must_use]
    pub fn viewer_image(&self, width: u32, height: u32) -> ViewerImage {
        let texture = self.gpu().device.create_texture(&wgpu::TextureDescriptor {
            label: Some("viewer"),
            size: wgpu::Extent3d { width: width.max(1), height: height.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        ViewerImage { width: width.max(1), height: height.max(1), texture, view }
    }

    /// Draws `layer` of `image` into `target` as `viewport` shows it,
    /// through `pass` and `look`. It is submitted, not waited for: see
    /// [`GpuExecutor::wait`].
    ///
    /// # Errors
    /// When the image has no such layer, or the GPU refuses.
    pub fn draw(
        &self,
        image: &GpuImage,
        layer: &str,
        pass: &ViewPass,
        look: Look,
        viewport: &Viewport,
        target: &ViewerImage,
    ) -> Result<()> {
        let d = &self.gpu().device;
        let (view, table) = match image.layers.get(layer) {
            Some(g) => {
                let mut table = Vec::new();
                push_table(&mut table, &g.tiles, image.info.data_window, true);
                (&g.view, table)
            }
            None if image.layers.is_empty() => {
                // Nothing rendered (an empty region): an empty array.
                let mut table = Vec::new();
                push_table(&mut table, &[], Rect::EMPTY, false);
                (self.empty_view(), table)
            }
            None => return Err(EngineError::new(format!("the viewer: the image has no {layer} layer"))),
        };
        let [ox, oy] = viewport.origin();
        let mut u = [0u8; UNIFORMS];
        let mut put = |at: usize, b: [u8; 4]| u[at..at + 4].copy_from_slice(&b);
        put(0, ox.to_le_bytes());
        put(4, oy.to_le_bytes());
        put(8, (1.0 / viewport.zoom).to_le_bytes());
        put(12, look.exposure.exp2().to_le_bytes());
        put(16, (1.0 / look.gamma.max(1e-3)).to_le_bytes());
        put(20, target.width.to_le_bytes());
        put(24, target.height.to_le_bytes());
        put(28, look.channels.code().to_le_bytes());
        if let Channels::Luma(w) = look.channels {
            for (i, x) in w.iter().enumerate() {
                put(32 + 4 * i, x.to_le_bytes());
            }
        }
        if let Some(rgb) = look.surround {
            for (i, x) in rgb.iter().enumerate() {
                put(48 + 4 * i, x.to_le_bytes());
            }
            put(60, 1f32.to_le_bytes());
        }
        if look.alpha {
            let has = image.info.layer(layer).is_none_or(|l| l.slot("a").is_some());
            put(60, if has { 2f32 } else { 3f32 }.to_le_bytes());
        }
        let f = image.info.format;
        put(72, (f.width as i32).to_le_bytes());
        put(76, (f.height as i32).to_le_bytes());
        let uniforms = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("viewer"),
            contents: &u,
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let table_bytes: Vec<u8> = table.iter().flat_map(|v| v.to_le_bytes()).collect();
        let tables = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("viewer tile table"),
            contents: &table_bytes,
            usage: wgpu::BufferUsages::STORAGE,
        });
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viewer"),
            layout: &pass.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: tables.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(view) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&target.view) },
            ],
        });
        let scope = d.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("viewer") });
        {
            let mut cp =
                enc.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("viewer"), timestamp_writes: None });
            cp.set_pipeline(&pass.pipeline);
            cp.set_bind_group(0, &group, &[]);
            if let Some(o) = &pass.ocio {
                cp.set_bind_group(1, o, &[]);
            }
            cp.dispatch_workgroups(target.width.div_ceil(8), target.height.div_ceil(8), 1);
        }
        self.gpu().submit(enc.finish());
        if let Some(e) = pollster::block_on(scope.pop()) {
            return Err(gpu_error(e));
        }
        Ok(())
    }

    /// Waits until the GPU has done everything submitted.
    ///
    /// # Errors
    /// When the device is lost.
    pub fn wait(&self) -> Result<()> {
        self.gpu().device.poll(wgpu::PollType::wait_indefinitely()).map(|_| ()).map_err(gpu_error)
    }

    /// Reads a viewer image back, rows from the top: for tests.
    ///
    /// # Errors
    /// When the GPU refuses.
    pub fn read_viewer(&self, image: &ViewerImage) -> Result<Vec<[u8; 4]>> {
        let d = &self.gpu().device;
        let row = (image.width * 4).div_ceil(256) * 256;
        let buf = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewer read back"),
            size: u64::from(row * image.height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("viewer read back") });
        enc.copy_texture_to_buffer(
            image.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(image.height),
                },
            },
            wgpu::Extent3d { width: image.width, height: image.height, depth_or_array_layers: 1 },
        );
        self.gpu().submit(enc.finish());
        buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        self.wait()?;
        let data = buf.slice(..).get_mapped_range().map_err(gpu_error)?;
        let mut out = Vec::with_capacity((image.width * image.height) as usize);
        for y in 0..image.height as usize {
            let line = &data[y * row as usize..y * row as usize + image.width as usize * 4];
            out.extend(line.as_chunks::<4>().0.iter().copied());
        }
        Ok(out)
    }
}
