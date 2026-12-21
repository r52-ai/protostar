// SPDX-License-Identifier: MIT OR Apache-2.0
//! Blur: softens an image by averaging each pixel with its neighbours. The
//! CPU reference, the source of truth for the kernel (ADR 0013).
//!
//! Every value becomes a weighted average of those around it, across and
//! then down, with one of Nuke's four filters (`crate::blur`). Past the data
//! window the edge pixels repeat, and the window grows by the blur's reach,
//! though not past the format when it started inside it (ADR 0019).
//!
//! Alpha blurs with the colour by default, unlike other image nodes: a
//! premultiplied image's colour and alpha must spread together, or its edges
//! go dark or bright.
//!
//! Ported from r52Protostar's `blur.rs`, whose filters were checked against
//! Nuke Indie 17.1v3 (the values are in `crate::blur`'s tests).

use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, Op, Plane, Rect, Result, Tile, TileId};

use crate::blur::{Filter, blur, grown, repeat_edge, weights};

/// The weights across and down, from the centre out.
///
/// # Errors
/// When a setting doesn't read.
pub fn kernels(ctx: &Ctx<'_>) -> Result<[Vec<f32>; 2]> {
    let size = ctx.numbers("size")?;
    let filter = Filter::parse(ctx.str("filter")?).ok_or_else(|| ctx.error("has an unknown filter"))?;
    Ok([0, 1].map(|i| weights(filter, size.get(i).copied().unwrap_or(0.0) as f32)))
}

/// How far a blur reaches, across and down.
#[must_use]
pub fn reach(k: &[Vec<f32>; 2]) -> (i32, i32) {
    (k[0].len() as i32 - 1, k[1].len() as i32 - 1)
}

#[derive(Debug, Default)]
pub struct Blur;

impl Op for Blur {
    fn narrows(&self) -> bool {
        true
    }

    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let mut info = crate::with_layer(ctx, inputs[0], ctx.str("layer")?)?;
        let (rx, ry) = reach(&kernels(ctx)?);
        info.data_window = grown(info.data_window, info.format_rect(), rx, ry);
        Ok(info)
    }

    fn request(&self, ctx: &Ctx<'_>, region: Rect, _: usize, _: &ImageInfo) -> Rect {
        let (rx, ry) = kernels(ctx).map_or((0, 0), |k| reach(&k));
        region.expand(rx, ry)
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let layer = ctx.str("layer")?;
        let mut out = Tile::default();
        if info.layer(layer).is_none() {
            return Ok(out); // not asked for: the others pass through
        }
        let input = inputs[0].as_ref().ok_or_else(|| ctx.error("needs its in input connected"))?;
        let k = kernels(ctx)?;
        let plane = if reach(&k) == (0, 0) {
            input.plane(layer, tile)
        } else {
            let window = input.info.data_window;
            let at = |x: i32, y: i32| repeat_edge(window, x, y).map_or([0.0; 4], |(x, y)| input.pixel(layer, x, y));
            Arc::new(Plane { px: blur(&k[0], &k[1], tile.rect(), at) })
        };
        out.layers.insert(layer.to_owned(), plane);
        Ok(out)
    }
}
