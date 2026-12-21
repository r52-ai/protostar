// SPDX-License-Identifier: MIT OR Apache-2.0
//! CopyMatte: puts a matte into an image's alpha, and premultiplies the
//! colour by it. The CPU reference, the source of truth for the kernel
//! (ADR 0013).
//!
//! ```text
//! alpha  = m
//! colour = colour × clamp(m, 0, 1)     with premultiply
//! colour = colour                      without
//! ```
//!
//! `m` is the matte's `rgba` alpha, so a mask serves too. The alpha is the
//! matte as it is; only the multiply holds it to 0..1. That is Nuke's Copy
//! (rgba.alpha to rgba.alpha) and its Premult after it, whose results these
//! are to the last bit (`tests/nuke.json`): Premult multiplies by alpha held
//! to 0..1, so a matte above 1 leaves the colour as it was and one below 0
//! makes it black.
//!
//! Only `rgba` changes: an image without an alpha gains one, and every
//! other layer passes through. The data window is the union of the image's
//! and the matte's, as Copy's is by default; past the matte's, the alpha is
//! 0.

use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, Op, Plane, Result, Tile, TileId};

use crate::premult::premultiply;

/// One `rgba` pixel of the output: `px` the image's, `alpha` the slot the
/// alpha takes, `m` the matte.
#[must_use]
pub fn copy_matte(mut px: [f32; 4], alpha: usize, m: f32, premult: bool) -> [f32; 4] {
    for (s, v) in px.iter_mut().enumerate() {
        *v = if s == alpha {
            m
        } else if premult {
            premultiply(*v, m)
        } else {
            *v
        };
    }
    px
}

/// The matte's alpha slot in its `rgba` layer.
///
/// # Errors
/// When the matte has no `rgba.a`.
pub fn matte_slot(ctx: &Ctx<'_>, matte: &ImageInfo) -> Result<usize> {
    matte.layer("rgba").and_then(|l| l.slot("a")).ok_or_else(|| ctx.error("needs rgba.a in its matte"))
}

#[derive(Debug, Default)]
pub struct CopyMatte;

impl Op for CopyMatte {
    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let input = inputs[0].ok_or_else(|| ctx.error("needs its in input connected"))?;
        let matte = inputs.get(1).copied().flatten().ok_or_else(|| ctx.error("needs its matte input connected"))?;
        matte_slot(ctx, matte)?;
        let mut info = input.clone();
        let rgba = info
            .layers
            .iter_mut()
            .find(|l| l.name == "rgba")
            .ok_or_else(|| ctx.error("needs an rgba layer in its in input"))?;
        if rgba.slot("a").is_none() {
            if rgba.channels.len() >= 4 {
                return Err(ctx.error("has no room for an alpha in its input's rgba"));
            }
            rgba.channels.push("a".to_owned());
        }
        info.data_window = info.data_window.union(&matte.data_window);
        Ok(info)
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let input = inputs[0].as_ref().ok_or_else(|| ctx.error("needs its in input connected"))?;
        let matte =
            inputs.get(1).and_then(Option::as_ref).ok_or_else(|| ctx.error("needs its matte input connected"))?;
        let premult = ctx.bool("premultiply")?;
        let ms = matte_slot(ctx, &matte.info)?;
        let alpha = info.layer("rgba").and_then(|l| l.slot("a")).ok_or_else(|| ctx.error("has no rgba.a"))?;
        let mut out = Tile::default();
        for l in &info.layers {
            if l.name != "rgba" {
                out.layers.insert(l.name.clone(), input.plane(&l.name, tile));
            }
        }
        let (pi, pm) = (input.plane("rgba", tile), matte.plane("rgba", tile));
        let r = tile.rect();
        let mut plane = Plane::zero();
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                let i = Plane::index(tile, x, y);
                plane.px[i] = copy_matte(pi.px[i], alpha, pm.px[i][ms], premult);
            }
        }
        out.layers.insert("rgba".to_owned(), Arc::new(plane));
        Ok(out)
    }
}
