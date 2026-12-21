// SPDX-License-Identifier: MIT OR Apache-2.0
//! FrameHold: one frame of what comes in, held. With a step, time moves in
//! jumps instead: every frame shows the last step's, counted from `frame`.
//!
//! ```text
//! step 0    in at `frame`
//! step n    in at frame + n × floor((f − frame) / n)
//! ```

use protostar_engine::{Ctx, ImageInfo, Input, Op, Result, Tile, TileId};

/// The frame held at frame `f`.
#[must_use]
pub fn held(f: f64, frame: f64, step: f64) -> f64 {
    if step >= 1.0 { frame + step * ((f - frame) / step).floor() } else { frame }
}

#[derive(Debug, Default)]
pub struct FrameHold;

impl Op for FrameHold {
    fn narrows(&self) -> bool {
        true
    }

    fn input_frame(&self, ctx: &Ctx<'_>, _: usize) -> f64 {
        let n = |p: &str| ctx.f64(p).unwrap_or(0.0);
        held(ctx.source_frame, n("frame"), n("step"))
    }

    /// Held, a frame covers any range, as a still does.
    fn frame_range(&self, ctx: &Ctx<'_>, input: Option<[f64; 2]>) -> Result<Option<[f64; 2]>> {
        if ctx.f64("step")? < 1.0 {
            return Ok(None);
        }
        let offset = ctx.frame - ctx.source_frame;
        Ok(input.map(|r| r.map(|f| f + offset)))
    }

    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        inputs[0].cloned().ok_or_else(|| ctx.error("needs its in input connected"))
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        crate::pass_through(ctx, info, tile, inputs)
    }
}
