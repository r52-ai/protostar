// SPDX-License-Identifier: MIT OR Apache-2.0
//! Transform: moves, turns, scales and skews the image about a centre. The
//! CPU reference, the source of truth for the kernel (ADR 0013).
//!
//! The settings and their order are Nuke's Transform's (scale, skew x, skew
//! y, rotate, then move, about the centre), so the same numbers give the
//! same pixels; `resample.rs` does the filtering. Rotate, scale and skew
//! mean what they mean in Nuke. Move and centre are in the engine's
//! coordinates, y down the screen, and the centre is measured from the
//! frame's centre, so its default follows the frame: a Nuke value is
//! flipped on the way in (data model, Coordinates).
//!
//! Every layer moves together, so a matte stays lined up with its beauty.
//! The format stays; the data window follows the image, as Nuke's bounding
//! box does, so a later Transform can bring back what moved off the frame.
//! Mix and the mask blend the moved image with the unmoved one.
//!
//! Ported from r52Protostar's `transform.rs`, checked against Nuke Indie
//! 17.1v3 (`tests/nuke/`).

use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, LayerSet, Op, Plane, Rect, Result, Tile, TileId};

use crate::resample::{Affine, Filter, Source, Warp};

/// Transform's settings at one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct TransformParams {
    /// Pixels: right, and down the screen.
    pub translate: [f64; 2],
    /// Degrees, counter-clockwise on screen.
    pub rotate: f64,
    pub scale: [f64; 2],
    /// Nuke's skewX: x moves by this much per pixel up.
    pub skew_x: f64,
    /// Nuke's skewY: y moves up by this much per pixel right.
    pub skew_y: f64,
    /// The pivot, in pixels from the frame's centre, y down.
    pub center: [f64; 2],
    pub filter: Filter,
}

impl Default for TransformParams {
    fn default() -> Self {
        Self {
            translate: [0.0; 2],
            rotate: 0.0,
            scale: [1.0; 2],
            skew_x: 0.0,
            skew_y: 0.0,
            center: [0.0; 2],
            filter: Filter::Cubic,
        }
    }
}

impl TransformParams {
    pub fn from_ctx(ctx: &Ctx<'_>) -> Result<Self> {
        let pair = |name: &str| -> Result<[f64; 2]> {
            match ctx.numbers(name)?[..] {
                [v] => Ok([v, v]),
                [x, y] => Ok([x, y]),
                _ => Err(ctx.error(format!("{name} needs two numbers"))),
            }
        };
        let filter = ctx.str("filter")?;
        Ok(Self {
            translate: pair("translate")?,
            rotate: ctx.f64("rotate")?,
            scale: pair("scale")?,
            skew_x: ctx.f64("skew_x")?,
            skew_y: ctx.f64("skew_y")?,
            center: pair("center")?,
            filter: Filter::named(filter).ok_or_else(|| ctx.error(format!("has no filter {filter}")))?,
        })
    }

    /// Maps input positions to output positions in a frame `width` ×
    /// `height`, y down.
    #[must_use]
    pub fn matrix(&self, width: f64, height: f64) -> Affine {
        // Nuke's matrix, y up, then flipped.
        let (cx, cy) = (width / 2.0 + self.center[0], height / 2.0 - self.center[1]);
        let (mx, my) = (self.translate[0], -self.translate[1]);
        Affine::translate(cx + mx, cy + my)
            .then_after(Affine::rotate(self.rotate))
            .then_after(Affine::skew(0.0, self.skew_y))
            .then_after(Affine::skew(self.skew_x, 0.0))
            .then_after(Affine::scale(self.scale[0], self.scale[1]))
            .then_after(Affine::translate(-cx, -cy))
            .y_down(height, height)
    }
}

/// What a Transform does at one frame.
pub(crate) enum Plan {
    /// Nothing moves.
    Same,
    /// The image is squashed flat: nothing is left.
    Gone,
    Warp(Warp),
}

pub(crate) fn plan(ctx: &Ctx<'_>, input: &ImageInfo) -> Result<Plan> {
    let p = TransformParams::from_ctx(ctx)?;
    let m = p.matrix(f64::from(input.format.width), f64::from(input.format.height));
    if m.is_identity() {
        return Ok(Plan::Same);
    }
    Ok(Warp::new(m, p.filter).map_or(Plan::Gone, Plan::Warp))
}

/// Whether the unmoved image shows through anywhere.
fn blends(ctx: &Ctx<'_>, has_mask: bool) -> Result<bool> {
    Ok(has_mask || ctx.f32("mix")? < 1.0)
}

#[derive(Debug, Default)]
pub struct Transform;

impl Op for Transform {
    fn narrows(&self) -> bool {
        true
    }

    /// The mask is read for its `rgba` alpha.
    fn input_layers(&self, _: &Ctx<'_>, layers: &LayerSet, input: usize, _: &ImageInfo) -> LayerSet {
        if input == 0 { layers.clone() } else { LayerSet::from(["rgba".to_owned()]) }
    }

    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let input = inputs[0].ok_or_else(|| ctx.error("needs its in input connected"))?;
        let mut info = input.clone();
        let moved = match plan(ctx, input)? {
            Plan::Same => return Ok(info),
            Plan::Gone => Rect::EMPTY,
            Plan::Warp(w) => w.window(input.data_window),
        };
        let has_mask = inputs.get(1).copied().flatten().is_some();
        info.data_window = if blends(ctx, has_mask)? { moved.union(&input.data_window) } else { moved };
        Ok(info)
    }

    fn request(&self, ctx: &Ctx<'_>, region: Rect, input: usize, info: &ImageInfo) -> Rect {
        if input != 0 {
            return region;
        }
        match plan(ctx, info) {
            Ok(Plan::Warp(w)) => w.source(region).union(&region),
            _ => region,
        }
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let input = inputs[0].as_ref().ok_or_else(|| ctx.error("needs its in input connected"))?;
        let mask = inputs.get(1).and_then(Option::as_ref);
        let mut out = Tile::default();
        let plan = plan(ctx, &input.info)?;
        if let Plan::Same = plan {
            for l in &info.layers {
                out.layers.insert(l.name.clone(), input.plane(&l.name, tile));
            }
            return Ok(out);
        }
        let mix = ctx.f32("mix")?.clamp(0.0, 1.0);
        let r = tile.rect();
        for l in &info.layers {
            let moved = match &plan {
                Plan::Warp(w) => w.render(&Source::gather(input, &l.name, w.source(r)), r),
                _ => vec![[0.0; 4]; r.width() as usize * r.height() as usize],
            };
            let mut plane = Plane::zero();
            let before = input.plane(&l.name, tile);
            let w = r.width() as usize;
            for y in r.y0..r.y1 {
                for x in r.x0..r.x1 {
                    let i = Plane::index(tile, x, y);
                    let v = moved[(y - r.y0) as usize * w + (x - r.x0) as usize];
                    let mut m = mix;
                    if let Some(mask) = mask {
                        m *= mask.pixel("rgba", x, y)[3].clamp(0.0, 1.0);
                    }
                    let old = before.px[i];
                    plane.px[i] = if m == 1.0 { v } else { std::array::from_fn(|s| old[s] + (v[s] - old[s]) * m) };
                }
            }
            out.layers.insert(l.name.clone(), Arc::new(plane));
        }
        Ok(out)
    }
}
