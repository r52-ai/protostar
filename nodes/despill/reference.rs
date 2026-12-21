// SPDX-License-Identifier: MIT OR Apache-2.0
//! Despill: takes the screen's colour out of what spilled onto the subject.
//! The CPU reference, the source of truth for the kernel (ADR 0013).
//!
//! Spill is how far the screen's channel (green, or blue) rises above a
//! limit made from the other two, red and the remaining one:
//!
//! ```text
//! limit = (r + b) / 2, max(r, b) or min(r, b)     on a green screen
//! spill = max(g − limit, 0) × amount
//! g     = g − spill
//! rgb   = rgb + spill × w_g                       with Keep brightness
//! ```
//!
//! `w_g` is green's share of luminance in the working space, so adding it
//! back as grey leaves the pixel exactly as bright as it was. The weights
//! come from the working space's primaries, converted to linear Rec. 709
//! and weighted by Rec. 709's luma; about (0.268, 0.674, 0.058) in ACEScg.
//! That conversion adapts ACEScg's D60 white to D65, so they differ a
//! little from AP1's own luminance row (0.272, 0.674, 0.054).
//! A blue screen swaps green and blue. Alpha never changes.
//!
//! There is no Despill node in Nuke to check against; the cases in
//! `tests/cases.toml` are worked by hand.

use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, Op, Result, Tile, TileId};

/// Rec. 709 luma weights.
const REC709: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// How high the screen's channel may go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    Average,
    Stronger,
    Weaker,
}

/// The settings, read once per tile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DespillParams {
    /// Green when true, else blue.
    pub green: bool,
    pub limit: Limit,
    pub amount: f32,
    pub keep_brightness: bool,
    /// Each channel's share of luminance in the working space.
    pub luma: [f32; 3],
}

impl DespillParams {
    /// # Errors
    /// When a parameter is missing or the working space can't be converted
    /// to linear Rec. 709.
    pub fn from_ctx(ctx: &Ctx<'_>) -> Result<Self> {
        let c = ctx.rgba("screen_colour")?;
        let green = match ctx.str("screen")? {
            "green" => true,
            "blue" => false,
            _ => c[1] > c[2],
        };
        let limit = match ctx.str("limit")? {
            "stronger" => Limit::Stronger,
            "weaker" => Limit::Weaker,
            _ => Limit::Average,
        };
        Ok(Self {
            green,
            limit,
            amount: ctx.f32("amount")?,
            keep_brightness: ctx.bool("keep_brightness")?,
            luma: luma_weights(ctx)?,
        })
    }

    /// One pixel's colour, despilled.
    #[must_use]
    pub fn apply(&self, px: [f32; 3]) -> [f32; 3] {
        let (s, o) = if self.green { (1, 2) } else { (2, 1) };
        let (r, other) = (px[0], px[o]);
        let limit = match self.limit {
            Limit::Average => 0.5 * (r + other),
            Limit::Stronger => r.max(other),
            Limit::Weaker => r.min(other),
        };
        let spill = (px[s] - limit).max(0.0) * self.amount;
        let mut out = px;
        out[s] -= spill;
        if self.keep_brightness {
            let grey = spill * self.luma[s];
            for v in &mut out {
                *v += grey;
            }
        }
        out
    }
}

/// Each channel's share of luminance in the comp's working space.
///
/// # Errors
/// When the config can't convert the working space to linear Rec. 709.
pub fn luma_weights(ctx: &Ctx<'_>) -> Result<[f32; 3]> {
    let to_709 = ctx.colour.convert(ctx.working, "lin_rec709")?;
    Ok(std::array::from_fn(|i| {
        let mut primary = [0.0, 0.0, 0.0, 1.0];
        primary[i] = 1.0;
        to_709.apply_rgba(&mut primary);
        REC709[0] * primary[0] + REC709[1] * primary[1] + REC709[2] * primary[2]
    }))
}

#[derive(Debug, Default)]
pub struct Despill;

impl Op for Despill {
    fn narrows(&self) -> bool {
        true
    }

    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        inputs[0].cloned().ok_or_else(|| ctx.error("needs its in input connected"))
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let p = DespillParams::from_ctx(ctx)?;
        let layer = ctx.str("layer")?;
        if info.layer(layer).is_none() {
            return Ok(Tile::default()); // not asked for: the others pass through
        }
        let input = inputs[0].as_ref().ok_or_else(|| ctx.error("needs its in input connected"))?;
        let mut plane = (*input.plane(layer, tile)).clone();
        for px in &mut plane.px {
            let rgb = p.apply([px[0], px[1], px[2]]);
            px[..3].copy_from_slice(&rgb);
        }
        let mut out = Tile::default();
        out.layers.insert(layer.to_owned(), Arc::new(plane));
        Ok(out)
    }
}
