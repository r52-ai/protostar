// SPDX-License-Identifier: MIT OR Apache-2.0
//! Premult: multiplies colour by alpha, or divides alpha back out. The CPU
//! reference, the source of truth for the kernel (ADR 0013).
//!
//! The alpha is the layer's own `a`, or the image's `rgba` alpha when the
//! layer has none, so it works on light-group layers too. Alpha itself
//! never changes.
//!
//! As in Nuke, whose Premult and Unpremult these are to the last bit
//! (`tests/nuke.json`), Multiply uses the alpha held to 0..1, and Divide
//! works only where the alpha is between 0 and 1, leaving the rest as it
//! is: no infinities at 0, nothing dimmed where alpha is above 1, and a
//! negative alpha doesn't flip the colour.
//!
//! Ported from r52Protostar's `premult.rs`.

use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, Op, Result, Tile, TileId};

/// One value multiplied by alpha `a`, held to 0..1, as Nuke's Premult does.
#[inline]
#[must_use]
pub fn premultiply(v: f32, a: f32) -> f32 {
    v * a.clamp(0.0, 1.0)
}

/// One value divided by alpha `a` where it is between 0 and 1, and left as
/// it is elsewhere, as Nuke's Unpremult does.
#[inline]
#[must_use]
pub fn unpremultiply(v: f32, a: f32) -> f32 {
    if a > 0.0 && a < 1.0 { v / a } else { v }
}

/// Where a layer's alpha comes from.
pub(crate) fn alpha_source<'a>(info: &ImageInfo, layer: &'a str) -> Option<(&'a str, usize)> {
    if let Some(s) = info.layer(layer).and_then(|l| l.slot("a")) {
        return Some((layer, s));
    }
    info.layer("rgba").and_then(|l| l.slot("a")).map(|s| ("rgba", s))
}

#[derive(Debug, Default)]
pub struct Premult;

impl Op for Premult {
    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let info = inputs[0].ok_or_else(|| ctx.error("needs its in input connected"))?;
        let layer = ctx.str("layer")?;
        if info.layer(layer).is_none() {
            return Err(ctx.error(format!("has no layer {layer} in its input")));
        }
        if alpha_source(info, layer).is_none() {
            return Err(ctx.error(format!("has no alpha for {layer}: neither {layer}.a nor rgba.a")));
        }
        Ok(info.clone())
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let layer = ctx.str("layer")?;
        let divide = ctx.str("mode")? == "divide";
        let input = inputs[0].as_ref().ok_or_else(|| ctx.error("needs its in input connected"))?;
        let (alpha_layer, alpha_slot) =
            alpha_source(info, layer).ok_or_else(|| ctx.error(format!("has no alpha for {layer}")))?;
        let own = alpha_layer == layer;
        let alphas = input.plane(alpha_layer, tile);
        let mut plane = (*input.plane(layer, tile)).clone();
        for (px, alpha) in plane.px.iter_mut().zip(&alphas.px) {
            let a = alpha[alpha_slot];
            for (s, v) in px.iter_mut().enumerate() {
                if own && s == alpha_slot {
                    continue;
                }
                *v = if divide { unpremultiply(*v, a) } else { premultiply(*v, a) };
            }
        }
        let mut out = Tile::default();
        out.layers.insert(layer.to_owned(), Arc::new(plane));
        Ok(out)
    }
}
