// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tracker2D is a pass-through. Analysis is explicit, never part of evaluation.
//! Match a fixed patch against raw full-size input. A hand correction becomes
//! the next template, preventing the accumulation of frame-to-frame drift.

use protostar_engine::{Ctx, Engine, ImageInfo, Input, Op, Proxy, Rect, Request, Tile, TileId};
use protostar_graph::{
    Node,
    tracking::{MAX_FRAME, MAX_SAMPLES, Sample, Tracks},
};

#[derive(Debug)]
pub struct Tracker2D;

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

impl Op for Tracker2D {
    fn narrows(&self) -> bool {
        true
    }
    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> protostar_engine::Result<ImageInfo> {
        inputs[0].cloned().ok_or_else(|| ctx.error("connect an image to track"))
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

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub pattern: i32,
    pub search: i32,
    pub threshold: f64,
}

impl Settings {
    pub fn read(node: &Node) -> Self {
        let number = |key: &str, default| {
            node.params.get(key).and_then(|p| p.at(0.)).and_then(|v| v.as_f64()).unwrap_or(default)
        };
        Self {
            pattern: number("pattern", 8.).clamp(3., 24.) as i32,
            search: number("search", 24.).clamp(1., 80.) as i32,
            threshold: number("threshold", 0.75).clamp(0.1, 1.),
        }
    }
}

#[derive(Debug)]
pub struct Outcome {
    pub tracks: Tracks,
    pub last: i64,
    /// The first rejected observation. The batch ends on the last complete frame.
    pub lost: Option<String>,
}

struct Patch {
    bounds: Rect,
    luma: Vec<f32>,
}

impl Patch {
    fn read(engine: &Engine, req: &Request<'_>, pos: [f64; 2], radius: i32) -> Result<Self, String> {
        let [x, y] = pos.map(|n| n.floor() as i32);
        let area = Rect::new(x - radius, y - radius, x + radius + 1, y + radius + 1);
        let image = engine
            .render(&Request { region: Some(area), layers: Some(&["rgba"]), proxy: Proxy::Full, ..*req })
            .map_err(|e| e.to_string())?;
        let bounds = area.intersect(&image.info.format_rect()).intersect(&image.info.data_window);
        if bounds.is_empty() {
            return Err("Outside the plate.".into());
        }
        let luma = image
            .pixels("rgba", bounds)
            .into_iter()
            .map(|[r, g, b, _]| {
                let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                if y.is_finite() { y } else { 0. }
            })
            .collect();
        Ok(Self { bounds, luma })
    }
}

struct Template {
    weights: Vec<f64>,
    radius: i32,
    stride: usize,
    fraction: [f64; 2],
}

impl Template {
    fn new(seed: &Patch, pos: [f64; 2], radius: i32) -> Result<Self, String> {
        let side = (radius * 2 + 1) as usize;
        if seed.bounds.width() as usize != side || seed.bounds.height() as usize != side {
            return Err("Move the pattern inside the plate.".into());
        }
        // Bound the cost of one candidate for large patterns.
        let stride = side.div_ceil(25);
        let mut weights: Vec<_> = seed
            .luma
            .chunks_exact(side)
            .step_by(stride)
            .flat_map(|row| row.iter().step_by(stride).map(|v| f64::from(*v)))
            .collect();
        let mean = weights.iter().sum::<f64>() / weights.len() as f64;
        for v in &mut weights {
            *v -= mean;
        }
        let norm = weights.iter().map(|v| v * v).sum::<f64>().sqrt();
        if norm < 1e-6 {
            return Err("Flat pattern. Choose a textured corner.".into());
        }
        for v in &mut weights {
            *v /= norm;
        }
        Ok(Self { weights, radius, stride, fraction: pos.map(|n| n - n.floor()) })
    }

    /// Zero-mean normalized cross correlation. One location consumes
    /// constant memory, independent of the size of the source image.
    fn correlation(&self, patch: &Patch, x: usize, y: usize) -> f64 {
        let side = (2 * self.radius + 1) as usize;
        let w = patch.bounds.width() as usize;
        let mut sum = 0.;
        let mut squares = 0.;
        let mut dot = 0.;
        let mut k = 0;
        for j in (0..side).step_by(self.stride) {
            let offset = (j + y) * w + x;
            for &value in patch.luma[offset..offset + side].iter().step_by(self.stride) {
                let v = f64::from(value);
                sum += v;
                squares += v * v;
                dot += self.weights[k] * v;
                k += 1;
            }
        }
        let var = squares - sum * sum / k as f64;
        if var <= 1e-12 { -1. } else { (dot / var.sqrt()).clamp(-1., 1.) }
    }

    fn locate(
        &self,
        area: &Patch,
        threshold: f64,
        stop: Option<&protostar_engine::Stop>,
    ) -> Result<([f64; 2], f64), String> {
        let w = area.bounds.width() as i32 - 2 * self.radius;
        let h = area.bounds.height() as i32 - 2 * self.radius;
        if w < 1 || h < 1 {
            return Err("Pattern outside the plate.".into());
        }
        let mut scores = Vec::with_capacity((w * h) as usize);
        let (mut best, mut bx, mut by) = (-1., 0, 0);
        for y in 0..h {
            if stop.is_some_and(protostar_engine::Stop::is_stopped) {
                return Err("Cancelled".into());
            }
            for x in 0..w {
                let s = self.correlation(area, x as usize, y as usize);
                scores.push(s);
                if s > best {
                    (best, bx, by) = (s, x, y);
                }
            }
        }
        if best < threshold {
            return Err(format!("Weak match ({:.0}%).", best.max(0.) * 100.));
        }
        let other = scores.iter().enumerate().any(|(i, &s)| {
            let i = i as i32;
            (i % w - bx).abs().max((i / w - by).abs()) > 2 && s >= best - 0.015
        });
        if other {
            return Err("Ambiguous match. Choose a more distinct feature.".into());
        }
        let score = |x, y| scores[(y * w + x) as usize];
        let peak = |a: f64, b: f64| {
            let d = 2. * (2. * best - a - b);
            if d < 1e-7 { 0. } else { ((b - a) / d).clamp(-0.5, 0.5) }
        };
        let dx = if bx > 0 && bx < w - 1 { peak(score(bx - 1, by), score(bx + 1, by)) } else { 0. };
        let dy = if by > 0 && by < h - 1 { peak(score(bx, by - 1), score(bx, by + 1)) } else { 0. };
        Ok((
            [
                f64::from(area.bounds.x0 + self.radius + bx) + self.fraction[0] + dx,
                f64::from(area.bounds.y0 + self.radius + by) + self.fraction[1] + dy,
            ],
            best,
        ))
    }
}

/// Track enabled points from the playhead to an inclusive frame. Both
/// directions use the same rules. The caller owns the snapshot and may
/// discard the result. No writes to the live document happen on this thread.
pub fn analyse(engine: &Engine, req: &Request<'_>, end: i64, mut progress: impl FnMut(i64)) -> Result<Outcome, String> {
    let node = req
        .comp
        .node(req.node)
        .filter(|n| n.ty.is("protostar.tracker-2d") && !n.disabled)
        .ok_or("Select an enabled Tracker2D.")?;
    let source = node.inputs.get("in").and_then(Option::as_ref).ok_or("Connect an image to Tracker2D.")?;
    let mut tracks = Tracks::from_node(node)?;
    let config = Settings::read(node);
    let start = req.frame as i64;
    if req.frame != start as f64
        || start.unsigned_abs() > MAX_FRAME as u64
        || end.unsigned_abs() > MAX_FRAME as u64
        || start == end
    {
        return Err("Choose a whole frame and a different end frame.".into());
    }
    let dir = (end - start).signum();
    let frames = start.abs_diff(end);
    let active = tracks.points.iter().filter(|p| p.enabled).count();
    if active == 0 {
        return Err("Place or enable a point first.".into());
    }
    if frames > 10_000 || frames * active as u64 > MAX_SAMPLES as u64 {
        return Err("Shorten the play range before tracking.".into());
    }
    let offset = node.time.map_or(0., |t| t.offset as f64);
    let request = |f: i64| Request { node: source.node, output: &source.port, frame: f as f64 - offset, ..*req };
    let mut points = Vec::new();
    for (index, p) in tracks.points.iter().enumerate().filter(|(_, p)| p.enabled) {
        let at =
            p.sample(start).ok_or_else(|| format!("{} has no position at {start}. Set it or disable it.", p.name))?.at;
        let seed = Patch::read(engine, &request(start), at, config.pattern)?;
        let template = Template::new(&seed, at, config.pattern).map_err(|e| format!("{} · {e}", p.name))?;
        points.push((index, at, template, Vec::new()));
    }
    let mut last = start;
    let mut lost = None;
    'frames: while last != end {
        let frame = last + dir;
        for (index, at, template, observations) in &mut points {
            let p = &tracks.points[*index];
            if let Some(manual) = p.sample(frame).filter(|s| s.score.is_none()) {
                let patch = Patch::read(engine, &request(frame), manual.at, config.pattern)?;
                *template = Template::new(&patch, manual.at, config.pattern)?;
                *at = manual.at;
                observations.push(manual);
                continue;
            }
            let patch = Patch::read(engine, &request(frame), *at, config.pattern + config.search)?;
            match template.locate(&patch, config.threshold, req.stop) {
                Ok((xy, score)) => {
                    *at = xy;
                    observations.push(Sample { frame, at: xy, score: Some(score) });
                }
                Err(reason) => {
                    lost = Some(format!("{} · frame {frame} · {reason}", p.name));
                    break 'frames;
                }
            }
        }
        last = frame;
        progress(last);
    }
    if req.stop.is_some_and(protostar_engine::Stop::is_stopped) {
        return Err("Cancelled".into());
    }
    // Keep manual anchors, including those ahead of an interruption. Discard
    // partial frame matches when a later point failed on that frame.
    for (index, _, _, mut batch) in points {
        let keys = &mut tracks.points[index].keys;
        batch.truncate(last.abs_diff(start) as usize);
        if dir < 0 {
            batch.reverse();
        }
        let lo = start.min(last);
        let hi = start.max(last);
        let first = keys.partition_point(|s| s.frame < lo || (dir > 0 && s.frame == start));
        let after = keys.partition_point(|s| s.frame < hi || (dir > 0 && s.frame == last));
        keys.splice(first..after, batch);
    }
    tracks.validate()?;
    Ok(Outcome { tracks, last, lost })
}
