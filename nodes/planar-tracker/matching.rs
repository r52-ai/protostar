// SPDX-License-Identifier: MIT OR Apache-2.0
//! Measure texture inside the surface, never sample a known animation path.
//! Match against the same anchor across the run, warping its appearance to
//! the last accepted pose before searching for residual pixel motion.

use super::{
    P, Projection, Quad,
    geometry::{Pair, consensus, distance},
};
use crate::tracker::Settings;
use protostar_engine::{Engine, Proxy, Rect, Request, Stop};

const R: i32 = 5;
const SIDE: usize = (2 * R + 1) as usize;
const LEN: usize = SIDE * SIDE;
type Patch = [f32; LEN];

pub(super) struct Plate {
    bounds: Rect,
    y: Vec<f32>,
}

impl Plate {
    pub fn load(engine: &Engine, req: &Request<'_>, frame: i64, corners: Quad, margin: i32) -> Result<Self, String> {
        let node = req.comp.node(req.node).ok_or("Tracker is missing.")?;
        let axis = |i: usize| corners.map(|p| p[i].floor() as i32);
        let area = Rect::new(
            *axis(0).iter().min().unwrap() - margin,
            *axis(1).iter().min().unwrap() - margin,
            *axis(0).iter().max().unwrap() + margin + 1,
            *axis(1).iter().max().unwrap() + margin + 1,
        );
        if i64::from(area.x1 - area.x0) * i64::from(area.y1 - area.y0) > 12_000_000 {
            return Err("Choose a smaller surface (up to 12 megapixels including search margins).".into());
        }
        let load = |port: &str| {
            let input = node.inputs.get(port).and_then(Option::as_ref).ok_or("Connect an image to PlanarTracker.")?;
            engine
                .render(&Request {
                    node: input.node,
                    output: &input.port,
                    region: Some(area),
                    layers: Some(&["rgba"]),
                    proxy: Proxy::Full,
                    frame: frame as f64 - node.time.map_or(0., |t| t.offset as f64),
                    ..*req
                })
                .map_err(|e| e.to_string())
        };
        let plate = load("in")?;
        let bounds = area.intersect(&plate.info.format_rect()).intersect(&plate.info.data_window);
        if bounds.is_empty() {
            return Err("Surface outside the image.".into());
        }
        let mut y: Vec<_> = plate
            .pixels("rgba", bounds)
            .into_iter()
            .map(|[r, g, b, _]| {
                let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                if luma.is_finite() { luma } else { f32::NAN }
            })
            .collect();
        if node.inputs.get("exclude").is_some_and(Option::is_some) {
            let mask = load("exclude")?;
            if mask.info.format_rect() != plate.info.format_rect() {
                return Err("Match the exclusion matte format to the plate.".into());
            }
            for (v, p) in y.iter_mut().zip(mask.pixels("rgba", bounds)) {
                if p[3] > 0.01 {
                    *v = f32::NAN;
                }
            }
        }
        Ok(Self { bounds, y })
    }

    fn get(&self, x: i32, y: i32) -> Option<f32> {
        let b = self.bounds;
        if x < b.x0 || x >= b.x1 || y < b.y0 || y >= b.y1 {
            return None;
        }
        Some(self.y[(y - b.y0) as usize * b.width() as usize + (x - b.x0) as usize])
    }

    fn at(&self, [x, y]: P) -> Option<f32> {
        let (x, y) = (x - 0.5, y - 0.5);
        let (i, j) = (x.floor() as i32, y.floor() as i32);
        let (a, b) = ((x - i as f64) as f32, (y - j as f64) as f32);
        let row = |j| Some((1. - a) * self.get(i, j)? + a * self.get(i + 1, j)?);
        let value = (1. - b) * row(j)? + b * row(j + 1)?;
        value.is_finite().then_some(value)
    }

    // Prefer texture in two directions. A long straight line does not
    // constrain motion along it. Reject an entire masked or clipped patch.
    fn texture(&self, [x, y]: P) -> Option<f64> {
        let (x, y) = (x.floor() as i32, y.floor() as i32);
        let (mut xx, mut xy, mut yy) = (0., 0., 0.);
        for j in y - R + 1..y + R {
            for i in x - R + 1..x + R {
                let dx = f64::from(self.get(i + 1, j)? - self.get(i - 1, j)?);
                let dy = f64::from(self.get(i, j + 1)? - self.get(i, j - 1)?);
                xx += dx * dx;
                xy += dx * dy;
                yy += dy * dy;
            }
        }
        let value = (xx * yy - xy * xy) / (xx + yy + 1e-15);
        (value.is_finite() && value > 1e-8).then_some(value)
    }

    fn warped(&self, map: Projection, center: P) -> Option<Patch> {
        let mut patch = [0.; LEN];
        for (k, v) in patch.iter_mut().enumerate() {
            let x = center[0] + (k % SIDE) as f64 - f64::from(R);
            let y = center[1] + (k / SIDE) as f64 - f64::from(R);
            *v = self.at(map.project([x, y])?)?;
        }
        Some(patch)
    }
}

struct Pattern {
    values: Patch,
    sum: f64,
    energy: f64,
    stride: usize,
    n: f64,
}

impl Pattern {
    fn new(values: Patch, stride: usize) -> Self {
        let (mut sum, mut energy, mut n) = (0., 0., 0.);
        for j in (0..SIDE).step_by(stride) {
            for i in (0..SIDE).step_by(stride) {
                let p = f64::from(values[j * SIDE + i]);
                sum += p;
                energy += p * p;
                n += 1.;
            }
        }
        Self { values, sum, energy: energy - sum * sum / n, stride, n }
    }

    fn score(&self, plate: &Plate, x: i32, y: i32) -> f64 {
        let b = plate.bounds;
        if x - R < b.x0 || y - R < b.y0 || x + R >= b.x1 || y + R >= b.y1 {
            return -1.;
        }
        let w = b.width() as usize;
        let mut sum = 0.;
        let mut energy = 0.;
        let mut dot = 0.;
        for j in (0..SIDE).step_by(self.stride) {
            let offset = ((y - R - b.y0) as usize + j) * w + (x - R - b.x0) as usize;
            let row = &plate.y[offset..offset + SIDE];
            for i in (0..SIDE).step_by(self.stride) {
                let p = f64::from(row[i]);
                sum += p;
                energy += p * p;
                dot += f64::from(self.values[j * SIDE + i]) * p;
            }
        }
        let denom = (energy - sum * sum / self.n) * self.energy;
        if denom > 1e-15 { ((dot - self.sum * sum / self.n) / denom.sqrt()).clamp(-1., 1.) } else { -1. }
    }
}

fn locate(plate: &Plate, values: Patch, center: P, settings: Settings) -> Option<P> {
    let [cx, cy] = center.map(|v| v.floor() as i32);
    let r = settings.search.clamp(3, 48);
    let coarse = Pattern::new(values, 2);
    let (mut best, mut bx, mut by) = (-1., cx, cy);
    let mut candidates = Vec::new();
    for y in (cy - r..=cy + r).step_by(2) {
        for x in (cx - r..=cx + r).step_by(2) {
            let s = coarse.score(plate, x, y);
            if s > best {
                (best, bx, by) = (s, x, y);
            }
            if s > 0.45 {
                candidates.push((s, x, y))
            }
        }
    }
    if best < 0.45 {
        return None;
    }
    let full = Pattern::new(values, 1);
    let score = |x, y| full.score(plate, x, y);
    best = -1.;
    let (x0, y0) = (bx, by);
    for y in (y0 - 2).max(cy - r)..=(y0 + 2).min(cy + r) {
        for x in (x0 - 2).max(cx - r)..=(x0 + 2).min(cx + r) {
            let s = score(x, y);
            if s > best {
                (best, bx, by) = (s, x, y);
            }
        }
    }
    if best < settings.threshold
        || candidates
            .iter()
            .any(|&(s, x, y)| s >= best - 0.01 && (x - bx).abs().max((y - by).abs()) > 3 && score(x, y) >= best - 0.015)
    {
        return None;
    }
    let peak = |a: f64, b: f64| {
        let d = 2. * (2. * best - a - b);
        if d < 1e-8 || a <= -1. || b <= -1. { 0. } else { ((b - a) / d).clamp(-0.5, 0.5) }
    };
    Some([
        bx as f64 + 0.5 + peak(score(bx - 1, by), score(bx + 1, by)),
        by as f64 + 0.5 + peak(score(bx, by - 1), score(bx, by + 1)),
    ])
}

pub(super) struct Anchor {
    quad: Quad,
    plate: Plate,
    points: Vec<P>,
}

impl Anchor {
    pub fn new(plate: Plate, quad: Quad) -> Result<Self, String> {
        let grid = Projection::grid(quad).ok_or("Check the corner order.")?;
        let mut points = vec![];
        for j in 0..7 {
            for i in 0..9 {
                let mut winner = None;
                let mut best = 0.;
                for v in [0.25, 0.5, 0.75] {
                    for u in [0.25, 0.5, 0.75] {
                        let Some(p) = grid.project([(i as f64 + u) / 9., (j as f64 + v) / 7.]) else { continue };
                        let at = p.map(|x| x.floor() + 0.5);
                        // Keep the entire template on the chosen plane. A strong
                        // corner just outside the outline can belong to the wall.
                        let interior = (0..4).all(|k| {
                            let a = quad[k];
                            let b = quad[(k + 1) % 4];
                            (b[0] - a[0]) * (at[1] - a[1]) - (b[1] - a[1]) * (at[0] - a[0])
                                > (f64::from(R) + 1.) * ((b[0] - a[0]).abs() + (b[1] - a[1]).abs())
                        });
                        if !interior {
                            continue;
                        }
                        if points.iter().any(|&q| distance(q, at) < 8.) {
                            continue;
                        }
                        if let Some(quality) = plate.texture(at)
                            && quality > best
                        {
                            winner = Some(at);
                            best = quality;
                        }
                    }
                }
                if let Some(p) = winner {
                    points.push(p);
                }
            }
        }
        if points.len() < 8 {
            return Err("Too little visible texture. Widen the surface or check the exclusion matte.".into());
        }
        Ok(Self { quad, plate, points })
    }

    pub fn measure(
        &self,
        plate: &Plate,
        last: Quad,
        settings: Settings,
        stop: Option<&Stop>,
    ) -> Result<(Quad, f64), String> {
        let forward = Projection::between(self.quad, last).ok_or("Invalid surface.")?;
        let reverse = Projection::between(last, self.quad).ok_or("Invalid surface.")?;
        let mut pairs = vec![];
        for &from in &self.points {
            if stop.is_some_and(Stop::is_stopped) {
                return Err("Cancelled".into());
            }
            if let Some(center) = forward.project(from)
                && let Some(pattern) = self.plate.warped(reverse, center)
                && let Some(to) = locate(plate, pattern, center, settings)
            {
                pairs.push(Pair { from, to });
            }
        }
        let (out, n) = consensus(&pairs, self.quad).ok_or_else(|| {
            format!("Only {} candidate patches or too little agreement across the plane.", pairs.len())
        })?;
        let support = n as f64 / self.points.len() as f64;
        if support < 0.3 || out.iter().zip(last).any(|(&a, b)| distance(a, b) > f64::from(settings.search) * 2. + 2.) {
            return Err(format!("Unreliable motion ({n}/{} patches agree).", self.points.len()));
        }
        Ok((out, support))
    }
}
