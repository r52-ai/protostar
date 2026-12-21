// SPDX-License-Identifier: MIT OR Apache-2.0
//! EdgeBlur: softens a matte along its edges, and leaves its solid core and
//! its clear background as they are. The CPU reference, the source of truth
//! for the kernel (ADR 0013).
//!
//! The matte `a` is blurred, `b`, with one of Nuke's four filters, its own
//! size across and down (`crate::blur`). How much of the blur each pixel
//! takes is the edge amount `e`, which is 1 where the blurred matte is
//! half way and falls to 0 where it is solid or clear:
//!
//! ```text
//! b   = blur of a
//! e   = (4 b (1 − b)) ^ (1 / edge width)      b clamped to 0..1
//! out = a + e × (b − a)
//! ```
//!
//! This is Nuke's EdgeBlur with the matte as its own control channel, its
//! `edge_mult` our edge width, found by sampling it (`tests/nuke.json`).
//! As in Nuke, past the data window the edge pixels repeat, and the window
//! grows by the blur's reach, though not past the format when it started
//! inside it. Every channel of every layer changes alike.

use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, Op, Plane, Rect, Result, Tile, TileId};

use crate::blur::{Filter, blur, grown, repeat_edge, weights};

/// The settings, read once.
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeBlurParams {
    /// The weights across and down, from the centre out.
    pub kx: Vec<f32>,
    pub ky: Vec<f32>,
    pub edge_width: f32,
}

impl EdgeBlurParams {
    /// # Errors
    /// When a setting doesn't read.
    pub fn from_ctx(ctx: &Ctx<'_>) -> Result<Self> {
        let size = ctx.numbers("size")?;
        let filter = Filter::parse(ctx.str("filter")?).ok_or_else(|| ctx.error("has an unknown filter"))?;
        let along = |i: usize| weights(filter, size.get(i).copied().unwrap_or(0.0) as f32);
        Ok(Self { kx: along(0), ky: along(1), edge_width: ctx.f32("edge_width")? })
    }

    /// How far the blur reaches, across and down.
    #[must_use]
    pub fn reach(&self) -> (i32, i32) {
        (self.kx.len() as i32 - 1, self.ky.len() as i32 - 1)
    }

    #[must_use]
    pub fn blurs(&self) -> bool {
        self.reach() != (0, 0)
    }
}

/// The edge amount for the blurred matte `b`.
#[must_use]
pub fn edge(b: f32, edge_width: f32) -> f32 {
    let b = b.clamp(0.0, 1.0);
    (4.0 * b * (1.0 - b)).powf(1.0 / edge_width.max(1e-3))
}

/// One output value, the 2D sum written out: `at(dx, dy)` gives the matte
/// there. The node gets the same, a row at a time.
#[must_use]
pub fn edge_blur_at(p: &EdgeBlurParams, at: impl Fn(i32, i32) -> f32) -> f32 {
    let (rx, ry) = p.reach();
    let mut b = 0.0;
    for dy in -ry..=ry {
        let mut row = 0.0;
        for dx in -rx..=rx {
            row += p.kx[dx.unsigned_abs() as usize] * at(dx, dy);
        }
        b += p.ky[dy.unsigned_abs() as usize] * row;
    }
    let a = at(0, 0);
    a + edge(b, p.edge_width) * (b - a)
}

#[derive(Debug, Default)]
pub struct EdgeBlur;

impl Op for EdgeBlur {
    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let mut info = inputs[0].cloned().ok_or_else(|| ctx.error("needs its in input connected"))?;
        let (rx, ry) = EdgeBlurParams::from_ctx(ctx)?.reach();
        info.data_window = grown(info.data_window, info.format_rect(), rx, ry);
        Ok(info)
    }

    fn request(&self, ctx: &Ctx<'_>, region: Rect, _: usize, _: &ImageInfo) -> Rect {
        let (rx, ry) = EdgeBlurParams::from_ctx(ctx).map_or((0, 0), |p| p.reach());
        region.expand(rx, ry)
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let p = EdgeBlurParams::from_ctx(ctx)?;
        let input = inputs[0].as_ref().ok_or_else(|| ctx.error("needs its in input connected"))?;
        let window = input.info.data_window;
        let rect = tile.rect();
        let mut out = Tile::default();
        for l in &info.layers {
            let at = |x: i32, y: i32| repeat_edge(window, x, y).map_or([0.0; 4], |(x, y)| input.pixel(&l.name, x, y));
            let mut plane = Plane::zero();
            if p.blurs() {
                let blurred = blur(&p.kx, &p.ky, rect, at);
                let w = rect.width() as usize;
                for y in rect.y0..rect.y1 {
                    for x in rect.x0..rect.x1 {
                        let b = blurred[(y - rect.y0) as usize * w + (x - rect.x0) as usize];
                        let a = at(x, y);
                        plane.px[Plane::index(tile, x, y)] =
                            std::array::from_fn(|s| a[s] + edge(b[s], p.edge_width) * (b[s] - a[s]));
                    }
                }
            } else {
                plane = (*input.plane(&l.name, tile)).clone();
            }
            out.layers.insert(l.name.clone(), Arc::new(plane));
        }
        Ok(out)
    }
}
