// SPDX-License-Identifier: MIT OR Apache-2.0
//! Saturation: pushes colours towards grey, or away from it. The CPU
//! reference, the source of truth for the kernel (ADR 0013).
//!
//! The grey is the pixel's luma, a weighted sum of R, G and B that matches
//! how bright the colour looks, so brightness stays where it was:
//!
//! ```text
//! luma = wr R + wg G + wb B
//! out  = luma + (in − luma) × saturation
//! ```
//!
//! The weights are the working space's own by default, worked out from the
//! OCIO config as Despill's are. Alpha never changes.
//!
//! Ported from r52Protostar's `saturation.rs`.

use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, Op, Result, Tile, TileId};

use crate::despill::luma_weights;

/// Rec. 709's weights, as published, to four places.
pub const REC709: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// The luma weights a node's setting names: `working`, `rec709` or
/// `average`.
///
/// # Errors
/// On another name, or a working space the config can't convert.
pub fn weights(ctx: &Ctx<'_>, luma: &str) -> Result<[f32; 3]> {
    match luma {
        "working" => luma_weights(ctx),
        "rec709" => Ok(REC709),
        "average" => Ok([1.0 / 3.0; 3]),
        other => Err(ctx.error(format!("has no luma weights called {other}"))),
    }
}

/// One pixel's colour.
#[must_use]
pub fn saturate(c: [f32; 3], weights: [f32; 3], saturation: f32) -> [f32; 3] {
    let luma = weights[0] * c[0] + weights[1] * c[1] + weights[2] * c[2];
    c.map(|v| luma + (v - luma) * saturation)
}

#[derive(Debug, Default)]
pub struct Saturation;

impl Op for Saturation {
    fn narrows(&self) -> bool {
        true
    }

    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let layer = ctx.str("layer")?;
        let info = crate::with_layer(ctx, inputs[0], layer)?;
        crate::needs_rgb(ctx, &info, layer)?;
        Ok(info)
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let layer = ctx.str("layer")?;
        let mut out = Tile::default();
        if info.layer(layer).is_none() {
            return Ok(out); // not asked for: the others pass through
        }
        let (w, s) = (weights(ctx, ctx.str("luma")?)?, ctx.f32("saturation")?);
        let input = inputs[0].as_ref().ok_or_else(|| ctx.error("needs its in input connected"))?;
        let mut plane = (*input.plane(layer, tile)).clone();
        for px in &mut plane.px {
            let c = saturate([px[0], px[1], px[2]], w, s);
            px[..3].copy_from_slice(&c);
        }
        out.layers.insert(layer.to_owned(), Arc::new(plane));
        Ok(out)
    }
}
