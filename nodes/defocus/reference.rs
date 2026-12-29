// SPDX-License-Identifier: MIT OR Apache-2.0
//! Defocus: a lens out of focus, every point of light a disc. The CPU
//! reference, the source of truth for the kernel (ADR 0013).
//!
//! With `mode` at `even` every disc has the radius `size`. With `depth` the
//! radius follows a thin lens's, from the distance z of each pixel:
//!
//! ```text
//! r(z) = min(size × |z − focus| / z, maximum)
//! ```
//!
//! which is 0 at the focus distance and `size` infinitely far away. A z of
//! 0, below it, or not a number, which renders use for "nothing here",
//! counts as infinitely far.
//!
//! Each pixel p gathers the pixels q whose disc covers it. A disc spreads
//! its light over its area, so q counts for `1 / area`, and the sum is
//! divided by the weights' sum, which keeps a flat area flat:
//!
//! ```text
//! w(q) = clamp(r − |p − q| + ½, 0, 1) / max(r + ½, π (r² + 1/12))
//! r    = min(r(q), r(p)) where q is behind p, else r(q)
//! ```
//!
//! The last line keeps a blurred background from spreading over something
//! sharp in front of it. Past the data window the edge pixels repeat.
//!
//! One image can't hold what is hidden behind a foreground, so a very
//! blurred foreground over a sharp background keeps a harder edge than a
//! lens gives; defocus the two apart and merge them.

use std::sync::{Arc, OnceLock};

#[path = "aperture.rs"]
mod aperture;
pub use aperture::Aperture;

use protostar_engine::{Ctx, ImageInfo, Input, LayerSet, Op, Plane, Rect, Result, Tile, TileId};

use crate::blur::{grown, repeat_edge};

/// Defocus's settings at one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DefocusParams {
    pub by_depth: bool,
    pub size: f32,
    pub focus: f32,
    pub maximum: f32,
}

/// Infinitely far, as a number a depth comparison can hold.
pub const FAR: f32 = 1e30;

impl DefocusParams {
    /// # Errors
    /// When a setting doesn't read.
    pub fn from_ctx(ctx: &Ctx<'_>) -> Result<Self> {
        Ok(Self {
            by_depth: ctx.str("mode")? == "depth",
            size: ctx.f32("size")?,
            focus: ctx.f32("focus")?,
            maximum: ctx.f32("maximum")?,
        })
    }

    /// A pixel's distance, "nothing here" made far away.
    #[must_use]
    pub fn distance(z: f32) -> f32 {
        if z > 0.0 && z < FAR { z } else { FAR }
    }

    /// The disc's radius at distance `z`.
    #[must_use]
    pub fn radius(&self, z: f32) -> f32 {
        if self.by_depth { (self.size * (1.0 - self.focus / z).abs()).min(self.maximum) } else { self.size }
    }

    /// How far a pixel's light can go, in whole pixels.
    #[must_use]
    pub fn reach(&self) -> i32 {
        let r = if self.by_depth && self.size > 0.0 { self.maximum } else { self.size };
        if r > 0.0 { (r + 0.5).ceil() as i32 - 1 } else { 0 }
    }
}

/// How much a pixel `d` away with a disc of radius `r` counts.
#[must_use]
pub fn weight(r: f32, d: f32) -> f32 {
    aperture::weight_with_area(std::f32::consts::PI, r, d)
}

/// The slot of the depth in `info`'s layer `name`: its `z`, or its first
/// channel.
///
/// # Errors
/// When the layer isn't there.
pub fn depth_slot(ctx: &Ctx<'_>, info: &ImageInfo, name: &str) -> Result<usize> {
    let l = info.layer(name).ok_or_else(|| {
        ctx.error(format!("needs a depth layer to defocus by depth: it {}", crate::no_layer(info, name)))
    })?;
    Ok(l.slot("z").unwrap_or(0))
}

/// The image with the depth: its own input when connected, else the main.
fn depth_of<T>(inputs: &[Option<T>]) -> Option<&T> {
    inputs.get(1).and_then(Option::as_ref).or_else(|| inputs.first().and_then(Option::as_ref))
}

#[derive(Debug, Default)]
pub struct Defocus {
    // Only a frame-specific operation can cache a kernel. The registry
    // instance must never carry settings across frames or requests.
    prepared: Option<OnceLock<aperture::Kernel>>,
}

impl Op for Defocus {
    fn prepare_frame(&self, _: &Ctx<'_>) -> Result<Option<Arc<dyn Op>>> {
        Ok(Some(Arc::new(Self { prepared: Some(OnceLock::new()) })))
    }

    fn narrows(&self) -> bool {
        true
    }

    fn input_layers(&self, ctx: &Ctx<'_>, layers: &LayerSet, input: usize, _: &ImageInfo) -> LayerSet {
        let mut l = if input == 0 { layers.clone() } else { LayerSet::new() };
        if layers.contains(ctx.str("layer").unwrap_or_default()) && ctx.str("mode").is_ok_and(|m| m == "depth") {
            l.extend(ctx.str("depth_layer").map(String::from));
        }
        l
    }

    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let mut info = crate::with_layer(ctx, inputs[0], ctx.str("layer")?)?;
        let p = DefocusParams::from_ctx(ctx)?;
        if p.by_depth
            && let Some(d) = depth_of(inputs)
        {
            depth_slot(ctx, d, ctx.str("depth_layer")?)?;
        }
        let r = p.reach();
        info.data_window = grown(info.data_window, info.format_rect(), r, r);
        Ok(info)
    }

    fn request(&self, ctx: &Ctx<'_>, region: Rect, _: usize, _: &ImageInfo) -> Rect {
        let r = DefocusParams::from_ctx(ctx).map_or(0, |p| p.reach());
        region.expand(r, r)
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let layer = ctx.str("layer")?;
        let mut out = Tile::default();
        if info.layer(layer).is_none() {
            return Ok(out); // not asked for: the others pass through
        }
        let p = DefocusParams::from_ctx(ctx)?;
        let input = inputs[0].as_ref().ok_or_else(|| ctx.error("needs its in input connected"))?;
        let reach = p.reach();
        if reach == 0 {
            out.layers.insert(layer.to_owned(), input.plane(layer, tile));
            return Ok(out);
        }
        let name = ctx.str("depth_layer")?;
        let depth = match depth_of(inputs) {
            Some(d) if p.by_depth => Some((d, depth_slot(ctx, &d.info, name)?)),
            _ => None,
        };

        let aperture = Aperture::from_ctx(ctx)?;
        let local = OnceLock::new();
        let kernel = self.prepared.as_ref().unwrap_or(&local).get_or_init(|| aperture.kernel(p));
        // The colour, distance and radius of everything in reach.
        let area = tile.rect().intersect(&info.data_window);
        let mut plane = Plane::zero();
        let around = area.expand(reach, reach);
        let w = around.width() as usize;
        let mut near: Vec<([f32; 4], f32, f32)> = Vec::with_capacity(w * around.height() as usize);
        for y in around.y0..around.y1 {
            for x in around.x0..around.x1 {
                let c = repeat_edge(input.info.data_window, x, y).map_or([0.0; 4], |(x, y)| input.pixel(layer, x, y));
                let z = match depth {
                    Some((d, slot)) => {
                        let z = repeat_edge(d.info.data_window, x, y).map_or(0.0, |(x, y)| d.pixel(name, x, y)[slot]);
                        DefocusParams::distance(z)
                    }
                    None => FAR,
                };
                near.push((c, z, p.radius(z)));
            }
        }
        for y in area.y0..area.y1 {
            for x in area.x0..area.x1 {
                let i = (y - around.y0) as usize * w + (x - around.x0) as usize;
                let (_, zp, rp) = near[i];
                let (mut sum, mut total) = ([0.0f32; 4], 0.0f32);
                for t in &kernel.taps {
                    let j = (i as isize + t.dy as isize * w as isize + t.dx as isize) as usize;
                    let (c, zq, rq) = near[j];
                    let v = if p.by_depth {
                        let r = if zq > zp { rq.min(rp) } else { rq };
                        if t.d >= r + 0.5 {
                            continue;
                        }
                        aperture::weight_with_area(kernel.area, r, t.d)
                    } else {
                        t.weight
                    };
                    for s in 0..4 {
                        sum[s] += v * c[s];
                    }
                    total += v;
                }
                // Its own disc always covers a pixel, so total is above 0.
                plane.px[Plane::index(tile, x, y)] = sum.map(|v| v / total);
            }
        }
        out.layers.insert(layer.to_owned(), Arc::new(plane));
        Ok(out)
    }
}
