// SPDX-License-Identifier: MIT OR Apache-2.0
//! Ramp: one colour changing to another, along a line or out from a point,
//! over the comp's format. The CPU reference, the source of truth for the
//! kernel (ADR 0013).
//!
//! ```text
//! linear   t = (p − start) · (end − start) / |end − start|²
//! radial   t = |p − start| / |end − start|
//! smooth   t = t² (3 − 2t)
//! out      = start colour + t × (end colour − start colour)
//! ```
//!
//! `p` is the pixel's centre and `t` is held to 0..1. With Start and End at
//! one place everything is past the end.

use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, Op, Result, Tile, TileId};

/// Ramp's settings at one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RampParams {
    pub radial: bool,
    pub smooth: bool,
    pub start: [f32; 2],
    pub end: [f32; 2],
    pub colours: [[f32; 4]; 2],
}

impl RampParams {
    /// # Errors
    /// When a setting doesn't read.
    pub fn from_ctx(ctx: &Ctx<'_>) -> Result<Self> {
        let point = |name: &str| -> Result<[f32; 2]> {
            let n = ctx.numbers(name)?;
            Ok([0, 1].map(|i| n.get(i).copied().unwrap_or(0.0) as f32))
        };
        Ok(Self {
            radial: ctx.str("shape")? == "radial",
            smooth: ctx.str("ease")? == "smooth",
            start: point("start")?,
            end: point("end")?,
            colours: [ctx.rgba("start_colour")?, ctx.rgba("end_colour")?],
        })
    }

    #[must_use]
    pub fn at(&self, x: i32, y: i32) -> [f32; 4] {
        let d = [self.end[0] - self.start[0], self.end[1] - self.start[1]];
        let p = [x as f32 + 0.5 - self.start[0], y as f32 + 0.5 - self.start[1]];
        let long = d[0] * d[0] + d[1] * d[1];
        let t = if long <= 0.0 {
            1.0
        } else if self.radial {
            ((p[0] * p[0] + p[1] * p[1]) / long).sqrt()
        } else {
            (p[0] * d[0] + p[1] * d[1]) / long
        };
        let t = t.clamp(0.0, 1.0);
        let t = if self.smooth { t * t * (3.0 - 2.0 * t) } else { t };
        let [a, b] = self.colours;
        std::array::from_fn(|s| a[s] + t * (b[s] - a[s]))
    }
}

#[derive(Debug, Default)]
pub struct Ramp;

impl Op for Ramp {
    fn info(&self, ctx: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        Ok(crate::generated(ctx))
    }

    fn render(&self, ctx: &Ctx<'_>, _: &ImageInfo, tile: TileId, _: &[Option<Input>]) -> Result<Tile> {
        let p = RampParams::from_ctx(ctx)?;
        let mut out = Tile::default();
        out.layers.insert("rgba".to_owned(), Arc::new(crate::painted(tile, |x, y| p.at(x, y))));
        Ok(out)
    }
}
