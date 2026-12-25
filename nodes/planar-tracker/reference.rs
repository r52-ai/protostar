// SPDX-License-Identifier: MIT OR Apache-2.0
//! PlanarTracker passes the plate through. Only explicit analysis reads
//! a region of the exclusion matte and computes projective motion.

mod geometry;
mod matching;
#[cfg(test)]
mod tests;

use crate::tracker::{Outcome, Settings};
pub use geometry::Projection;
use matching::{Anchor, Plate};
use protostar_engine::{Ctx, Engine, ImageInfo, Input, Op, Rect, Request, Tile, TileId};
use protostar_graph::tracking::{MAX_FRAME, MAX_SAMPLES, Sample, Tracks};

pub type P = [f64; 2];
pub type Quad = [P; 4];

#[derive(Debug)]
pub struct PlanarTracker;
impl Op for PlanarTracker {
    fn narrows(&self) -> bool {
        true
    }
    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> protostar_engine::Result<ImageInfo> {
        inputs[0].cloned().ok_or_else(|| ctx.error("Connect a plate to PlanarTracker."))
    }
    fn request(&self, _: &Ctx<'_>, region: Rect, input: usize, _: &ImageInfo) -> Rect {
        if input == 0 { region } else { Rect::EMPTY }
    }
    fn render(
        &self,
        ctx: &Ctx<'_>,
        info: &ImageInfo,
        tile: TileId,
        inputs: &[Option<Input>],
    ) -> protostar_engine::Result<Tile> {
        crate::pass_through(ctx, info, tile, inputs)
    }
}

/// Image coordinates increase downwards. A convex clockwise quad has
/// positive turns. Reject near-zero edges and poles before generating keys.
pub fn valid(q: Quad) -> bool {
    q.iter().flatten().all(|v| v.is_finite() && v.abs() <= 1e7)
        && (0..4).all(|i| {
            let [a, b, c] = [i, (i + 1) % 4, (i + 2) % 4].map(|j| q[j]);
            (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]) > 1e-5
        })
}

pub fn pose(data: &Tracks, frame: i64) -> Option<Quad> {
    let [a, b, c, d] = data.points.as_slice() else { return None };
    let q = [a.sample(frame)?.at, b.sample(frame)?.at, c.sample(frame)?.at, d.sample(frame)?.at];
    valid(q).then_some(q)
}

pub fn verify(data: &Tracks) -> Result<(), String> {
    data.validate()?;
    if data.points.is_empty() {
        return Ok(());
    }
    if data.points.len() != 4 || data.points.iter().any(|p| !p.enabled || p.keys.len() != data.points[0].keys.len()) {
        return Err("A surface needs four enabled corners with a common range.".into());
    }
    for (i, s) in data.points[0].keys.iter().enumerate() {
        let q = std::array::from_fn(|k| data.points[k].keys[i].at);
        if !valid(q) || data.points.iter().any(|p| p.keys[i].frame != s.frame || p.keys[i].score != s.score) {
            return Err(format!("Check all four corners and their order at frame {}.", s.frame));
        }
    }
    if pose(data, data.reference).is_none() {
        return Err("Choose a measured reference frame.".into());
    }
    Ok(())
}

pub fn put(data: &mut Tracks, frame: i64, quad: Quad, score: Option<f64>) -> Result<(), String> {
    if !valid(quad) {
        return Err("Place the four corners clockwise without crossing the edges.".into());
    }
    if data.points.is_empty() {
        data.reference = frame;
        for (at, name) in quad.into_iter().zip(["Top left", "Top right", "Bottom right", "Bottom left"]) {
            let i = data.add(frame, at)?;
            data.points[i].name = name.into();
        }
    }
    if data.points.len() != 4 {
        return Err("Reset the invalid surface.".into());
    }
    for (point, at) in data.points.iter_mut().zip(quad) {
        point.put(Sample { frame, at, score });
    }
    Ok(())
}

pub fn analyse(engine: &Engine, req: &Request<'_>, end: i64, mut progress: impl FnMut(i64)) -> Result<Outcome, String> {
    let node = req
        .comp
        .node(req.node)
        .filter(|n| n.ty.is("protostar.planar-tracker") && !n.disabled)
        .ok_or("Choose an enabled PlanarTracker.")?;
    let mut tracks = Tracks::from_node(node)?;
    verify(&tracks)?;
    let start = req.frame as i64;
    if start as f64 != req.frame
        || start.unsigned_abs() > MAX_FRAME as u64
        || end.unsigned_abs() > MAX_FRAME as u64
        || end == start
        || end.abs_diff(start) > 10_000
    {
        return Err("Use distinct whole frames at most 10,000 frames apart.".into());
    }
    let settings = Settings::read(node);
    let mut quad = pose(&tracks, start).ok_or("Set the four corners on the starting frame.")?;
    let margin = settings.search.clamp(3, 48) + 10;
    let load = |f, q| Plate::load(engine, req, f, q, margin);
    let mut anchor = Anchor::new(load(start, quad)?, quad)?;
    let mut last = start;
    let dir = (end - start).signum();
    let mut lost = None;
    let mut batch = Vec::new();
    while last != end {
        let f = last + dir;
        if req.stop.is_some_and(protostar_engine::Stop::is_stopped) {
            return Err("Cancelled".into());
        }
        let value = if let Some(sample) = tracks.points[0].sample(f).filter(|s| s.score.is_none()) {
            quad = pose(&tracks, sample.frame).ok_or("Invalid manual key.")?;
            if f != end {
                anchor = Anchor::new(load(f, quad)?, quad)?;
            }
            None
        } else {
            let image = load(f, quad)?;
            match anchor.measure(&image, quad, settings, req.stop) {
                Ok((q, support)) => {
                    quad = q;
                    Some(support)
                }
                Err(reason) => {
                    lost = Some(format!("Frame {f} · {reason}"));
                    break;
                }
            }
        };
        batch.push((f, quad, value));
        last = f;
        progress(f);
    }
    if req.stop.is_some_and(protostar_engine::Stop::is_stopped) {
        return Err("Cancelled".into());
    }
    if dir < 0 {
        batch.reverse()
    }
    // One splice per track, including when starting at the end of a long shot.
    for (i, point) in tracks.points.iter_mut().enumerate() {
        if last != start {
            let begin = (start + dir).min(last);
            let finish = (start + dir).max(last);
            let lo = point.keys.partition_point(|s| s.frame < begin);
            let hi = point.keys.partition_point(|s| s.frame <= finish);
            if point.keys.len() - (hi - lo) + batch.len() > MAX_SAMPLES / 4 {
                return Err("Trim old surface keys first.".into());
            }
            point.keys.splice(lo..hi, batch.iter().map(|&(frame, q, score)| Sample { frame, at: q[i], score }));
        }
    }
    verify(&tracks)?;
    Ok(Outcome { tracks, last, lost })
}
