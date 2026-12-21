// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reformat: gives the image a new frame size, scaling it to fit, to fill,
//! or not at all, and keeping it centred. The CPU reference, the source of
//! truth for the kernel (ADR 0013).
//!
//! Fit scales until the whole image just fits, leaving black bars where the
//! shapes differ. Fill scales until the frame is covered, cropping what
//! spills over. None keeps every pixel its size and pads or crops around the
//! centre; an odd difference puts the extra pixel on the right and the top,
//! as Nuke does, so pixels stay whole. This is Nuke's Reformat set to a box,
//! centred, with black outside, and it lands on the same pixels; the
//! resampling is Transform's (`resample.rs`).
//!
//! The data window is cropped to the new frame, as Nuke's Reformat does
//! unless told to keep the bounding box.
//!
//! Ported from r52Protostar's `reformat.rs`, checked against Nuke Indie
//! 17.1v3 (`tests/nuke/`).

use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, Op, Plane, Rect, Result, Tile, TileId};
use protostar_graph::comp::Format;

use crate::resample::{Affine, Filter, Source, Warp};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resize {
    Fit,
    Fill,
    None,
}

/// Reformat's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct ReformatParams {
    pub width: u32,
    pub height: u32,
    pub resize: Resize,
    pub filter: Filter,
}

impl ReformatParams {
    pub fn from_ctx(ctx: &Ctx<'_>) -> Result<Self> {
        let size = |name: &str| -> Result<u32> {
            let v = ctx.f64(name)?;
            if !(1.0..=16384.0).contains(&v) {
                return Err(ctx.error(format!("{name} is {v}; it goes from 1 to 16384")));
            }
            Ok(v as u32)
        };
        let resize = match ctx.str("resize")? {
            "fill" => Resize::Fill,
            "none" => Resize::None,
            _ => Resize::Fit,
        };
        let filter = ctx.str("filter")?;
        Ok(Self {
            width: size("width")?,
            height: size("height")?,
            resize,
            filter: Filter::named(filter).ok_or_else(|| ctx.error(format!("has no filter {filter}")))?,
        })
    }

    /// How much the image scales, from `w` × `h` to this size.
    #[must_use]
    pub fn scale(&self, w: f64, h: f64) -> f64 {
        let (sx, sy) = (f64::from(self.width) / w, f64::from(self.height) / h);
        match self.resize {
            Resize::Fit => sx.min(sy),
            Resize::Fill => sx.max(sy),
            Resize::None => 1.0,
        }
    }

    /// Maps input positions to output positions, y down: scaled about the
    /// input's centre, which lands on the output's.
    #[must_use]
    pub fn matrix(&self, w: f64, h: f64) -> Affine {
        let (nw, nh) = (f64::from(self.width), f64::from(self.height));
        // Nuke's matrix, y up, then flipped.
        let up = if self.resize == Resize::None {
            Affine::translate(((nw - w) / 2.0).floor(), ((nh - h) / 2.0).floor())
        } else {
            let s = self.scale(w, h);
            Affine::translate(nw / 2.0, nh / 2.0)
                .then_after(Affine::scale(s, s))
                .then_after(Affine::translate(-w / 2.0, -h / 2.0))
        };
        up.y_down(h, nh)
    }
}

pub(crate) fn warp(ctx: &Ctx<'_>, input: &ImageInfo) -> Result<(ReformatParams, Option<Warp>)> {
    let p = ReformatParams::from_ctx(ctx)?;
    let m = p.matrix(f64::from(input.format.width), f64::from(input.format.height));
    let w = if m.is_identity() { None } else { Some(Warp::new(m, p.filter).ok_or_else(|| ctx.error("can't scale"))?) };
    Ok((p, w))
}

#[derive(Debug, Default)]
pub struct Reformat;

impl Op for Reformat {
    fn narrows(&self) -> bool {
        true
    }

    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let input = inputs[0].ok_or_else(|| ctx.error("needs its in input connected"))?;
        let (p, w) = warp(ctx, input)?;
        let mut info = input.clone();
        info.format = Format { width: p.width, height: p.height, aspect: input.format.aspect };
        let window = w.map_or(input.data_window, |w| w.window(input.data_window));
        info.data_window = window.intersect(&Rect::size(p.width, p.height));
        Ok(info)
    }

    fn request(&self, ctx: &Ctx<'_>, region: Rect, _: usize, info: &ImageInfo) -> Rect {
        match warp(ctx, info) {
            Ok((_, Some(w))) => w.source(region),
            _ => region,
        }
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let input = inputs[0].as_ref().ok_or_else(|| ctx.error("needs its in input connected"))?;
        let (_, w) = warp(ctx, &input.info)?;
        let mut out = Tile::default();
        let r = tile.rect();
        for l in &info.layers {
            let Some(w) = &w else {
                out.layers.insert(l.name.clone(), input.plane(&l.name, tile));
                continue;
            };
            let px = w.render(&Source::gather(input, &l.name, w.source(r)), r);
            let mut plane = Plane::zero();
            let width = r.width() as usize;
            for y in r.y0..r.y1 {
                for x in r.x0..r.x1 {
                    plane.px[Plane::index(tile, x, y)] = px[(y - r.y0) as usize * width + (x - r.x0) as usize];
                }
            }
            out.layers.insert(l.name.clone(), Arc::new(plane));
        }
        Ok(out)
    }
}
