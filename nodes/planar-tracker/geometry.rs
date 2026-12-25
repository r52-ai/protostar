// SPDX-License-Identifier: MIT OR Apache-2.0
//! Matrices operate on full-resolution pixel coordinates. The solver fits
//! centred, scaled coordinates to avoid squaring large plate offsets.

use super::{P, Quad, valid};
use crate::corner_pin::{from_square, inverse};

type Matrix = [[f64; 3]; 3];

#[derive(Debug, Clone, Copy)]
pub struct Projection(Matrix);

impl Projection {
    pub fn grid(quad: Quad) -> Option<Self> {
        valid(quad).then(|| from_square(quad)).flatten().map(Self)
    }

    pub fn between(from: Quad, to: Quad) -> Option<Self> {
        let a = inverse(&Self::grid(from)?.0)?;
        Some(Self::grid(to)?.compose(a))
    }

    fn compose(self, right: Matrix) -> Self {
        Self(self.0.map(|row| std::array::from_fn(|c| (0..3).map(|i| row[i] * right[i][c]).sum())))
    }

    pub fn project(self, [x, y]: P) -> Option<P> {
        let [u, v, w] = self.0.map(|r| r[0] * x + r[1] * y + r[2]);
        let p = [u / w, v / w];
        (w > 1e-8 && p.iter().all(|n| n.is_finite() && n.abs() < 1e7)).then_some(p)
    }

    pub fn quad(self, points: Quad) -> Option<Quad> {
        let [a, b, c, d] = points.map(|p| self.project(p));
        let out = [a?, b?, c?, d?];
        valid(out).then_some(out)
    }
}

pub(super) fn distance(a: P, b: P) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Pair {
    pub from: P,
    pub to: P,
}

fn normalize(points: &[Pair], coord: impl Fn(&Pair) -> P) -> Option<Matrix> {
    let n = points.len() as f64;
    let mean: P = std::array::from_fn(|c| points.iter().map(|p| coord(p)[c]).sum::<f64>() / n);
    let radius = points.iter().map(|p| distance(coord(p), mean)).sum::<f64>() / n;
    if radius < 1e-6 {
        return None;
    }
    let k = 1. / radius;
    Some([[k, 0., -k * mean[0]], [0., k, -k * mean[1]], [0., 0., 1.]])
}

/// Solve the eight unknowns with h33 fixed at one in normalized coordinates.
/// Degenerate samples (e.g. four matches along a bezel) cannot vote.
fn fit(points: &[Pair]) -> Option<Projection> {
    let a = normalize(points, |p| p.from)?;
    let b = normalize(points, |p| p.to)?;
    let mut system = [[0.; 9]; 8];
    for p in points {
        let [x, y] = Projection(a).project(p.from)?;
        let [u, v] = Projection(b).project(p.to)?;
        for row in [[x, y, 1., 0., 0., 0., -x * u, -y * u, u], [0., 0., 0., x, y, 1., -x * v, -y * v, v]] {
            for (i, r) in system.iter_mut().enumerate() {
                for j in 0..9 {
                    r[j] += row[i] * row[j];
                }
            }
        }
    }
    for col in 0..8 {
        let pivot = (col..8).max_by(|&i, &j| system[i][col].abs().total_cmp(&system[j][col].abs()))?;
        system.swap(col, pivot);
        let d = system[col][col];
        if d.abs() < 1e-9 {
            return None;
        }
        let row = system[col].map(|v| v / d);
        system[col] = row;
        for (i, r) in system.iter_mut().enumerate() {
            if i == col {
                continue;
            }
            let factor = r[col];
            for j in col..9 {
                r[j] -= factor * row[j];
            }
        }
    }
    let [a0, a1, a2, b0, b1, b2, g, h] = system.map(|r| r[8]);
    Some(Projection(inverse(&b)?).compose([[a0, a1, a2], [b0, b1, b2], [g, h, 1.]]).compose(a))
}

/// Fixed sampling order makes identical plates reproducible in either direction.
pub(super) fn consensus(pairs: &[Pair], seed: Quad) -> Option<(Quad, usize)> {
    if pairs.len() < 8 {
        return None;
    }
    let mut state = 123456789u32;
    let mut best = Vec::new();
    let mut best_cost = f64::INFINITY;
    for _ in 0..160 {
        let sample: [Pair; 4] = std::array::from_fn(|_| {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            pairs[((state as u64 * pairs.len() as u64) >> 32) as usize]
        });
        let Some(m) = fit(&sample) else { continue };
        let mut cost = 0.;
        let mut inliers = Vec::new();
        for p in pairs {
            if let Some(q) = m.project(p.from) {
                let err = distance(q, p.to);
                if err <= 1.8 {
                    inliers.push(*p);
                    cost += err * err;
                }
            }
        }
        if inliers.len() > best.len() || (inliers.len() == best.len() && cost < best_cost) {
            best = inliers;
            best_cost = cost;
        }
    }
    if best.len() < 8 {
        return None;
    }
    let initial = fit(&best)?;
    let inliers: Vec<_> =
        pairs.iter().copied().filter(|p| initial.project(p.from).is_some_and(|q| distance(q, p.to) <= 1.5)).collect();
    if inliers.len() < 8 || inliers.len() * 2 < pairs.len() {
        return None;
    }
    // Reject estimates supported only on a narrow strip of the surface.
    let to_uv = Projection(inverse(&from_square(seed)?)?);
    let mut cells = [false; 9];
    for p in &inliers {
        let [u, v] = to_uv.project(p.from)?;
        cells[((v * 3.) as usize).min(2) * 3 + ((u * 3.) as usize).min(2)] = true;
    }
    if cells.iter().filter(|v| **v).count() < 4 {
        return None;
    }
    Some((fit(&inliers)?.quad(seed)?, inliers.len()))
}
