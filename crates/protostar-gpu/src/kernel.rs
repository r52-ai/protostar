// SPDX-License-Identifier: MIT OR Apache-2.0
//! What a node supplies to run on the GPU: its WGSL, and which layers it
//! writes from which (ADR 0013). The CPU reference stays the source of
//! truth; the conformance tests hold the kernel to it.

use protostar_color::Wgsl;
use protostar_engine::{Ctx, ImageInfo, Result};

/// Where an image a kernel reads comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Src {
    /// The node's input, in manifest order, the shared mask left out.
    Input(usize),
}

/// One image a kernel reads: a layer of one of its inputs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read {
    pub src: Src,
    pub layer: String,
}

impl Read {
    #[must_use]
    pub fn input(i: usize, layer: &str) -> Self {
        Self { src: Src::Input(i), layer: layer.to_owned() }
    }
}

/// One layer a kernel writes: a dispatch over every tile the node fills.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    /// The output layer.
    pub layer: String,
    /// What each of [`Kernel::reads`] sees for this layer; `None` reads as
    /// an unconnected, empty image.
    pub reads: Vec<Option<Read>>,
    /// Values for `sys.extra[0..16]`, for what isn't a parameter.
    pub extra: Vec<[f32; 4]>,
    /// Data of any length, as `job_data[i]` in the kernel: geometry and
    /// other lists worked out on the CPU, such as Roto's edges (ADR 0024).
    /// Empty reads as one zero.
    pub data: Vec<[f32; 4]>,
}

impl Job {
    /// A job writing `layer`, reading `reads`.
    #[must_use]
    pub fn new(layer: &str, reads: Vec<Option<Read>>) -> Self {
        Self { layer: layer.to_owned(), reads, extra: Vec::new(), data: Vec::new() }
    }
}

/// A kernel's WGSL: `fn main_pixel(p: vec2<i32>) -> vec4<f32>` and its
/// helpers, and an OCIO transform's function and resources (bind group 1)
/// when it uses one.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub body: String,
    pub ocio: Option<Wgsl>,
}

impl Source {
    #[must_use]
    pub fn new(body: &str) -> Self {
        Self { body: body.to_owned(), ocio: None }
    }
}

/// A node type's GPU kernel.
///
/// The executor dispatches each of [`Kernel::jobs`] over every tile the node
/// must fill. Layers of the output that no job writes pass through from the
/// node's first input, sharing its tiles. A node with the shared controls
/// must read `in` first; the prelude then applies channels, mix and mask
/// as the CPU does.
pub trait Kernel: Send + Sync {
    /// The images the WGSL reads, as `read_<name>(p)` and `has_<name>()`.
    fn reads(&self) -> &[&str];

    /// The WGSL, which may depend on the settings (an OCIO transform does).
    fn source(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<Source>;

    /// The layers to write. The default writes the shared controls' layer
    /// from the same layer of `in`.
    fn jobs(&self, ctx: &Ctx<'_>, info: &ImageInfo, inputs: &[Option<&ImageInfo>]) -> Result<Vec<Job>> {
        let _ = (info, inputs);
        shared_jobs(ctx)
    }

    /// For a kernel of several passes (`passes` in the manifest's
    /// `[kernel]`): how far past the tiles of the pass after it, in pixels
    /// across and down, pass `pass` must fill, so that the next pass can
    /// read around each of its pixels. The last pass fills the node's tiles.
    ///
    /// # Errors
    /// When a setting doesn't read.
    fn pass_reach(&self, ctx: &Ctx<'_>, pass: u32) -> Result<(i32, i32)> {
        let _ = (ctx, pass);
        Ok((0, 0))
    }

    /// About how many reads pass `pass` makes for each pixel. The executor
    /// splits a heavy pass over several submits, so that a wide filter on a
    /// big frame doesn't run past the time the system allows one.
    fn taps(&self, ctx: &Ctx<'_>, pass: u32) -> f64 {
        let _ = (ctx, pass);
        1.0
    }

    /// Whether the GPU should do this at all: a kernel can hand settings it
    /// would be too slow for back to the CPU reference.
    fn on_gpu(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> bool {
        let _ = (ctx, inputs);
        true
    }
}

/// The shared controls' layer, from the same layer of `in`.
///
/// # Errors
/// When the node has no `layer` parameter.
pub fn shared_jobs(ctx: &Ctx<'_>) -> Result<Vec<Job>> {
    let layer = ctx.str("layer")?;
    Ok(vec![Job::new(layer, vec![Some(Read::input(0, layer))])])
}
