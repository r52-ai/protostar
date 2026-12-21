// SPDX-License-Identifier: MIT OR Apache-2.0
//! TimeOffset: everything coming in happens some frames later, or earlier.
//! The pixels are the input's own, of another frame: at frame `f` the
//! output is the input at `f − frames`.

use protostar_engine::{Ctx, ImageInfo, Input, Op, Result, Tile, TileId};

#[derive(Debug, Default)]
pub struct TimeOffset;

impl TimeOffset {
    fn frames(ctx: &Ctx<'_>) -> f64 {
        ctx.f64("frames").unwrap_or(0.0)
    }
}

impl Op for TimeOffset {
    fn narrows(&self) -> bool {
        true
    }

    fn input_frame(&self, ctx: &Ctx<'_>, _: usize) -> f64 {
        ctx.source_frame - Self::frames(ctx)
    }

    fn frame_range(&self, ctx: &Ctx<'_>, input: Option<[f64; 2]>) -> Result<Option<[f64; 2]>> {
        let later = ctx.frame - ctx.source_frame + Self::frames(ctx);
        Ok(input.map(|r| r.map(|f| f + later)))
    }

    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        inputs[0].cloned().ok_or_else(|| ctx.error("needs its in input connected"))
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        crate::pass_through(ctx, info, tile, inputs)
    }
}
