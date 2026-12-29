// SPDX-License-Identifier: MIT OR Apache-2.0
//! The built-in nodes on the GPU: each node's `kernel.wgsl` and the glue
//! that tells the executor what it reads and writes. Read has no kernel (it
//! decodes files), so the executor runs its CPU reference and uploads the
//! tiles.

use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Result};
use protostar_gpu::{Gpu, GpuExecutor, Job, Kernel, Read, Source, shared_jobs};
use protostar_graph::Registry;

use crate::resample::{Filter, Warp};
use crate::{
    BUILTINS, blur, blur_node, colour_space, copy_matte, corner_pin, cryptomatte, defocus, despill, edge_blur, erode,
    glow, grain, invert_alpha, keyer, light_wrap, matte_op, merge, noise, premult, reformat, roto, saturation, shape,
    shuffle, transform,
};

/// The kernel for the built-in in `folder`, if it has one.
#[must_use]
pub fn kernel(folder: &str) -> Option<Arc<dyn Kernel>> {
    Some(match folder {
        "curves" => Arc::new(Curves),
        "hue-correct" => Arc::new(HueCorrect),
        "grade" => Arc::new(Grade),
        "multiply" => Arc::new(Multiply),
        "saturation" => Arc::new(Saturation),
        "blur" => Arc::new(Blur),
        "glow" => Arc::new(Glow),
        "defocus" => Arc::new(Defocus),
        "shuffle" => Arc::new(Shuffle),
        "cryptomatte" => Arc::new(Cryptomatte),
        "constant" => Arc::new(Generated(include_str!("../../../nodes/constant/kernel.wgsl"))),
        "ramp" => Arc::new(Generated(include_str!("../../../nodes/ramp/kernel.wgsl"))),
        "noise" => Arc::new(Noise),
        "shape" => Arc::new(Shape),
        "corner-pin" => Arc::new(CornerPin),
        "lens-distortion" => Arc::new(LensDistortion),
        "st-map" => Arc::new(STMap),
        "time-offset" | "frame-hold" | "tracker-2d" | "planar-tracker" => Arc::new(PassThrough),
        "copy-matte" => Arc::new(CopyMatte),
        "despill" => Arc::new(Despill),
        "erode" => Arc::new(Erode),
        "grain" => Arc::new(Grain),
        "edge-blur" => Arc::new(EdgeBlur),
        "invert-alpha" => Arc::new(InvertAlpha),
        "keyer" => Arc::new(Keyer),
        "colour-space" => Arc::new(ColourSpace),
        "premult" => Arc::new(Premult),
        "light-wrap" => Arc::new(LightWrap),
        "matte-op" => Arc::new(MatteOp),
        "merge" => Arc::new(Merge),
        "transform" => Arc::new(Transform),
        "reformat" => Arc::new(Reformat),
        "roto" => Arc::new(Roto),
        "write" => Arc::new(PassThrough),
        _ => return None,
    })
}

/// An executor on `gpu` with every built-in kernel registered.
///
/// # Panics
/// When a built-in's manifest doesn't read, which the tests rule out.
#[must_use]
pub fn executor(gpu: Gpu) -> GpuExecutor {
    let mut exec = GpuExecutor::new(gpu);
    register(&mut exec);
    exec
}

/// Registers every built-in kernel with `exec`.
///
/// # Panics
/// When a built-in's manifest doesn't read, which the tests rule out.
pub fn register(exec: &mut GpuExecutor) {
    let mut registry = Registry::new();
    for b in BUILTINS {
        if let Some(k) = kernel(b.folder) {
            let m = registry.register_toml(b.manifest).unwrap_or_else(|e| panic!("nodes/{}: {e}", b.folder));
            exec.register(&m, k);
        }
    }
}

struct HueCorrect;
impl Kernel for HueCorrect {
    fn reads(&self) -> &[&str] {
        &["in"]
    }
    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(include_str!("../../../nodes/hue-correct/kernel.wgsl")))
    }
    fn jobs(&self, ctx: &Ctx<'_>, _: &ImageInfo, _: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        let grade = crate::hue_correct::Grade::new(ctx)?;
        let mut jobs = shared_jobs(ctx)?;
        for job in &mut jobs {
            let [r, g, b] = grade.weights;
            job.extra.push([r, g, b, 0.]);
            for shape in &grade.shapes {
                job.extra.push([job.data.len() as f32, shape.len() as f32, 0., 0.]);
                job.data.extend(shape.iter().map(|&[x, y]| [x, y, 0., 0.]));
            }
        }
        Ok(jobs)
    }
}

struct Curves;

impl Kernel for Curves {
    fn reads(&self) -> &[&str] {
        &["in"]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(include_str!("../../../nodes/curves/kernel.wgsl")))
    }

    fn jobs(&self, ctx: &Ctx<'_>, _: &ImageInfo, _: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        let curves = crate::curves::transfers(ctx)?;
        let smooth = if ctx.str("interpolation")? == "smooth" { 1. } else { 0. };
        let tail = match ctx.str("outside")? {
            "hold" => 2.,
            "extend" => 1.,
            _ => 0.,
        };
        let mut jobs = shared_jobs(ctx)?;
        for job in &mut jobs {
            for c in &curves {
                job.extra.push([job.data.len() as f32, c.knots.len() as f32, smooth, tail]);
                job.data.extend_from_slice(&c.knots);
            }
        }
        Ok(jobs)
    }
}

struct Grade;

impl Kernel for Grade {
    fn reads(&self) -> &[&str] {
        &["in"]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(include_str!("../../../nodes/grade/kernel.wgsl")))
    }
}

/// Multiply: every setting is a parameter, so the kernel needs no more.
struct Multiply;

impl Kernel for Multiply {
    fn reads(&self) -> &[&str] {
        &["in"]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(include_str!("../../../nodes/multiply/kernel.wgsl")))
    }
}

/// Saturation: the luma weights worked out on the CPU.
struct Saturation;

impl Kernel for Saturation {
    fn reads(&self) -> &[&str] {
        &["in"]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(include_str!("../../../nodes/saturation/kernel.wgsl")))
    }

    fn jobs(&self, ctx: &Ctx<'_>, _: &ImageInfo, _: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        let w = saturation::weights(ctx, ctx.str("luma")?)?;
        let mut jobs = shared_jobs(ctx)?;
        for job in &mut jobs {
            job.extra = vec![[w[0], w[1], w[2], 0.0]];
        }
        Ok(jobs)
    }
}

/// Blur: two passes, across then down, the weights worked out on the CPU.
struct Blur;

impl Kernel for Blur {
    fn reads(&self) -> &[&str] {
        &["in"]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(include_str!("../../../nodes/blur/kernel.wgsl")))
    }

    fn jobs(&self, ctx: &Ctx<'_>, _: &ImageInfo, _: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        let k = blur_node::kernels(ctx)?;
        let (rx, ry) = blur_node::reach(&k);
        if (rx, ry) == (0, 0) {
            return Ok(Vec::new());
        }
        let mut jobs = shared_jobs(ctx)?;
        for job in &mut jobs {
            job.extra = vec![[rx as f32, ry as f32, k[0].len() as f32, 0.0]];
            job.data = k.iter().flatten().map(|w| [*w, 0.0, 0.0, 0.0]).collect();
        }
        Ok(jobs)
    }

    fn pass_reach(&self, ctx: &Ctx<'_>, _: u32) -> Result<(i32, i32)> {
        Ok((0, blur_node::reach(&blur_node::kernels(ctx)?).1))
    }

    fn taps(&self, ctx: &Ctx<'_>, pass: u32) -> f64 {
        let (rx, ry) = blur_node::kernels(ctx).map_or((0, 0), |k| blur_node::reach(&k));
        f64::from(2 * if pass == 0 { rx } else { ry } + 1)
    }
}

/// Glow: three passes, the small and the wide blur across and then both
/// down, each channel's weights worked out on the CPU.
struct Glow;

impl Kernel for Glow {
    fn reads(&self) -> &[&str] {
        &["in", "emitter"]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(include_str!("../../../nodes/glow/kernel.wgsl")))
    }

    fn jobs(&self, ctx: &Ctx<'_>, _: &ImageInfo, inputs: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        let p = glow::GlowParams::from_ctx(ctx)?;
        let (layer, from) = (ctx.str("layer")?, ctx.str("emitter_layer")?);
        let (source, emitter) = match inputs.get(1).copied().flatten() {
            Some(e) => (1, e),
            None => (0, inputs[0].ok_or_else(|| ctx.error("needs its in input connected"))?),
        };
        let lit = glow::lit(&p, emitter);
        let [[sa, sd], [wa, wd]] = &p.kernels;
        let parts = [sa, wa, sd, wd];
        let mut job = Job::new(layer, vec![Some(Read::input(0, layer)), Some(Read::input(source, from))]);
        job.data = parts.iter().flat_map(|k| k.iter().copied()).collect();
        let mut start = 0.0;
        let starts = parts.map(|k| {
            let s = start;
            start += k.len() as f32;
            s
        });
        let key = p.key.unwrap_or([0.0; 3]);
        let on = |b: bool| f32::from(u8::from(b));
        job.extra = vec![
            parts.map(|k| k.len() as f32 - 1.0),
            starts,
            [lit.x0 as f32, lit.y0 as f32, lit.x1 as f32, lit.y1 as f32],
            [key[0], key[1], key[2], on(p.key.is_some())],
            [p.threshold, p.knee, p.falloff, p.gain],
            [p.tint[0], p.tint[1], p.tint[2], p.tint_amount],
            [f32::from(p.view as u8), on(p.screen), 0.0, 0.0],
        ];
        Ok(vec![job])
    }

    fn pass_reach(&self, ctx: &Ctx<'_>, pass: u32) -> Result<(i32, i32)> {
        // Pass 2 reads both; pass 1 only follows pass 0.
        Ok(if pass == 1 { (0, glow::GlowParams::from_ctx(ctx)?.reach().1) } else { (0, 0) })
    }

    fn taps(&self, ctx: &Ctx<'_>, pass: u32) -> f64 {
        let Ok(p) = glow::GlowParams::from_ctx(ctx) else { return 1.0 };
        let n = |k: &[[f32; 4]]| (2 * k.len() - 1) as f64;
        let [[sa, sd], [wa, wd]] = &p.kernels;
        match pass {
            0 => n(sa),
            1 => n(wa),
            _ => n(sd) + n(wd),
        }
    }
}

/// Defocus: one pass that reads every pixel in reach.
struct Defocus;

impl Kernel for Defocus {
    fn reads(&self) -> &[&str] {
        &["in", "depth"]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(include_str!("../../../nodes/defocus/kernel.wgsl")))
    }

    fn jobs(&self, ctx: &Ctx<'_>, _: &ImageInfo, inputs: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        let p = defocus::DefocusParams::from_ctx(ctx)?;
        if p.reach() == 0 {
            return Ok(Vec::new());
        }
        let layer = ctx.str("layer")?;
        let (mut depth, mut slot) = (None, 0);
        if p.by_depth {
            let name = ctx.str("depth_layer")?;
            let (from, info) = match inputs.get(1).copied().flatten() {
                Some(d) => (1, d),
                None => (0, inputs[0].ok_or_else(|| ctx.error("needs its in input connected"))?),
            };
            slot = defocus::depth_slot(ctx, info, name)?;
            depth = Some(Read::input(from, name));
        }
        let mut job = Job::new(layer, vec![Some(Read::input(0, layer)), depth]);
        let kernel = defocus::Aperture::from_ctx(ctx)?.kernel(p);
        job.extra = vec![
            [kernel.taps.len() as f32, f32::from(u8::from(p.by_depth)), slot as f32, kernel.area],
            [p.size, p.focus, p.maximum, 0.0],
        ];
        job.data = kernel.taps.into_iter().map(|t| [t.dx as f32, t.dy as f32, t.d, t.weight]).collect();
        Ok(vec![job])
    }

    fn taps(&self, ctx: &Ctx<'_>, _: u32) -> f64 {
        let side = f64::from(2 * defocus::DefocusParams::from_ctx(ctx).map_or(0, |p| p.reach()) + 1);
        2.0 * side * side
    }
}

/// Shuffle: one layer, each channel from where the CPU's routes say.
struct Shuffle;

impl Kernel for Shuffle {
    fn reads(&self) -> &[&str] {
        &["in", "copy", "before"]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(include_str!("../../../nodes/shuffle/kernel.wgsl")))
    }

    fn jobs(&self, ctx: &Ctx<'_>, info: &ImageInfo, inputs: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        let to = ctx.str("to")?;
        let matte = ctx.output == "matte";
        if !matte && info.layer(to).is_none() {
            return Ok(Vec::new()); // not asked for
        }
        let input = inputs[0].ok_or_else(|| ctx.error("needs its in input connected"))?;
        let copy = inputs.get(1).copied().flatten();
        let r = shuffle::routes(ctx, input, copy)?;
        let reads = vec![
            input.layer(&r.from).map(|l| Read::input(0, &l.name)),
            copy.and_then(|c| c.layer(&r.copy)).map(|l| Read::input(1, &l.name)),
            input.layer(to).map(|_| Read::input(0, to)),
        ];
        let mut job = Job::new(if matte { "rgba" } else { to }, reads);
        job.extra = r
            .picks
            .iter()
            .map(|p| match p {
                shuffle::Pick::Keep => [0.0; 4],
                shuffle::Pick::In(s) => [1.0, *s as f32, 0.0, 0.0],
                shuffle::Pick::Copy(s) => [2.0, *s as f32, 0.0, 0.0],
                shuffle::Pick::Const(v) => [3.0, 0.0, *v, 0.0],
            })
            .collect();
        job.extra.push([f32::from(u8::from(matte)), 0.0, 0.0, 0.0]);
        Ok(vec![job])
    }
}

/// Cryptomatte: `rgba` from the colour and up to eight layers of pairs.
struct Cryptomatte;

/// The most layers of pairs, and the most IDs, the kernel looks through;
/// past either the CPU reference does.
const CRYPTO_MAX: (usize, usize) = (8, 512);

impl Kernel for Cryptomatte {
    fn reads(&self) -> &[&str] {
        &["in", "l0", "l1", "l2", "l3", "l4", "l5", "l6", "l7"]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(include_str!("../../../nodes/cryptomatte/kernel.wgsl")))
    }

    fn jobs(&self, ctx: &Ctx<'_>, info: &ImageInfo, inputs: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        if info.layer("rgba").is_none() {
            return Ok(Vec::new()); // not asked for
        }
        let input = inputs[0].ok_or_else(|| ctx.error("needs its in input connected"))?;
        let p = cryptomatte::Pick::from_ctx(ctx, input)?;
        let mut reads = vec![input.layer("rgba").map(|_| Read::input(0, "rgba"))];
        reads.extend((0..CRYPTO_MAX.0).map(|i| p.levels.get(i).map(|l| Read::input(0, l))));
        let alpha = input.layer("rgba").and_then(|l| l.slot("a")).map_or(-1.0, |s| s as f32);
        let matte = f32::from(u8::from(ctx.output == "matte"));
        let mut job = Job::new("rgba", reads);
        job.extra = vec![[p.ids.len() as f32, alpha, matte, p.levels.len() as f32]];
        job.data = p.ids.iter().map(|id| [f32::from_bits(*id), 0.0, 0.0, 0.0]).collect();
        Ok(vec![job])
    }

    fn taps(&self, ctx: &Ctx<'_>, _: u32) -> f64 {
        // Each ID asked for is looked for in each pair.
        ctx.str("names").map_or(1.0, |n| 16.0 * n.split(',').count() as f64)
    }

    fn on_gpu(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> bool {
        let pick = inputs[0].and_then(|i| cryptomatte::Pick::from_ctx(ctx, i).ok());
        pick.is_some_and(|p| p.levels.len() <= CRYPTO_MAX.0 && p.ids.len() <= CRYPTO_MAX.1)
    }
}

/// A node that makes `rgba` from its parameters alone.
struct Generated(&'static str);

impl Kernel for Generated {
    fn reads(&self) -> &[&str] {
        &[]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(self.0))
    }

    fn jobs(&self, _: &Ctx<'_>, _: &ImageInfo, _: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        Ok(vec![Job::new("rgba", Vec::new())])
    }
}

/// Shape: its place and size worked out on the CPU.
struct Shape;

impl Kernel for Shape {
    fn reads(&self) -> &[&str] {
        &[]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(include_str!("../../../nodes/shape/kernel.wgsl")))
    }

    fn jobs(&self, ctx: &Ctx<'_>, _: &ImageInfo, _: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        let mut job = Job::new("rgba", Vec::new());
        job.extra = shape::ShapeParams::from_ctx(ctx)?.packed();
        Ok(vec![job])
    }
}

/// Both geometry nodes share one reconstruction filter implementation.
const MAP_FILTER: &str = include_str!("../../../nodes/st-map/sample.wgsl");
struct LensDistortion;
impl Kernel for LensDistortion {
    fn reads(&self) -> &[&str] {
        &["in"]
    }
    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(&format!("{MAP_FILTER}\n{}", include_str!("../../../nodes/lens-distortion/kernel.wgsl"))))
    }
    fn jobs(&self, ctx: &Ctx<'_>, info: &ImageInfo, inputs: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        let src = inputs[0].ok_or_else(|| ctx.error("Connect an image to define the lens format."))?;
        let lens = crate::lens_distortion::Lens::new(ctx, src)?;
        let image = ctx.str("output")? == "image";
        let w = src.data_window;
        Ok(info
            .layers
            .iter()
            .map(|l| {
                let mut job = Job::new(&l.name, vec![image.then(|| Read::input(0, &l.name))]);
                job.extra = vec![
                    [lens.center[0], lens.center[1], lens.unit[0], lens.unit[1]].map(|v| v as f32),
                    [info.format.width as f32, info.format.height as f32, lens.limit as f32, 0.],
                    [w.x0, w.y0, w.x1, w.y1].map(|v| v as f32),
                ];
                job
            })
            .collect())
    }
    fn taps(&self, ctx: &Ctx<'_>, _: u32) -> f64 {
        if matches!(ctx.str("output"), Ok("image")) { map_taps(ctx) } else { 1. }
    }
}

fn map_taps(ctx: &Ctx<'_>) -> f64 {
    crate::st_map::sample::Filter::from_ctx(ctx).map_or(4., crate::st_map::sample::Filter::taps)
}

struct STMap;
impl Kernel for STMap {
    fn reads(&self) -> &[&str] {
        &["in", "map"]
    }
    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(&format!("{MAP_FILTER}\n{}", include_str!("../../../nodes/st-map/kernel.wgsl"))))
    }
    fn jobs(&self, ctx: &Ctx<'_>, info: &ImageInfo, inputs: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        let src = inputs[0].ok_or_else(|| ctx.error("Connect Source."))?;
        let map = inputs[1].ok_or_else(|| ctx.error("Connect Map."))?;
        let uv = crate::st_map::Mapping::new(ctx, src, map)?;
        Ok(info
            .layers
            .iter()
            .map(|l| {
                let mut job = Job::new(&l.name, vec![Some(Read::input(0, &l.name)), Some(Read::input(1, uv.layer))]);
                job.extra = vec![
                    [uv.slots[0] as f32, uv.slots[1] as f32, uv.alpha.map_or(-1., |v| v as f32), 0.],
                    [uv.scale[0], uv.scale[1], uv.bias[0], uv.bias[1]],
                ];
                job
            })
            .collect())
    }
    fn taps(&self, ctx: &Ctx<'_>, _: u32) -> f64 {
        1. + map_taps(ctx)
    }
}

/// CornerPin: the map worked out on the CPU, every layer alike.
struct CornerPin;

impl Kernel for CornerPin {
    fn reads(&self) -> &[&str] {
        &["in"]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(include_str!("../../../nodes/corner-pin/kernel.wgsl")))
    }

    fn jobs(&self, ctx: &Ctx<'_>, info: &ImageInfo, inputs: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        let input = inputs[0].ok_or_else(|| ctx.error("needs its in input connected"))?;
        let Some(pin) = corner_pin::Pin::from_ctx(ctx, input)? else { return Ok(Vec::new()) };
        let job = |l: &protostar_engine::LayerInfo| {
            let mut job = Job::new(&l.name, vec![Some(Read::input(0, &l.name))]);
            job.extra = pin.packed(pin.solid && l.name == "rgba");
            job
        };
        Ok(info.layers.iter().map(job).collect())
    }

    fn taps(&self, ctx: &Ctx<'_>, _: u32) -> f64 {
        let info = ImageInfo::empty(*ctx.format, ctx.working);
        let n = corner_pin::Pin::from_ctx(ctx, &info).ok().flatten().map_or(1, |p| p.n);
        f64::from(4 * n * n)
    }
}

/// Perlin noise in WGSL, for the kernels of Grain and Noise.
const NOISE: &str = include_str!("../../../nodes/grain/noise.wgsl");

/// Noise: each octave's place and strength worked out on the CPU.
struct Noise;

impl Kernel for Noise {
    fn reads(&self) -> &[&str] {
        &[]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(&[NOISE, include_str!("../../../nodes/noise/kernel.wgsl")].concat()))
    }

    fn jobs(&self, ctx: &Ctx<'_>, _: &ImageInfo, _: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        let p = noise::NoiseParams::from_ctx(ctx)?;
        let mut job = Job::new("rgba", Vec::new());
        job.extra = vec![[p.octaves.len() as f32, f32::from(u8::from(p.turbulence)), p.contrast, 0.0]];
        for o in &p.octaves {
            job.data.push([o.origin[0], o.origin[1], o.origin[2], o.frequency]);
            job.data.push([o.strength, 0.0, 0.0, 0.0]);
        }
        Ok(vec![job])
    }
}

/// Despill: the shared controls' layer, with the screen and the working
/// space's luma weights worked out on the CPU.
struct Despill;

impl Kernel for Despill {
    fn reads(&self) -> &[&str] {
        &["in"]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(include_str!("../../../nodes/despill/kernel.wgsl")))
    }

    fn jobs(&self, ctx: &Ctx<'_>, _: &ImageInfo, _: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        let p = despill::DespillParams::from_ctx(ctx)?;
        let mut jobs = shared_jobs(ctx)?;
        for job in &mut jobs {
            job.extra = vec![[f32::from(u8::from(p.green)), 0.0, 0.0, 0.0], [p.luma[0], p.luma[1], p.luma[2], 0.0]];
        }
        Ok(jobs)
    }
}

/// CopyMatte: `rgba` from the image's `rgba` and the matte's; every other
/// layer passes through.
struct CopyMatte;

impl Kernel for CopyMatte {
    fn reads(&self) -> &[&str] {
        &["in", "matte"]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(include_str!("../../../nodes/copy-matte/kernel.wgsl")))
    }

    fn jobs(&self, ctx: &Ctx<'_>, info: &ImageInfo, inputs: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        let matte = inputs.get(1).copied().flatten().ok_or_else(|| ctx.error("needs its matte input connected"))?;
        let ms = copy_matte::matte_slot(ctx, matte)?;
        let alpha = info.layer("rgba").and_then(|l| l.slot("a")).ok_or_else(|| ctx.error("has no rgba.a"))?;
        let mut job = Job::new("rgba", vec![Some(Read::input(0, "rgba")), Some(Read::input(1, "rgba"))]);
        job.extra = vec![[alpha as f32, ms as f32, 0.0, 0.0]];
        Ok(vec![job])
    }
}

/// InvertAlpha: one `rgba` layer from the input's alpha, wherever its
/// `rgba` keeps it.
struct InvertAlpha;

impl Kernel for InvertAlpha {
    fn reads(&self) -> &[&str] {
        &["in"]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(include_str!("../../../nodes/invert-alpha/kernel.wgsl")))
    }

    fn jobs(&self, ctx: &Ctx<'_>, _: &ImageInfo, inputs: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        let input = inputs[0].ok_or_else(|| ctx.error("needs its in input connected"))?;
        let mut job = Job::new("rgba", vec![Some(Read::input(0, "rgba"))]);
        job.extra = vec![[invert_alpha::alpha_slot(ctx, input)? as f32, 0.0, 0.0, 0.0]];
        Ok(vec![job])
    }
}

/// Erode: every layer from the same layer of `in`, the window worked out
/// on the CPU. A size of 0 changes nothing, so no job runs and every layer
/// passes through.
struct Erode;

impl Kernel for Erode {
    fn reads(&self) -> &[&str] {
        &["in"]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(include_str!("../../../nodes/erode/kernel.wgsl")))
    }

    fn jobs(&self, ctx: &Ctx<'_>, info: &ImageInfo, _: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        let size = ctx.f32("size")?;
        if size == 0.0 {
            return Ok(Vec::new());
        }
        let (n, f, r) = erode::reach(size);
        let extra = [n as f32, f, r as f32, f32::from(u8::from(size > 0.0))];
        Ok(info
            .layers
            .iter()
            .map(|l| {
                let mut job = Job::new(&l.name, vec![Some(Read::input(0, &l.name))]);
                job.extra = vec![extra];
                job
            })
            .collect())
    }
}

/// EdgeBlur: two passes, across then down (`passes = 2`), so any size
/// costs `2 (2r + 1)` reads a pixel. `sys.extra[0]` holds the reaches and
/// what scales the weights, worked out as the CPU does.
struct EdgeBlur;

impl Kernel for EdgeBlur {
    fn reads(&self) -> &[&str] {
        &["in"]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(include_str!("../../../nodes/edge-blur/kernel.wgsl")))
    }

    fn jobs(&self, ctx: &Ctx<'_>, info: &ImageInfo, _: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        let p = edge_blur::EdgeBlurParams::from_ctx(ctx)?;
        if !p.blurs() {
            return Ok(Vec::new());
        }
        let size = ctx.numbers("size")?;
        let filter = blur::Filter::parse(ctx.str("filter")?).ok_or_else(|| ctx.error("has an unknown filter"))?;
        let total = |i: usize| blur::raw_weights(filter, size.get(i).copied().unwrap_or(0.0) as f32).1;
        let (rx, ry) = p.reach();
        let extra = vec![
            [rx as f32, ry as f32, (1.0 / total(0)) as f32, (1.0 / total(1)) as f32],
            [1.0 / p.edge_width.max(1e-3), 0.0, 0.0, 0.0],
        ];
        Ok(info
            .layers
            .iter()
            .map(|l| {
                let mut job = Job::new(&l.name, vec![Some(Read::input(0, &l.name))]);
                job.extra.clone_from(&extra);
                job
            })
            .collect())
    }

    fn pass_reach(&self, ctx: &Ctx<'_>, _: u32) -> Result<(i32, i32)> {
        Ok((0, edge_blur::EdgeBlurParams::from_ctx(ctx)?.reach().1))
    }
}

/// The Keyer: `rgba` from the plate's and the clean plate's `rgba`, its
/// keyed colour and matte for `out`, the matte alone for `matte`.
struct Keyer;

impl Kernel for Keyer {
    fn reads(&self) -> &[&str] {
        &["in", "clean_plate"]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(include_str!("../../../nodes/keyer/kernel.wgsl")))
    }

    fn jobs(&self, ctx: &Ctx<'_>, _: &ImageInfo, inputs: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        let p = keyer::KeyerParams::from_ctx(ctx)?;
        let clean = inputs.get(1).copied().flatten().map(|_| Read::input(1, "rgba"));
        let mut job = Job::new("rgba", vec![Some(Read::input(0, "rgba")), clean]);
        job.extra = vec![[f32::from(u8::from(ctx.output == "matte")), f32::from(u8::from(p.green)), 0.0, 0.0]];
        Ok(vec![job])
    }
}

struct ColourSpace;

impl ColourSpace {
    fn transform(ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<Arc<protostar_color::Transform>> {
        let input = inputs[0].ok_or_else(|| ctx.error("needs its in input connected"))?;
        let (from, to) = colour_space::ColourSpace::spaces(ctx, &input.colour_space)?;
        Ok(ctx.colour.convert(&from, &to)?)
    }
}

impl Kernel for ColourSpace {
    fn reads(&self) -> &[&str] {
        &["in"]
    }

    fn source(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<Source> {
        let t = Self::transform(ctx, inputs)?;
        Ok(Source {
            body: include_str!("../../../nodes/colour-space/kernel.wgsl").to_owned(),
            ocio: Some(t.wgsl("ocio_convert", 1)?),
        })
    }

    fn jobs(&self, ctx: &Ctx<'_>, _: &ImageInfo, inputs: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        if Self::transform(ctx, inputs)?.is_no_op() {
            return Ok(Vec::new());
        }
        shared_jobs(ctx)
    }
}

/// Grain: the shared controls' layer, each channel's settings worked out
/// on the CPU as the reference does, the noise made on the GPU.
struct Grain;

impl Kernel for Grain {
    fn reads(&self) -> &[&str] {
        &["in", "alpha"]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(&[NOISE, include_str!("../../../nodes/grain/kernel.wgsl")].concat()))
    }

    fn jobs(&self, ctx: &Ctx<'_>, info: &ImageInfo, _: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        let layer = ctx.str("layer")?;
        let p = grain::GrainParams::from_ctx(ctx)?;
        let alpha = if p.through_alpha {
            Some(premult::alpha_source(info, layer).ok_or_else(|| ctx.error(format!("has no alpha for {layer}")))?)
        } else {
            None
        };
        let mut job = Job::new(layer, vec![Some(Read::input(0, layer)), alpha.map(|(l, _)| Read::input(0, l))]);
        let take = grain::grained(info, layer);
        let on = |b: bool| f32::from(u8::from(b));
        job.extra = vec![
            [p.amount, alpha.map_or(0.0, |(_, s)| s as f32), on(p.through_alpha), 0.0],
            std::array::from_fn(|s| on(take[s])),
        ];
        for c in &p.channels {
            job.extra.push([c.size, c.cos, c.sin, c.octaves as f32]);
            job.extra.push([c.origin[0], c.origin[1], c.origin[2], 0.0]);
            job.extra.push([c.intensity, c.black, c.minimum, 0.0]);
        }
        let [own, shared] = grain::mixing(ctx.f32("shared_grain")?);
        job.extra.push([own, shared, 0., 0.]);
        Ok(vec![job])
    }
}

/// Roto: every shape flattened and its band built on the CPU, as the
/// reference does, and handed to the kernel in `Job::data` (ADR 0024).
struct Roto;

impl Kernel for Roto {
    fn reads(&self) -> &[&str] {
        &[]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(include_str!("../../../nodes/roto/kernel.wgsl")))
    }

    fn jobs(&self, ctx: &Ctx<'_>, _: &ImageInfo, _: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        let shapes = roto::drawn(ctx)?;
        let mut job = Job::new("rgba", Vec::new());
        job.extra = vec![[shapes.len() as f32, 0.0, 0.0, 0.0]];
        let start = 4 * shapes.len();
        let mut heads: Vec<[f32; 4]> = Vec::with_capacity(start);
        let mut body: Vec<[f32; 4]> = Vec::new();
        let point = |p: &[f64; 2]| [p[0] as f32, p[1] as f32, 0.0, 0.0];
        let pair = |a: [f64; 2], b: [f64; 2]| [a[0] as f32, a[1] as f32, b[0] as f32, b[1] as f32];
        for s in &shapes {
            let m = (start + body.len()) as f32;
            body.extend(s.main.iter().map(point));
            let f = (start + body.len()) as f32;
            body.extend(s.feather.iter().map(point));
            let q = (start + body.len()) as f32;
            for quad in &s.quads {
                body.push(pair(quad.m[0], quad.m[1]));
                body.push(pair(quad.f[0], quad.f[1]));
                body.push([quad.a[0] as f32, quad.a[1] as f32, 0.0, 0.0]);
            }
            heads.push([m, s.main.len() as f32, f, s.feather.len() as f32]);
            heads.push([q, s.quads.len() as f32, s.opacity as f32, f32::from(u8::from(s.invert))]);
            heads.push([f32::from(s.feather_type as u8), s.falloff as f32, 0.0, 0.0]);
            heads.push(s.bounds.map(|v| v as f32));
        }
        heads.extend(body);
        job.data = heads;
        Ok(vec![job])
    }
}

struct Premult;

impl Kernel for Premult {
    fn reads(&self) -> &[&str] {
        &["in", "alpha"]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(include_str!("../../../nodes/premult/kernel.wgsl")))
    }

    fn jobs(&self, ctx: &Ctx<'_>, info: &ImageInfo, _: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        let layer = ctx.str("layer")?;
        let (alpha_layer, slot) =
            premult::alpha_source(info, layer).ok_or_else(|| ctx.error(format!("has no alpha for {layer}")))?;
        let mut job = Job::new(layer, vec![Some(Read::input(0, layer)), Some(Read::input(0, alpha_layer))]);
        let divide = ctx.str("mode")? == "divide";
        job.extra = vec![[slot as f32, f32::from(u8::from(alpha_layer == layer)), f32::from(u8::from(divide)), 0.0]];
        Ok(vec![job])
    }
}

/// LightWrap: four passes, two blurs each way (`passes = 4`), writing
/// `rgba` from the comp, the matte and the background; every other layer
/// passes through. The windows, slots and weight sums are worked out as the
/// CPU does.
struct LightWrap;

impl Kernel for LightWrap {
    fn reads(&self) -> &[&str] {
        &["in", "matte", "background"]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(include_str!("../../../nodes/light-wrap/kernel.wgsl")))
    }

    fn jobs(&self, ctx: &Ctx<'_>, info: &ImageInfo, inputs: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        let get = |i: usize| inputs.get(i).copied().flatten().ok_or_else(|| ctx.error("needs every input"));
        let (input, matte, bg) = (get(0)?, get(1)?, get(2)?);
        let p = light_wrap::LightWrapParams::from_ctx(ctx)?;
        let (rd, rf, rb) = p.reaches();
        let (m_win, wrap_win) = p.windows(matte.data_window, bg.data_window, info.format_rect());
        let slot =
            |l: Option<&protostar_engine::LayerInfo>, c: &str| l.and_then(|l| l.slot(c)).map_or(-1.0, |s| s as f32);
        let (ml, bl, il) = (matte.layer("rgba"), bg.layer("rgba"), input.layer("rgba"));
        let inv = |name: &str| -> Result<f32> {
            Ok((1.0 / blur::raw_weights(blur::Filter::Gaussian, ctx.f32(name)?).1) as f32)
        };
        let rect = |r: protostar_engine::Rect| [r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32];
        let mut job = Job::new(
            "rgba",
            vec![Some(Read::input(0, "rgba")), Some(Read::input(1, "rgba")), Some(Read::input(2, "rgba"))],
        );
        job.extra = vec![
            [rd as f32, rf as f32, rb as f32, slot(ml, "a")],
            [inv("spread")?, inv("edge_width")?, inv("background_blur")?, 0.0],
            rect(m_win),
            rect(wrap_win),
            [p.luma[0], p.luma[1], p.luma[2], 0.0],
            [slot(bl, "r"), slot(bl, "g"), slot(bl, "b"), 0.0],
            [slot(il, "r"), slot(il, "g"), slot(il, "b"), 0.0],
        ];
        Ok(vec![job])
    }

    fn pass_reach(&self, ctx: &Ctx<'_>, pass: u32) -> Result<(i32, i32)> {
        let (rd, rf, rb) = light_wrap::LightWrapParams::from_ctx(ctx)?.reaches();
        Ok(match pass {
            0 => (0, rf.max(rb)),
            1 => (rd, 0),
            _ => (0, rd),
        })
    }
}

/// MatteOp: every layer of `a`, with the same layer of `b` (none for an
/// invert, or where B hasn't it) and the garbage matte's `rgba`.
struct MatteOp;

impl Kernel for MatteOp {
    fn reads(&self) -> &[&str] {
        &["a", "b", "garbage"]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(include_str!("../../../nodes/matte-op/kernel.wgsl")))
    }

    fn jobs(&self, ctx: &Ctx<'_>, info: &ImageInfo, inputs: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        let (b, garbage) = (inputs.get(1).copied().flatten(), inputs.get(2).copied().flatten());
        let invert = matte_op::MatteOpKind::from_ctx(ctx)? == matte_op::MatteOpKind::Invert;
        Ok(info
            .layers
            .iter()
            .map(|l| {
                let b = b.filter(|b| !invert && b.layer(&l.name).is_some()).map(|_| Read::input(1, &l.name));
                Job::new(&l.name, vec![Some(Read::input(0, &l.name)), b, garbage.map(|_| Read::input(2, "rgba"))])
            })
            .collect())
    }
}

struct Merge;

impl Kernel for Merge {
    fn reads(&self) -> &[&str] {
        &["b", "a", "a_alpha", "b_alpha", "before", "mask"]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(include_str!("../../../nodes/merge/kernel.wgsl")))
    }

    fn jobs(&self, ctx: &Ctx<'_>, info: &ImageInfo, inputs: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        let (b, a, mask) = (inputs[0], inputs.get(1).copied().flatten(), inputs.get(2).copied().flatten());
        // No A: B passes through.
        let Some(a) = a else { return Ok(Vec::new()) };
        let (out_name, la, lb) = (ctx.str("output")?, ctx.str("a_layer")?, ctx.str("b_layer")?);
        // A request for only B's unchanged layers needs no Merge dispatch.
        let Some(out) = info.layer(out_name) else { return Ok(Vec::new()) };
        let a_layer = a.layer(la);
        let b_layer = b.and_then(|b| b.layer(lb));
        let before = b.and_then(|b| b.layer(out_name));
        let slot =
            |l: Option<&protostar_engine::LayerInfo>, c: &str| l.and_then(|l| l.slot(c)).map_or(-1.0, |s| s as f32);
        let mut maps = [[-1.0f32; 4]; 3];
        for (o, c) in out.channels.iter().enumerate().take(4) {
            maps[0][o] = slot(a_layer, c);
            maps[1][o] = slot(b_layer, c);
            maps[2][o] = slot(before, c);
        }
        let alpha_a = merge::alpha_of(a, la);
        let alpha_b = b.and_then(|b| merge::alpha_of(b, lb));
        let reads = vec![
            b_layer.map(|_| Read::input(0, lb)),
            a_layer.map(|_| Read::input(1, la)),
            alpha_a.as_ref().map(|(l, _)| Read::input(1, l)),
            alpha_b.as_ref().map(|(l, _)| Read::input(0, l)),
            before.map(|_| Read::input(0, out_name)),
            mask.map(|_| Read::input(2, "rgba")),
        ];
        let mut job = Job::new(out_name, reads);
        let alpha_slot = |x: &Option<(String, usize)>| x.as_ref().map_or(-1.0, |(_, s)| *s as f32);
        job.extra = vec![
            maps[0],
            maps[1],
            maps[2],
            [
                alpha_slot(&alpha_a),
                alpha_slot(&alpha_b),
                ctx.f32("mix")?.clamp(0.0, 1.0),
                f32::from(u8::from(mask.is_some())),
            ],
        ];
        Ok(vec![job])
    }
}

/// The most filter taps per output pixel the GPU takes on; past it (a big
/// shrink) the CPU reference does the work.
const MAX_TAPS: f64 = 1024.0;

/// What the resampling kernel needs for one warp.
enum Resample {
    /// Nothing moves.
    Same,
    /// Nothing is left.
    Gone,
    Warp(Warp),
}

impl Resample {
    fn taps(&self) -> f64 {
        match self {
            Resample::Warp(w) => {
                let s = w.filter.support();
                (2.0 * s * w.wide_x + 2.0) * (2.0 * s * w.wide_y + 2.0)
            }
            _ => 1.0,
        }
    }

    /// One job a layer of `info`, `mask` the input holding the mask.
    fn jobs(&self, info: &ImageInfo, mix: f32, mask: Option<usize>) -> Vec<Job> {
        let extra = match self {
            Resample::Same => return Vec::new(),
            Resample::Gone => {
                let mut e = vec![[0.0; 4]; 16];
                e[15] = [1.0, 0.0, 0.0, 0.0];
                e[14] = [mix, f32::from(u8::from(mask.is_some())), 1.0, 0.0];
                e
            }
            Resample::Warp(w) => warp_extra(w, mix, mask.is_some()),
        };
        info.layers
            .iter()
            .map(|l| {
                let mut job =
                    Job::new(&l.name, vec![Some(Read::input(0, &l.name)), mask.map(|m| Read::input(m, "rgba"))]);
                job.extra.clone_from(&extra);
                job
            })
            .collect()
    }
}

/// `v` as three f32 parts adding up to it, the first two with 8
/// significant bits, so that a whole number below 2^16 times either is
/// exact.
fn parts(v: f64) -> [f32; 4] {
    let round8 = |v: f64| {
        if v == 0.0 || !v.is_finite() {
            return 0.0;
        }
        let q = (v.abs().log2().floor() - 7.0).exp2();
        (v / q).round() * q
    };
    let a1 = round8(v);
    let a2 = round8(v - a1);
    [a1 as f32, a2 as f32, (v - a1 - a2) as f32, 0.0]
}

/// `v` as a high and a low f32.
fn split(v: f64) -> [f32; 2] {
    let hi = v as f32;
    [hi, (v - f64::from(hi)) as f32]
}

/// One pass's coefficients in `sys.extra`: its position `a·n1 + b·n2 + c`,
/// and tap k's offset in 64ths of a pixel, `q·(k − (position − 0.5))`,
/// written out over the whole numbers.
fn pass(a: f64, b: f64, c: f64, widen: f64) -> [[f32; 4]; 6] {
    let q = 64.0 / widen;
    let (c, c2) = (split(c), split(q * (0.5 - c)));
    [parts(a), parts(b), [c[0], c[1], c2[0], c2[1]], parts(q), parts(-q * a), parts(-q * b)]
}

/// The resampling kernel's `sys.extra` (see `nodes/transform/kernel.wgsl`).
fn warp_extra(w: &Warp, mix: f32, has_mask: bool) -> Vec<[f32; 4]> {
    let [[a, b, tx], [c, d, ty]] = w.m;
    let e = a - b * c / d;
    let mut out = Vec::with_capacity(16);
    // Pass two: x(X, Y) for output pixel (X, Y), at its centre.
    out.extend(pass(1.0 / e, -(b / d) / e, (0.5 - tx - b / d * (0.5 - ty)) / e, w.wide_x));
    // Pass one: y(Y, i) for output row Y and source column i.
    out.extend(pass(1.0 / d, -c / d, (0.5 - 0.5 * c - ty) / d, w.wide_y));
    let (kind, bb, cc, la) = match w.filter {
        Filter::Impulse => (0.0, 0.0, 0.0, 0.0),
        Filter::Cubic => (1.0, 0.0, 0.0, 0.0),
        Filter::Keys => (1.0, 0.0, 0.5, 0.0),
        Filter::Simon => (1.0, 0.0, 0.75, 0.0),
        Filter::Rifman => (1.0, 0.0, 1.0, 0.0),
        Filter::Mitchell => (1.0, 1.0 / 3.0, 1.0 / 3.0, 0.0),
        Filter::Parzen => (1.0, 1.0, 0.0, 0.0),
        Filter::Notch => (1.0, 1.5, -0.25, 0.0),
        Filter::Lanczos4 => (2.0, 0.0, 0.0, 2.0),
        Filter::Lanczos6 => (2.0, 0.0, 0.0, 3.0),
    };
    out.push([kind, bb, cc, la]);
    out.push([w.filter.support() as f32, w.wide_x as f32, w.wide_y as f32, f32::from(u8::from(w.swap))]);
    out.push([mix, f32::from(u8::from(has_mask)), 0.0, 0.0]);
    out.push([1.0, 0.0, 0.0, 0.0]);
    out
}

const RESAMPLE: &str = include_str!("../../../nodes/transform/kernel.wgsl");

struct Transform;

impl Transform {
    fn resample(ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<Resample> {
        let input = inputs[0].ok_or_else(|| ctx.error("needs its in input connected"))?;
        Ok(match transform::plan(ctx, input)? {
            transform::Plan::Same => Resample::Same,
            transform::Plan::Gone => Resample::Gone,
            transform::Plan::Warp(w) => Resample::Warp(w),
        })
    }
}

impl Kernel for Transform {
    fn reads(&self) -> &[&str] {
        &["in", "mask"]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(RESAMPLE))
    }

    fn jobs(&self, ctx: &Ctx<'_>, info: &ImageInfo, inputs: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        let mask = inputs.get(1).copied().flatten().map(|_| 1);
        Ok(Self::resample(ctx, inputs)?.jobs(info, ctx.f32("mix")?.clamp(0.0, 1.0), mask))
    }

    fn on_gpu(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> bool {
        Self::resample(ctx, inputs).is_ok_and(|r| r.taps() <= MAX_TAPS)
    }
}

struct Reformat;

impl Reformat {
    fn resample(ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<Resample> {
        let input = inputs[0].ok_or_else(|| ctx.error("needs its in input connected"))?;
        Ok(reformat::warp(ctx, input)?.1.map_or(Resample::Same, Resample::Warp))
    }
}

impl Kernel for Reformat {
    fn reads(&self) -> &[&str] {
        &["in", "mask"]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new(RESAMPLE))
    }

    fn jobs(&self, ctx: &Ctx<'_>, info: &ImageInfo, inputs: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        Ok(Self::resample(ctx, inputs)?.jobs(info, 1.0, None))
    }

    fn on_gpu(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> bool {
        Self::resample(ctx, inputs).is_ok_and(|r| r.taps() <= MAX_TAPS)
    }
}

/// A node whose image passes straight through, as Write's does.
struct PassThrough;

impl Kernel for PassThrough {
    fn reads(&self) -> &[&str] {
        &[]
    }

    fn source(&self, _: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<Source> {
        Ok(Source::new("fn main_pixel(p: vec2<i32>) -> vec4<f32> { return vec4<f32>(0.0); }\n"))
    }

    fn jobs(&self, _: &Ctx<'_>, _: &ImageInfo, _: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        Ok(Vec::new())
    }
}
