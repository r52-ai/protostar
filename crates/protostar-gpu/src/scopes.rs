// SPDX-License-Identifier: MIT OR Apache-2.0
//! Bounded, nonblocking sampling from the exact textures used by Viewer A.
//! No graph request and no blocking wait for the GPU.
use crate::exec::{gpu_error, push_table, storage_entry, texture_entry, uniform_entry};
use crate::{GpuExecutor, GpuImage, ViewerImage, Viewport};
use protostar_engine::{EngineError, Rect, Result};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use wgpu::util::DeviceExt;

const SHADER: &str = "
struct Input {
    origin:vec2<f32>, scale:f32, display:u32,
    start:vec2<u32>, extent:vec2<u32>, size:vec2<u32>,
}
@group(0) @binding(0) var<uniform> v: Input;
@group(0) @binding(1) var<storage,read> tables: array<i32>;
@group(0) @binding(2) var img: texture_2d_array<f32>;
@group(0) @binding(3) var target_image: texture_2d<f32>;
@group(0) @binding(4) var<storage,read_write> samples:array<vec4<f32>>;
@compute @workgroup_size(8,8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>){
    if any(gid.xy>=v.size){return;}
    let screen=v.start+((2u*gid.xy+vec2<u32>(1u))*v.extent)/(2u*v.size);
    let out_index=gid.y*v.size.x+gid.x;
    if v.display!=0u {
        samples[out_index]=textureLoad(target_image,vec2<i32>(screen),0);
        return;
    }
    let p=vec2<i32>(floor(v.origin+(vec2<f32>(screen)+vec2<f32>(0.5))*v.scale));
    let l=tile_layer(p);
    var c=vec4<f32>(0.);
    if l>=0 {c=textureLoad(img,p & vec2<i32>(255),l,0);}
    samples[out_index]=c;
}
";

#[derive(Debug)]
pub struct ScopeSampler {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
}

#[derive(Debug)]
pub struct ScopeGrid {
    pub width: usize,
    pub rgb: Vec<[f32; 3]>,
}

#[derive(Debug)]
pub struct ScopeRead {
    buffer: wgpu::Buffer,
    width: usize,
    done: Receiver<std::result::Result<(), wgpu::BufferAsyncError>>,
}

impl ScopeRead {
    /// Poll once per repaint. Drop the read after receiving its grid.
    pub fn poll(&self, exec: &GpuExecutor) -> Result<Option<ScopeGrid>> {
        exec.gpu().device.poll(wgpu::PollType::Poll).map_err(gpu_error)?;
        match self.done.try_recv() {
            Err(TryRecvError::Empty) => return Ok(None),
            Err(e) => return Err(gpu_error(e)),
            Ok(r) => r.map_err(gpu_error)?,
        }
        let data = self.buffer.slice(..).get_mapped_range().map_err(gpu_error)?;
        let rgb = data
            .as_chunks::<16>()
            .0
            .iter()
            .map(|bytes| {
                let words = bytes.as_chunks::<4>().0;
                std::array::from_fn(|k| f32::from_le_bytes(words[k]))
            })
            .collect();
        drop(data);
        self.buffer.unmap();
        Ok(Some(ScopeGrid { width: self.width, rgb }))
    }
}

impl ScopeSampler {
    pub fn new(exec: &GpuExecutor) -> Result<Self> {
        let d = &exec.gpu().device;
        let scope = d.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scope grid"),
            source: wgpu::ShaderSource::Wgsl([SHADER, crate::viewer::TILE_LOOKUP].concat().into()),
        });
        let mut out = storage_entry(4);
        if let wgpu::BindingType::Buffer { ty, .. } = &mut out.ty {
            *ty = wgpu::BufferBindingType::Storage { read_only: false };
        }
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scope grid"),
            entries: &[
                uniform_entry(0),
                storage_entry(1),
                texture_entry(2, wgpu::TextureViewDimension::D2Array),
                texture_entry(3, wgpu::TextureViewDimension::D2),
                out,
            ],
        });
        let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("scope grid"),
            layout: Some(&d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            })),
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        if let Some(e) = pollster::block_on(scope.pop()) {
            return Err(gpu_error(e));
        }
        Ok(Self { pipeline, layout })
    }

    pub fn start(
        &self,
        exec: &GpuExecutor,
        img: &GpuImage,
        layer: &str,
        vp: &Viewport,
        target: &ViewerImage,
        display: bool,
    ) -> Result<ScopeRead> {
        let d = &exec.gpu().device;
        let [ox, oy] = vp.origin();
        let f = img.info.format;
        // Pixel centres within the format and viewport only. Ignore the
        // letterbox, overscan, display overlays and wipe handle.
        let span = |o: f32, n: u32, max: u32| {
            let at = |x: f32| ((x - o) * vp.zoom - 0.5).ceil().clamp(0., max as f32) as u32;
            (at(0.), at(n as f32) - at(0.))
        };
        let (x, w) = span(ox, f.width, target.width);
        let (y, h) = span(oy, f.height, target.height);
        if w == 0 || h == 0 {
            return Err(EngineError::new("Move the picture into view."));
        }
        let (nx, ny) = (w.min(384), h.min(216));
        let words =
            [ox.to_bits(), oy.to_bits(), (1. / vp.zoom).to_bits(), u32::from(display), x, y, w, h, nx, ny, 0, 0];
        let mut table = Vec::new();
        let source = if let Some(g) = img.layers.get(layer) {
            push_table(&mut table, &g.tiles, img.info.data_window, true);
            &g.view
        } else {
            push_table(&mut table, &[], Rect::EMPTY, false);
            exec.empty_view()
        };
        let uniforms = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("scope bounds"),
            contents: &words.into_iter().flat_map(u32::to_le_bytes).collect::<Vec<_>>(),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let tables = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("scope tiles"),
            contents: &table.into_iter().flat_map(i32::to_le_bytes).collect::<Vec<_>>(),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let size = u64::from(nx * ny) * 16;
        let make = |usage| {
            d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("scope samples"),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let out = make(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
        let buffer = make(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scope grid"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: tables.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(source) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&target.view) },
                wgpu::BindGroupEntry { binding: 4, resource: out.as_entire_binding() },
            ],
        });
        let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("scope grid") });
        {
            let mut cp = enc
                .begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("scope grid"), timestamp_writes: None });
            cp.set_pipeline(&self.pipeline);
            cp.set_bind_group(0, &group, &[]);
            cp.dispatch_workgroups(nx.div_ceil(8), ny.div_ceil(8), 1);
        }
        enc.copy_buffer_to_buffer(&out, 0, &buffer, 0, size);
        exec.gpu().submit(enc.finish());
        let (tx, done) = mpsc::channel();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        Ok(ScopeRead { buffer, width: nx as usize, done })
    }
}
