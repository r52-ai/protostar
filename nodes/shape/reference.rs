// SPDX-License-Identifier: MIT OR Apache-2.0
//! Shape: a rectangle or an ellipse, filled or as a line, over the comp's
//! format. The CPU reference, the source of truth for the kernel (ADR 0013).
//!
//! `d` is the distance from a pixel's centre to the edge, below 0 inside,
//! found in the shape's own axes:
//!
//! ```text
//! rectangle  q = |p| − half + r      d = |max(q, 0)| + min(max(q.x, q.y), 0) − r
//! ellipse    n = |p / half|          d = n (n − 1) / |p / half²|
//!            t = min(softness / least half, 1)
//!            d = d + t ((n − 1) least half − d)
//! border b   d = |d + b/2| − b/2
//! c          = clamp(1/2 − d / (1 + softness), 0, 1)
//! a          = colour alpha × (c + min(softness, 1) (c² (3 − 2c) − c))
//! out        = (colour × a, a)
//! ```
//!
//! The ellipse's distance is the first-order one: exact on the edge, and
//! close to it nearby, which is all an edge one pixel wide needs. A wide fade
//! reaches further, where that distance has a crease, so the softer the
//! ellipse the more its fade follows the ellipse itself. A soft edge eases in
//! and out; a hard one is the pixel's coverage. Colour comes out
//! premultiplied.

use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, Op, Result, Tile, TileId};

/// Shape's settings at one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeParams {
    pub ellipse: bool,
    /// The middle, in pixels from the frame's top left.
    pub centre: [f32; 2],
    pub half: [f32; 2],
    /// The sine and cosine of the turn.
    pub turn: [f32; 2],
    pub corner: f32,
    pub softness: f32,
    pub border: f32,
    pub colour: [f32; 4],
}

impl ShapeParams {
    /// # Errors
    /// When a setting doesn't read.
    pub fn from_ctx(ctx: &Ctx<'_>) -> Result<Self> {
        let pair = |name: &str| -> Result<[f32; 2]> {
            let n = ctx.numbers(name)?;
            Ok([0, 1].map(|i| n.get(i).copied().unwrap_or(0.0) as f32))
        };
        let (at, size) = (pair("position")?, pair("size")?);
        let half = size.map(|v| (v / 2.0).max(0.0));
        let turn = ctx.f64("rotate")?.to_radians();
        Ok(Self {
            ellipse: ctx.str("shape")? == "ellipse",
            centre: [ctx.format.width as f32 / 2.0 + at[0], ctx.format.height as f32 / 2.0 + at[1]],
            half,
            turn: [turn.sin() as f32, turn.cos() as f32],
            corner: ctx.f32("corner")?.clamp(0.0, half[0].min(half[1])),
            softness: ctx.f32("softness")?.max(0.0),
            border: ctx.f32("border")?.max(0.0),
            colour: ctx.rgba("colour")?,
        })
    }

    /// What the kernel takes, in its order.
    #[must_use]
    pub fn packed(&self) -> Vec<[f32; 4]> {
        vec![
            [self.centre[0], self.centre[1], self.half[0], self.half[1]],
            [self.turn[0], self.turn[1], self.corner, self.softness],
            [self.border, f32::from(u8::from(self.ellipse)), 0.0, 0.0],
            self.colour,
        ]
    }

    #[must_use]
    pub fn at(&self, x: i32, y: i32) -> [f32; 4] {
        if self.half[0] <= 0.0 || self.half[1] <= 0.0 {
            return [0.0; 4];
        }
        let q = [x as f32 + 0.5 - self.centre[0], y as f32 + 0.5 - self.centre[1]];
        let [s, c] = self.turn;
        // Counter-clockwise on screen, with y down.
        let p = [c * q[0] - s * q[1], s * q[0] + c * q[1]];
        let mut d = if self.ellipse {
            let a = [p[0] / self.half[0], p[1] / self.half[1]];
            let b = [a[0] / self.half[0], a[1] / self.half[1]];
            let n = (a[0] * a[0] + a[1] * a[1]).sqrt();
            let g = (b[0] * b[0] + b[1] * b[1]).sqrt();
            let least = self.half[0].min(self.half[1]);
            let near = if g > 1e-12 { n * (n - 1.0) / g } else { -least };
            near + (self.softness / least).min(1.0) * ((n - 1.0) * least - near)
        } else {
            let e = [0, 1].map(|i: usize| p[i].abs() - self.half[i] + self.corner);
            let o = [e[0].max(0.0), e[1].max(0.0)];
            (o[0] * o[0] + o[1] * o[1]).sqrt() + e[0].max(e[1]).min(0.0) - self.corner
        };
        if self.border > 0.0 {
            d = (d + self.border / 2.0).abs() - self.border / 2.0;
        }
        let c = (0.5 - d / (1.0 + self.softness)).clamp(0.0, 1.0);
        let a = self.colour[3] * (c + self.softness.min(1.0) * (c * c * (3.0 - 2.0 * c) - c));
        [self.colour[0] * a, self.colour[1] * a, self.colour[2] * a, a]
    }
}

#[derive(Debug, Default)]
pub struct Shape;

impl Op for Shape {
    fn info(&self, ctx: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        Ok(crate::generated(ctx))
    }

    fn render(&self, ctx: &Ctx<'_>, _: &ImageInfo, tile: TileId, _: &[Option<Input>]) -> Result<Tile> {
        let p = ShapeParams::from_ctx(ctx)?;
        let mut out = Tile::default();
        out.layers.insert("rgba".to_owned(), Arc::new(crate::painted(tile, |x, y| p.at(x, y))));
        Ok(out)
    }
}
