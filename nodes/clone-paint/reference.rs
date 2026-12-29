// SPDX-License-Identifier: MIT OR Apache-2.0
//! Sample an unpainted plate in the coordinate system of each brush stroke.
//! A stroke composites once at its maximum coverage, even on a backtrack.

use std::{hash::Hasher, sync::Arc};

use crate::planar::{P, Projection, Quad};
use protostar_engine::{Ctx, ImageInfo, Input, Op, Plane, Rect, Result, Tile, TileId};
use protostar_graph::paint::{Paint, Stroke};

#[cfg(test)]
mod tests;

fn pose(data: &Paint, f: f64) -> Option<Quad> {
    let i = data.motion.partition_point(|p| (p.frame as f64) < f);
    let next = data.motion.get(i)?;
    if next.frame as f64 == f {
        return Some(next.corners);
    }
    let prev = data.motion.get(i.checked_sub(1)?)?;
    let t = f - prev.frame as f64;
    Some(std::array::from_fn(|k| std::array::from_fn(|j| prev.corners[k][j] * (1. - t) + next.corners[k][j] * t)))
}

/// Reproject a picked clone source on the same path used by the renderer.
/// This keeps the crosshair on the material while the artist scrubs.
pub fn source_at(data: &Paint, picked: i64, point: P, frame: f64) -> Option<P> {
    if !data.covers(frame) {
        return None;
    }
    Map::between(data, picked as f64, frame)?.at(point)
}

#[derive(Debug, Clone, Copy, Default)]
struct Map(Option<Projection>);
impl Map {
    fn between(data: &Paint, from: f64, to: f64) -> Option<Self> {
        if from == to || data.motion.is_empty() {
            return Some(Self::default());
        }
        Some(Self(Some(Projection::between(pose(data, from)?, pose(data, to)?)?)))
    }
    fn at(self, p: P) -> Option<P> {
        match self.0 {
            None => Some(p),
            Some(m) => m.project(p),
        }
    }
    // The extrema of a projective image of a box are at its corners if
    // the box stays on one side of the horizon.
    fn bounds(self, a: P, b: P, r: f64, k: f64) -> Option<Rect> {
        let mut bounds = Rect::EMPTY;
        for x in [a[0].min(b[0]) - r, a[0].max(b[0]) + r] {
            for y in [a[1].min(b[1]) - r, a[1].max(b[1]) + r] {
                let [u, v] = self.at([x, y])?.map(|p| (p / k).floor() as i32);
                bounds = bounds.union(&Rect::new(u, v, u + 1, v + 1));
            }
        }
        Some(bounds)
    }
}

#[derive(Debug)]
struct Segment {
    a: P,
    delta: P,
    len2: f64,
    pressure: [f64; 2],
    dest: Rect,
    src: Rect,
}

#[derive(Debug)]
struct Brush {
    input: usize,
    inverse: Map,
    sample: Map,
    offset: P,
    bounds: Rect,
    segments: Vec<Segment>,
    radius: f64,
    softness: f64,
    opacity: f32,
}

fn translate([x, y]: P, [dx, dy]: P) -> P {
    [x + dx, y + dy]
}

impl Brush {
    fn make(ctx: &Ctx<'_>, data: &Paint, s: &Stroke, input: usize) -> Result<Self> {
        let k = f64::from(ctx.proxy.factor());
        let error = || ctx.error(format!("{} crosses an invalid tracked projection. Check the track.", s.name));
        let f = s.frame as f64;
        let forward = Map::between(data, f, ctx.frame).ok_or_else(error)?;
        let inverse = Map::between(data, ctx.frame, f).ok_or_else(error)?;
        let sample = Map::between(data, f, s.hold.map_or(ctx.frame, |t| t as f64)).ok_or_else(error)?;
        let offset = [s.source[0] - s.points[0][0], s.source[1] - s.points[0][1]];
        let mut bounds = Rect::EMPTY;
        let mut segments = Vec::with_capacity(s.points.len());
        for i in 0..s.points.len().saturating_sub(1).max(1) {
            let [x, y, p] = s.points[i];
            let [u, v, q] = s.points[(i + 1).min(s.points.len() - 1)];
            let (a, b) = ([x, y], [u, v]);
            let radius = s.radius * p.max(q) + k;
            let dest = forward.bounds(a, b, radius, k).ok_or_else(error)?;
            let src =
                sample.bounds(translate(a, offset), translate(b, offset), radius, k).ok_or_else(error)?.expand(1, 1);
            let delta = [u - x, v - y];
            bounds = bounds.union(&dest);
            segments.push(Segment {
                a,
                delta,
                len2: delta[0] * delta[0] + delta[1] * delta[1],
                pressure: [p, q],
                dest,
                src,
            });
        }
        Ok(Self {
            input,
            inverse,
            sample,
            offset,
            bounds,
            segments,
            radius: s.radius,
            softness: s.softness,
            opacity: s.opacity as f32,
        })
    }

    fn coverage(&self, seg: &Segment, at: P, k: f64) -> f32 {
        let d = [at[0] - seg.a[0], at[1] - seg.a[1]];
        let t = if seg.len2 > 0. { ((d[0] * seg.delta[0] + d[1] * seg.delta[1]) / seg.len2).clamp(0., 1.) } else { 0. };
        let r = self.radius * ((1. - t) * seg.pressure[0] + t * seg.pressure[1]);
        if r <= 0. {
            return 0.;
        }
        let x = d[0] - seg.delta[0] * t;
        let y = d[1] - seg.delta[1] * t;
        let distance = (x * x + y * y).sqrt();
        let ramp = ((r + 0.5 * k - distance) / (self.softness * r + k)).clamp(0., 1.);
        (ramp * ramp * (3. - 2. * ramp)) as f32 * self.opacity
    }

    fn apply(&self, tile: TileId, region: Rect, input: &Input, layer: &str, target: &mut Plane, k: f64) {
        let w = region.width() as usize;
        let index = |x: i32, y: i32| (y - region.y0) as usize * w + (x - region.x0) as usize;
        let mut cover = vec![0f32; w * region.height() as usize];
        let center = |x: i32, y: i32| [(f64::from(x) + 0.5) * k, (f64::from(y) + 0.5) * k];
        for seg in &self.segments {
            let part = seg.dest.intersect(&region);
            for y in part.y0..part.y1 {
                for x in part.x0..part.x1 {
                    if let Some(p) = self.inverse.at(center(x, y)) {
                        let c = &mut cover[index(x, y)];
                        *c = c.max(self.coverage(seg, p, k));
                    }
                }
            }
        }
        for y in region.y0..region.y1 {
            for x in region.x0..region.x1 {
                let weight = cover[index(x, y)];
                if weight == 0. {
                    continue;
                }
                let Some(p) = self.inverse.at(center(x, y)).and_then(|p| self.sample.at(translate(p, self.offset)))
                else {
                    continue;
                };
                let Some(src) = sample(input, layer, p.map(|v| v / k)) else { continue };
                let dst = &mut target.px[Plane::index(tile, x, y)];
                for i in 0..4 {
                    dst[i] += (src[i] - dst[i]) * weight;
                }
            }
        }
    }
}

// Pixel centres are half-integers. Never pull transparent black into a
// repair when the source brush overlaps the edge of the plate.
fn sample(input: &Input, layer: &str, [x, y]: P) -> Option<[f32; 4]> {
    let w = input.info.data_window;
    if !w.contains(x.floor() as i32, y.floor() as i32) {
        return None;
    }
    let [x, y] = [x - 0.5, y - 0.5];
    let [a, b] = [x.floor() as i32, y.floor() as i32];
    let [u, v] = [(x - x.floor()) as f32, (y - y.floor()) as f32];
    let px = |dx: i32, dy: i32| input.pixel(layer, (a + dx).clamp(w.x0, w.x1 - 1), (b + dy).clamp(w.y0, w.y1 - 1));
    if u == 0. && v == 0. {
        return Some(px(0, 0));
    }
    let lerp = |a: [f32; 4], b: [f32; 4], t: f32| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
    Some(lerp(lerp(px(0, 0), px(1, 0), u), lerp(px(0, 1), px(1, 1), u), v))
}

#[derive(Default, Debug)]
pub struct ClonePaint {
    samples: Vec<(usize, f64)>,
    brushes: Vec<Brush>,
}

impl Op for ClonePaint {
    fn prepare_frame(&self, ctx: &Ctx<'_>) -> Result<Option<Arc<dyn Op>>> {
        let data = Paint::parse(ctx.param("paint")?).map_err(|e| ctx.error(e))?;
        let mut out = Self::default();
        if data.covers(ctx.frame) {
            for s in data.strokes.iter().filter(|s| s.active(ctx.frame)) {
                let port = usize::from(s.clean);
                let mut input = port;
                if let Some(hold) = s.hold
                    && hold as f64 != ctx.frame
                {
                    let key = (port, hold as f64 - (ctx.frame - ctx.source_frame));
                    let slot = out.samples.iter().position(|p| *p == key).unwrap_or_else(|| {
                        out.samples.push(key);
                        out.samples.len() - 1
                    });
                    input = 2 + slot;
                }
                out.brushes.push(Brush::make(ctx, &data, s, input)?);
            }
        }
        Ok(Some(Arc::new(out)))
    }

    fn extra_frames(&self) -> &[(usize, f64)] {
        &self.samples
    }

    fn key(&self, ctx: &Ctx<'_>, hasher: &mut dyn Hasher) -> Result<()> {
        // The same input pixels can have different stroke lifetimes and poses.
        if !self.brushes.is_empty() {
            hasher.write_u64(ctx.frame.to_bits());
        }
        Ok(())
    }

    fn narrows(&self) -> bool {
        true
    }

    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let layer = ctx.str("layer")?;
        let plate = crate::with_layer(ctx, inputs[0], layer)?;
        for b in &self.brushes {
            let src = inputs[b.input]
                .ok_or_else(|| ctx.error("Connect a Clean input or use the plate as the clone source."))?;
            if src.format != plate.format {
                return Err(ctx.error("Match the clean source format to the plate."));
            }
            if src.layer(layer).is_none() {
                return Err(ctx.error(crate::no_layer(src, layer)));
            }
        }
        Ok(plate)
    }

    fn request(&self, _: &Ctx<'_>, region: Rect, input: usize, info: &ImageInfo) -> Rect {
        let mut need = if input == 0 { region } else { Rect::EMPTY };
        for brush in &self.brushes {
            if input == brush.input && !brush.bounds.intersect(&region).is_empty() {
                for seg in &brush.segments {
                    if !seg.dest.intersect(&region).is_empty() {
                        need = need.union(&seg.src);
                    }
                }
            }
        }
        need.intersect(&info.data_window)
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let mut out = crate::pass_through(ctx, info, tile, inputs)?;
        let layer = ctx.str("layer")?;
        if let Some(plane) = out.layers.get_mut(layer) {
            let area = tile.rect().intersect(&info.data_window);
            for brush in &self.brushes {
                let r = area.intersect(&brush.bounds);
                if !r.is_empty()
                    && let Some(input) = &inputs[brush.input]
                {
                    brush.apply(tile, r, input, layer, Arc::make_mut(plane), f64::from(ctx.proxy.factor()));
                }
            }
        }
        Ok(out)
    }
}
