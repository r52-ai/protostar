// SPDX-License-Identifier: MIT OR Apache-2.0
//! InvertAlpha: turns a whole matte inside out (ADR 0067). The CPU
//! reference, the source of truth for the kernel (ADR 0013).
//!
//! ```text
//! q   = 1 − alpha          alpha from the input's rgba
//! out = [q, q, q, q]
//! ```
//!
//! Nothing is clamped, as in MatteOp's Invert: a matte above 1 goes below
//! 0. The result is one `rgba` layer, whatever layers the input has, and
//! its red, green and blue are the alpha's inverse too, so it reads the
//! same as a matte and as a mask.
//!
//! The data window covers the whole format as well as the input's: past the
//! input's window, where alpha is 0, the inverse is 1.

use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, LayerInfo, Op, Result, Tile, TileId};

use crate::matte_op::MatteOpKind;
use crate::painted;

/// One output value: what is left of 1.
#[inline]
#[must_use]
pub fn invert_alpha(alpha: f32) -> f32 {
    MatteOpKind::Invert.apply(alpha, 0.0)
}

/// The input's alpha slot in its `rgba` layer.
///
/// # Errors
/// When the input has no `rgba.a`.
pub fn alpha_slot(ctx: &Ctx<'_>, input: &ImageInfo) -> Result<usize> {
    input.layer("rgba").and_then(|l| l.slot("a")).ok_or_else(|| ctx.error("needs rgba.a in its in input"))
}

#[derive(Debug, Default)]
pub struct InvertAlpha;

impl Op for InvertAlpha {
    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let input = inputs[0].ok_or_else(|| ctx.error("needs its in input connected"))?;
        alpha_slot(ctx, input)?;
        let mut info = input.clone();
        info.layers = vec![LayerInfo::rgba()];
        info.data_window = info.data_window.union(&info.format_rect());
        Ok(info)
    }

    fn render(&self, ctx: &Ctx<'_>, _: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let input = inputs[0].as_ref().ok_or_else(|| ctx.error("needs its in input connected"))?;
        let slot = alpha_slot(ctx, &input.info)?;
        let mut out = Tile::default();
        let plane = painted(tile, |x, y| [invert_alpha(input.pixel("rgba", x, y)[slot]); 4]);
        out.layers.insert("rgba".to_owned(), Arc::new(plane));
        Ok(out)
    }
}
