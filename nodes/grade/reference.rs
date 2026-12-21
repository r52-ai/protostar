// SPDX-License-Identifier: MIT OR Apache-2.0
//! Grade: the standard colour correction, one channel at a time. The CPU
//! reference, the source of truth for the kernel (ADR 0013).
//!
//! Grade maps the input's black point and white point to new values (lift
//! and gain), scales and offsets the result, and bends it with a gamma
//! curve. It follows Nuke's Grade, so the same numbers give the same image:
//!
//! ```text
//! A = multiply × (gain − lift) / (whitepoint − blackpoint)
//! B = offset + lift − A × blackpoint
//! v = A × in + B
//! out = v ^ (1 / gamma)           for v from 0 to 1
//! out = 1 + (v − 1) / gamma       above 1
//! ```
//!
//! Above 1 gamma carries on in a straight line with the curve's slope at 1,
//! so bright scene-linear values aren't pushed to extremes; negative values
//! pass through. Each setting has four values, for R, G, B and A.
//!
//! New in ProtoStar, for the A3_FIGHT comp's ColorCorrects: **contrast**
//! about a **pivot**, applied to the input first, as Nuke's ColorCorrect
//! does: `in = pivot × (in / pivot) ^ contrast` for positive values, and
//! `in × pivot ^ (1 − contrast)` for negative ones. At contrast 1 nothing
//! changes.
//!
//! Ported from r52Protostar's `grade.rs`, whose formula was checked against
//! Nuke Indie 17.1v3 (`tests/nuke.json`).

use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, Op, Result, Tile, TileId};

/// The smallest gap allowed between black and white point, and the
/// smallest gamma and pivot.
const TINY: f32 = 1e-6;

/// Grade's settings at one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct GradeParams {
    pub blackpoint: [f32; 4],
    pub whitepoint: [f32; 4],
    pub lift: [f32; 4],
    pub gain: [f32; 4],
    pub multiply: [f32; 4],
    pub offset: [f32; 4],
    pub gamma: [f32; 4],
    pub contrast: [f32; 4],
    pub pivot: f32,
    pub black_clamp: bool,
    pub white_clamp: bool,
}

impl Default for GradeParams {
    fn default() -> Self {
        Self {
            blackpoint: [0.0; 4],
            whitepoint: [1.0; 4],
            lift: [0.0; 4],
            gain: [1.0; 4],
            multiply: [1.0; 4],
            offset: [0.0; 4],
            gamma: [1.0; 4],
            contrast: [1.0; 4],
            pivot: 0.18,
            black_clamp: true,
            white_clamp: false,
        }
    }
}

impl GradeParams {
    pub fn from_ctx(ctx: &Ctx<'_>) -> Result<Self> {
        Ok(Self {
            blackpoint: ctx.rgba("blackpoint")?,
            whitepoint: ctx.rgba("whitepoint")?,
            lift: ctx.rgba("lift")?,
            gain: ctx.rgba("gain")?,
            multiply: ctx.rgba("multiply")?,
            offset: ctx.rgba("offset")?,
            gamma: ctx.rgba("gamma")?,
            contrast: ctx.rgba("contrast")?,
            pivot: ctx.f32("pivot")?,
            black_clamp: ctx.bool("black_clamp")?,
            white_clamp: ctx.bool("white_clamp")?,
        })
    }

    /// One value through the grade, with the settings for channel slot `s`
    /// (0 R … 3 A).
    #[must_use]
    pub fn apply(&self, v: f32, s: usize) -> f32 {
        let mut v = v;
        if self.contrast[s] != 1.0 && v != 0.0 {
            let pivot = f64::from(self.pivot.max(TINY));
            let c = f64::from(self.contrast[s].max(0.0));
            let big = f64::from(f32::MAX);
            v = if v > 0.0 {
                (pivot * (f64::from(v) / pivot).powf(c)).min(big) as f32
            } else {
                // Below 0, a straight line, as Nuke's ColorCorrect does.
                (f64::from(v) * pivot.powf(1.0 - c)).max(-big) as f32
            };
        }
        let mut range = self.whitepoint[s] - self.blackpoint[s];
        if range.abs() < TINY {
            range = TINY.copysign(range);
        }
        let a = self.multiply[s] * (self.gain[s] - self.lift[s]) / range;
        let b = self.offset[s] + self.lift[s] - a * self.blackpoint[s];
        let mut out = a * v + b;
        let gamma = self.gamma[s].max(TINY);
        if gamma != 1.0 {
            if out > 1.0 {
                out = 1.0 + (out - 1.0) / gamma;
            } else if out > 0.0 {
                out = out.powf(1.0 / gamma);
            }
        }
        if self.black_clamp {
            out = out.max(0.0);
        }
        if self.white_clamp {
            out = out.min(1.0);
        }
        // Finite in, finite out, however far the settings go.
        out.clamp(-f32::MAX, f32::MAX)
    }
}

/// Grade's code. It changes the shared controls' layer; the engine keeps
/// the channels not chosen and applies mix and mask.
#[derive(Debug, Default)]
pub struct Grade;

impl Op for Grade {
    fn narrows(&self) -> bool {
        true
    }

    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        inputs[0].cloned().ok_or_else(|| ctx.error("needs its in input connected"))
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let p = GradeParams::from_ctx(ctx)?;
        let layer = ctx.str("layer")?;
        if info.layer(layer).is_none() {
            return Ok(Tile::default()); // not asked for: the others pass through
        }
        let input = inputs[0].as_ref().ok_or_else(|| ctx.error("needs its in input connected"))?;
        let mut plane = (*input.plane(layer, tile)).clone();
        for px in &mut plane.px {
            for (s, v) in px.iter_mut().enumerate() {
                *v = p.apply(*v, s);
            }
        }
        let mut out = Tile::default();
        out.layers.insert(layer.to_owned(), Arc::new(plane));
        Ok(out)
    }
}
