// SPDX-License-Identifier: MIT OR Apache-2.0
//! Erode: moves a matte's edge in (a positive size) or out (a negative
//! one), by whole pixels and fractions of one. The CPU reference, the
//! source of truth for the kernel (ADR 0013).
//!
//! Each output pixel looks at a square window around it. Pixels within
//! `n`, the whole part of the size, of it count fully; the ring of pixels
//! one further counts by `f`, the fractional part, in each direction, so a
//! corner of that ring counts by `f × f`. A pixel `v` counting by `w` takes
//! part as if blended `w` of the way from white to itself:
//!
//! ```text
//! erode:  out = min over the window of 1 − w × (1 − v)
//! dilate: out = max over the window of w × v
//! ```
//!
//! At a whole size every weight is 1, and this is the plain minimum (or
//! maximum) over a square of side `2n + 1`. This is Nuke's Erode (filter)
//! with its box filter, found by sampling it (`tests/nuke.json`). Every
//! channel of every layer changes alike: a matte holds the same value in
//! all four. As in Nuke, past the data window its edge pixels repeat, so a
//! matte filling the frame isn't eaten in from the frame's edge; dilating
//! grows the window by the size, rounded up, though not past the format
//! when it started inside it.

use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, Op, Plane, Rect, Result, Tile, TileId};

use crate::blur::{grown, repeat_edge};

/// The whole part of `|size|`, its fraction, and how far the window
/// reaches: `n`, or `n + 1` when there is a fraction.
#[must_use]
pub fn reach(size: f32) -> (i32, f32, i32) {
    let a = size.abs();
    let n = a.floor();
    let f = a - n;
    let n = n as i32;
    (n, f, if f > 0.0 { n + 1 } else { n })
}

/// The weight of the pixel `k` from the centre, along one direction.
#[must_use]
pub fn weight(k: i32, n: i32, f: f32) -> f32 {
    if k.abs() <= n { 1.0 } else { f }
}

/// One output value from the window: `at(dx, dy)` gives the input there.
#[must_use]
pub fn erode_at(size: f32, at: impl Fn(i32, i32) -> f32) -> f32 {
    let (n, f, r) = reach(size);
    let erode = size > 0.0;
    let mut out = if erode { f32::INFINITY } else { f32::NEG_INFINITY };
    for dy in -r..=r {
        for dx in -r..=r {
            let w = weight(dx, n, f) * weight(dy, n, f);
            let v = at(dx, dy);
            out = if erode { out.min(1.0 - w * (1.0 - v)) } else { out.max(w * v) };
        }
    }
    out
}

#[derive(Debug, Default)]
pub struct Erode;

impl Op for Erode {
    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let mut info = inputs[0].cloned().ok_or_else(|| ctx.error("needs its in input connected"))?;
        let size = ctx.f32("size")?;
        if size < 0.0 {
            let (_, _, r) = reach(size);
            info.data_window = grown(info.data_window, info.format_rect(), r, r);
        }
        Ok(info)
    }

    fn request(&self, ctx: &Ctx<'_>, region: Rect, _: usize, _: &ImageInfo) -> Rect {
        let (_, _, r) = reach(ctx.f32("size").unwrap_or(0.0));
        region.expand(r, r)
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let size = ctx.f32("size")?;
        let input = inputs[0].as_ref().ok_or_else(|| ctx.error("needs its in input connected"))?;
        let window = input.info.data_window;
        let rect = tile.rect();
        let mut out = Tile::default();
        for l in &info.layers {
            let at = |x: i32, y: i32| repeat_edge(window, x, y).map_or([0.0; 4], |(x, y)| input.pixel(&l.name, x, y));
            let mut plane = Plane::zero();
            if size == 0.0 {
                plane = (*input.plane(&l.name, tile)).clone();
            } else {
                for y in rect.y0..rect.y1 {
                    for x in rect.x0..rect.x1 {
                        let px = &mut plane.px[Plane::index(tile, x, y)];
                        for (s, v) in px.iter_mut().enumerate() {
                            *v = erode_at(size, |dx, dy| at(x + dx, y + dy)[s]);
                        }
                    }
                }
            }
            out.layers.insert(l.name.clone(), Arc::new(plane));
        }
        Ok(out)
    }
}
