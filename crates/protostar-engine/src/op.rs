// SPDX-License-Identifier: MIT OR Apache-2.0
//! What a node type's code supplies (ADR 0005): its output's description,
//! the frames and regions it needs from its inputs, and its pixels, one
//! tile at a time.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::Hasher;

use protostar_color::Colour;
use protostar_graph::{Id, Plain};

use crate::geom::{Rect, TileId};
use crate::image::{ImageInfo, Input, Tile};
use crate::{EngineError, Result};

/// Layers by name, as a render asks for them.
pub type LayerSet = BTreeSet<String>;

/// A node at one frame, as its code sees it.
#[derive(Debug)]
pub struct Ctx<'a> {
    pub id: Id,
    pub name: &'a str,
    /// The output asked for: `out` for most nodes. A node with more than
    /// one output, such as the Keyer's `matte`, describes and renders each
    /// on its own, so `info` and `render` look here.
    pub output: &'a str,
    /// The frame the node is asked for, at which its parameters are read:
    /// the comp frame less the time offsets of the nodes downstream.
    pub frame: f64,
    /// `frame` less the node's own time offset: the frame it asks of its
    /// inputs, and the frame a Read reads.
    pub source_frame: f64,
    /// Project cadence, as a rational number of frames per second.
    pub fps: [u32; 2],
    /// Timeline origin for effects positioned relative to the shot.
    pub first_frame: i64,
    /// Every parameter at `frame`, defaults filled in.
    pub params: &'a BTreeMap<String, Plain>,
    pub colour: &'a Colour,
    /// The comp's working colour space.
    pub working: &'a str,
    /// The comp's format, for nodes with no input to take one from: at
    /// the render's proxy scale.
    pub format: &'a protostar_graph::comp::Format,
    /// The render's proxy scale (ADR 0044). Parameters in pixels and the
    /// format are already scaled; a node that reads pixels from elsewhere,
    /// such as a file, scales them itself.
    pub proxy: crate::Proxy,
    /// The comp's `@NAME` path variables.
    pub variables: &'a BTreeMap<String, String>,
}

impl Ctx<'_> {
    /// `path` with its `@NAME` variables replaced, longest name first so
    /// `@SHOT_DIR` isn't read as `@SHOT`. Unknown names stay as they are.
    #[must_use]
    pub fn expand(&self, path: &str) -> String {
        expand(path, self.variables)
    }
}

/// `path` with the comp's `@NAME` `variables` replaced, longest name first
/// so `@SHOT_DIR` isn't read as `@SHOT`. Unknown names stay as they are.
#[must_use]
pub fn expand(path: &str, variables: &BTreeMap<String, String>) -> String {
    let mut names: Vec<&String> = variables.keys().collect();
    names.sort_by_key(|n| std::cmp::Reverse(n.len()));
    let mut out = path.to_owned();
    // Values may hold variables too; a few rounds cover any real nesting.
    for _ in 0..4 {
        let before = out.clone();
        for n in &names {
            out = out.replace(&format!("@{n}"), &variables[*n]);
        }
        if out == before {
            break;
        }
    }
    out
}

impl Ctx<'_> {
    /// The parameter `name` as it is, for values that aren't numbers or
    /// text, such as Roto's shapes.
    ///
    /// # Errors
    /// When the node has no such parameter.
    pub fn param(&self, name: &str) -> Result<&Plain> {
        self.params.get(name).ok_or_else(|| self.error(format!("has no parameter {name}")))
    }

    pub fn f64(&self, name: &str) -> Result<f64> {
        self.param(name)?.as_f64().ok_or_else(|| self.error(format!("{name} isn't a number")))
    }

    pub fn f32(&self, name: &str) -> Result<f32> {
        self.f64(name).map(|v| v as f32)
    }

    pub fn bool(&self, name: &str) -> Result<bool> {
        self.param(name)?.as_bool().ok_or_else(|| self.error(format!("{name} isn't true or false")))
    }

    pub fn str(&self, name: &str) -> Result<&str> {
        self.param(name)?.as_str().ok_or_else(|| self.error(format!("{name} isn't text")))
    }

    /// A `vec*` or `colour` parameter, as many numbers as it has.
    pub fn numbers(&self, name: &str) -> Result<Vec<f64>> {
        self.param(name)?.numbers().ok_or_else(|| self.error(format!("{name} isn't a list of numbers")))
    }

    /// A `colour` or `vec4` parameter as four f32s; three numbers get an
    /// alpha of 1, one number is used for all four.
    pub fn rgba(&self, name: &str) -> Result<[f32; 4]> {
        let n = self.numbers(name)?;
        Ok(match n[..] {
            [v] => [v as f32; 4],
            [r, g, b] => [r as f32, g as f32, b as f32, 1.0],
            [r, g, b, a] => [r as f32, g as f32, b as f32, a as f32],
            _ => return Err(self.error(format!("{name} has {} numbers, not 1, 3 or 4", n.len()))),
        })
    }

    /// An error about this node, named as the user sees it.
    #[must_use]
    pub fn error(&self, message: impl Into<String>) -> EngineError {
        EngineError::node(self.name, message)
    }
}

/// A node type's code. One value serves every node of the type; what
/// differs between nodes arrives in [`Ctx`].
///
/// Inputs are numbered in manifest order, the shared `mask` input (handled
/// by the engine) left out. An input that isn't connected is `None`.
pub trait Op: Send + Sync {
    /// Release decoded resources when the artist explicitly reloads media.
    fn clear_cache(&self) {}

    /// What the output is at `ctx.frame`, from the inputs' descriptions.
    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo>;

    /// Optional per-evaluation operation. Build immutable render data once
    /// before planning input times, then share it across all tiles.
    fn prepare_frame(&self, _ctx: &Ctx<'_>) -> Result<Option<std::sync::Arc<dyn Op>>> {
        Ok(None)
    }

    /// Additional (input index, frame) pairs, appended after ordinary
    /// inputs and the optional adjacent frame. The normal graph walk
    /// resolves, caches and bounds requests for these samples.
    fn extra_frames(&self) -> &[(usize, f64)] {
        &[]
    }

    /// The frame asked of input `input`: `ctx.source_frame` unless this is a
    /// time node.
    fn input_frame(&self, ctx: &Ctx<'_>, input: usize) -> f64 {
        let _ = input;
        ctx.source_frame
    }

    /// Optional second time sample of the first input. It is appended after
    /// the ordinary inputs and participates in the same ROI and cache plan.
    fn adjacent_frame(&self, _ctx: &Ctx<'_>) -> Option<f64> {
        None
    }

    /// The region of input `input` needed to render `region` of the
    /// output. The default, the same region, suits per-pixel nodes.
    fn request(&self, ctx: &Ctx<'_>, region: Rect, input: usize, info: &ImageInfo) -> Rect {
        let _ = (ctx, input, info);
        region
    }

    /// Whether the node can render only some of its layers. When it can, a
    /// render that names its layers gives it a description that lists only
    /// those asked of it, and asks each input for [`Op::input_layers`]. A
    /// node that can't is given every layer, and asks its inputs for every
    /// one of theirs: always right, and sometimes slower.
    fn narrows(&self) -> bool {
        false
    }

    /// The layers of input `input` needed to render `layers` of the output,
    /// for a node that [narrows](Op::narrows). The default, the same
    /// layers, suits a node that works layer by layer. `info` is the input's
    /// whole description, for a node that looks for its layers. The shared controls'
    /// mask is asked for `rgba` by the engine.
    fn input_layers(&self, ctx: &Ctx<'_>, layers: &LayerSet, input: usize, info: &ImageInfo) -> LayerSet {
        let _ = (ctx, input, info);
        layers.clone()
    }

    /// The comp frames the footage behind this node covers, first and last,
    /// at `ctx.frame`: `input` is what its main input's covers, `None` when
    /// that has no frames of its own (a still, a generated image). The
    /// default moves it by the node's time offset.
    fn frame_range(&self, ctx: &Ctx<'_>, input: Option<[f64; 2]>) -> Result<Option<[f64; 2]>> {
        let offset = ctx.frame - ctx.source_frame;
        Ok(input.map(|r| r.map(|f| f + offset)))
    }

    /// Anything besides the parameters and inputs that changes the pixels,
    /// such as the file a Read opens at this frame.
    fn key(&self, ctx: &Ctx<'_>, hasher: &mut dyn Hasher) -> Result<()> {
        let _ = (ctx, hasher);
        Ok(())
    }

    /// The output's pixels over one tile, for every layer in its
    /// description. Pixels outside the data window are ignored.
    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile>;
}
