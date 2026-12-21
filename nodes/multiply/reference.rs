// SPDX-License-Identifier: MIT OR Apache-2.0
//! Multiply: one simple sum on every value of a layer. The CPU reference,
//! the source of truth for the kernel (ADR 0013).
//!
//! ```text
//! multiply   in × value
//! add        in + value
//! gamma      in ^ (1 / value)      for in above 0, else in
//! clamp      in held to minimum … maximum
//! invert     1 − in
//! ```
//!
//! Each setting has four values, for R, G, B and A, and the shared controls
//! choose which channels change, so Invert leaves alpha alone unless asked.
//!
//! Ported from r52Protostar's `multiply.rs`.

use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, Op, Result, Tile, TileId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MathOp {
    Multiply,
    Add,
    Gamma,
    Clamp,
    Invert,
}

/// Multiply's settings at one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct MultiplyParams {
    pub operation: MathOp,
    pub value: [f32; 4],
    pub minimum: [f32; 4],
    pub maximum: [f32; 4],
}

impl MultiplyParams {
    /// # Errors
    /// When a setting doesn't read.
    pub fn from_ctx(ctx: &Ctx<'_>) -> Result<Self> {
        let operation = match ctx.str("operation")? {
            "multiply" => MathOp::Multiply,
            "add" => MathOp::Add,
            "gamma" => MathOp::Gamma,
            "clamp" => MathOp::Clamp,
            "invert" => MathOp::Invert,
            other => return Err(ctx.error(format!("has no operation {other}"))),
        };
        Ok(Self { operation, value: ctx.rgba("value")?, minimum: ctx.rgba("minimum")?, maximum: ctx.rgba("maximum")? })
    }

    /// One value, with the settings for channel slot `s` (0 R … 3 A).
    #[must_use]
    pub fn apply(&self, v: f32, s: usize) -> f32 {
        let out = match self.operation {
            MathOp::Multiply => v * self.value[s],
            MathOp::Add => v + self.value[s],
            MathOp::Gamma if v > 0.0 => v.powf(1.0 / self.value[s].max(1e-6)),
            MathOp::Gamma => v,
            MathOp::Clamp => v.max(self.minimum[s]).min(self.maximum[s]),
            MathOp::Invert => 1.0 - v,
        };
        // Finite in, finite out, however far the settings go.
        out.clamp(-f32::MAX, f32::MAX)
    }
}

#[derive(Debug, Default)]
pub struct Multiply;

impl Op for Multiply {
    fn narrows(&self) -> bool {
        true
    }

    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        crate::with_layer(ctx, inputs[0], ctx.str("layer")?)
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let p = MultiplyParams::from_ctx(ctx)?;
        let layer = ctx.str("layer")?;
        let mut out = Tile::default();
        if info.layer(layer).is_none() {
            return Ok(out); // not asked for: the others pass through
        }
        let input = inputs[0].as_ref().ok_or_else(|| ctx.error("needs its in input connected"))?;
        let mut plane = (*input.plane(layer, tile)).clone();
        for px in &mut plane.px {
            for (s, v) in px.iter_mut().enumerate() {
                *v = p.apply(*v, s);
            }
        }
        out.layers.insert(layer.to_owned(), Arc::new(plane));
        Ok(out)
    }
}
