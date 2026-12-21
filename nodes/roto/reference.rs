// SPDX-License-Identifier: MIT OR Apache-2.0
//! Roto: a matte drawn from closed Bezier shapes. The CPU reference, the
//! source of truth for the kernel (ADR 0013).
//!
//! The shapes are the `shapes` parameter (ADR 0023,
//! `protostar_graph::shape`). Each is drawn as Nuke's Roto draws it, as
//! sampled from Nuke (ADR 0025, `tests/nuke.json`):
//!
//! - **The shape** is filled, each pixel by how much of its area the shape
//!   covers, so a straight edge at x = 16.3 gives 0.7.
//! - **The feather curve** is a second closed curve: each point's feather
//!   point (the point moved by its `feather_points` offset, with its own
//!   tangents), then the whole curve moved out by `feather` (in, when
//!   negative) at right angles to the shape. Where that leaves a gap, at a
//!   corner turning away from the move, the gap is bevelled; where the
//!   moved edges cross, they are cut where they meet.
//! - **The band** between the two curves ramps from 1 on the inner curve
//!   to 0 on the outer. Both curves are cut into the same number of
//!   pieces, so each piece of the shape has a piece of the feather curve
//!   facing it; the four corners make a quad, and a pixel's ramp is where
//!   its centre lies across that quad (inverse bilinear).
//! - **The ramp** is shaped by the feather type, Nuke's four curves, and
//!   raised to `falloff`.
//!
//! ```text
//! core  = min(cover(shape), cover(feather curve))
//! a     = core + (1 − core) × type(band)^falloff
//! a     = opacity × (invert ? 1 − a : a)
//! out   = out + a − out × a                       shape by shape, as Nuke
//! ```
//!
//! The matte goes in all four channels of `rgba` (ADR 0018). The input,
//! when connected, gives only the format.

use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, LayerInfo, Op, Plane, Rect, Result, Tile, TileId};
use protostar_graph::shape::{self, FeatherType, Point, Shape};

/// How far a flattened curve may stray from the true one, in pixels.
const TOLERANCE: f64 = 0.01;
/// The most pieces one Bezier segment is cut into.
const MAX_PIECES: usize = 64;
/// Corners turning less than this (its cosine) are moved as one point,
/// not bevelled.
const SMOOTH_TURN: f64 = 0.984_807_753_012_208; // cos 10°
/// The longest a cut corner's point may be, in feathers.
const MITRE_LIMIT: f64 = 4.0;

type P = [f64; 2];

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}

fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1]]
}

fn scale(a: P, s: f64) -> P {
    [a[0] * s, a[1] * s]
}

fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn cross(a: P, b: P) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn len(a: P) -> f64 {
    dot(a, a).sqrt()
}

fn bezier(c: [P; 4], t: f64) -> P {
    let u = 1.0 - t;
    let (a, b, cc, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    [a * c[0][0] + b * c[1][0] + cc * c[2][0] + d * c[3][0], a * c[0][1] + b * c[1][1] + cc * c[2][1] + d * c[3][1]]
}

/// How many pieces keep segment `c` within [`TOLERANCE`]: 1 when straight,
/// its tangents lying along the line between its ends.
fn pieces(c: [P; 4]) -> usize {
    let chord = sub(c[3], c[0]);
    let l = len(chord);
    let off_line = |p: P| {
        let d = sub(p, c[0]);
        if l < 1e-12 {
            return len(d);
        }
        let t = dot(d, chord) / (l * l);
        if (0.0..=1.0).contains(&t) { cross(d, chord).abs() / l } else { f64::INFINITY }
    };
    if off_line(c[1]) < TOLERANCE && off_line(c[2]) < TOLERANCE {
        return 1;
    }
    let d1 = add(sub(c[0], scale(c[1], 2.0)), c[2]);
    let d2 = add(sub(c[1], scale(c[2], 2.0)), c[3]);
    let l = len(d1).max(len(d2));
    if l < 1e-9 {
        return 1;
    }
    ((0.75 * l / TOLERANCE).sqrt().ceil() as usize).clamp(1, MAX_PIECES)
}

/// The control points of the segment from `a` to `b`, whose tangents are
/// offsets; `at` places each point.
fn segment(a: &Point, b: &Point, at_a: P, at_b: P) -> [P; 4] {
    [at_a, add(at_a, a.tangent_out), add(at_b, b.tangent_in), at_b]
}

/// One quad of the band: the shape's piece `m`, the feather curve's piece
/// facing it `f`, and the ramp at each end of `m` (1 − that at `f`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    pub m: [P; 2],
    pub f: [P; 2],
    pub a: [f64; 2],
}

/// A shape ready to draw: both curves flattened, the band in quads.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    pub main: Vec<P>,
    pub feather: Vec<P>,
    pub quads: Vec<Quad>,
    pub feather_type: FeatherType,
    pub falloff: f64,
    pub opacity: f64,
    pub invert: bool,
    /// What the shape and its feather can touch: x0, y0, x1, y1.
    pub bounds: [f64; 4],
}

impl Drawn {
    /// `shape`, flattened.
    #[must_use]
    pub fn new(shape: &Shape) -> Self {
        let n = shape.points.len();
        let feather_at = |i: usize| add(shape.points[i].at, shape.feather_points[i].at);
        let (mut main, mut fcurve) = (Vec::new(), Vec::new());
        for i in 0..n {
            let j = (i + 1) % n;
            let (p, q) = (&shape.points[i], &shape.points[j]);
            let cm = segment(p, q, p.at, q.at);
            let cf = segment(&shape.feather_points[i], &shape.feather_points[j], feather_at(i), feather_at(j));
            let k = pieces(cm).max(pieces(cf));
            for s in 0..k {
                let t = s as f64 / k as f64;
                main.push(bezier(cm, t));
                fcurve.push(bezier(cf, t));
            }
        }
        let (feather, quads) = band(&main, &fcurve, shape.feather);
        let mut bounds = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        for p in main.iter().chain(&feather) {
            bounds = [bounds[0].min(p[0]), bounds[1].min(p[1]), bounds[2].max(p[0]), bounds[3].max(p[1])];
        }
        Self {
            main,
            feather,
            quads,
            feather_type: shape.feather_type,
            falloff: shape.falloff,
            opacity: shape.opacity,
            invert: shape.invert,
            bounds,
        }
    }

    /// The pixels the shape can change, as whole pixels.
    #[must_use]
    pub fn rect(&self) -> Rect {
        let b = self.bounds;
        if !(b[0] <= b[2] && b[1] <= b[3]) {
            return Rect::EMPTY;
        }
        Rect::new(b[0].floor() as i32, b[1].floor() as i32, b[2].ceil() as i32 + 1, b[3].ceil() as i32 + 1)
    }

    /// The shape's matte at pixel `(x, y)`, before opacity and invert: the
    /// share of the pixel inside both curves, and the rest at the band's
    /// value at its centre. A centre inside both curves next to the band
    /// takes the band's inner edge, 1; with no band near, the rest is 0,
    /// leaving the edge's coverage.
    #[must_use]
    pub fn cover(&self, x: i32, y: i32) -> f64 {
        let (fx, fy) = (f64::from(x), f64::from(y));
        let b = self.bounds;
        if fx + 1.0 < b[0] || fy + 1.0 < b[1] || fx > b[2] || fy > b[3] {
            return 0.0;
        }
        let core = coverage(&self.main, x, y).min(coverage(&self.feather, x, y));
        let c = [fx + 0.5, fy + 0.5];
        let mut band: f64 = -1.0;
        for q in &self.quads {
            if let Some(v) = q.ramp(c) {
                band = band.max(v);
            }
        }
        let rest = if band >= 0.0 {
            self.feather_type.at(band.clamp(0.0, 1.0)).powf(self.falloff)
        } else if core > 0.0 && inside(&self.main, c) && inside(&self.feather, c) && self.band_near(fx, fy) {
            1.0
        } else {
            0.0
        };
        core + (1.0 - core) * rest
    }

    /// Whether a quad of the band reaches pixel `(x, y)`.
    fn band_near(&self, x: f64, y: f64) -> bool {
        self.quads.iter().any(|q| {
            let ps = [q.m[0], q.m[1], q.f[0], q.f[1]];
            let (x0, x1) = ps.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p[0]), b.max(p[0])));
            let (y0, y1) = ps.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p[1]), b.max(p[1])));
            x0 <= x + 1.0 && x1 >= x && y0 <= y + 1.0 && y1 >= y
        })
    }

    /// The matte this shape adds at pixel `(x, y)`.
    #[must_use]
    pub fn alpha(&self, x: i32, y: i32) -> f64 {
        let a = self.cover(x, y);
        self.opacity * if self.invert { 1.0 - a } else { a }
    }
}

/// The feather curve moved by `g` at right angles to the shape `main`,
/// bevelled and cut at corners, and the band's quads.
fn band(main: &[P], fcurve: &[P], g: f64) -> (Vec<P>, Vec<Quad>) {
    let n = main.len();
    // The shape's way round: its outward side is to the right of each
    // edge when its signed area is positive.
    let area: f64 = (0..n).map(|i| cross(main[i], main[(i + 1) % n])).sum();
    let outward = |d: P| {
        let l = len(d);
        if l < 1e-12 {
            None
        } else {
            let s = if area >= 0.0 { 1.0 } else { -1.0 };
            Some(scale([d[1], -d[0]], s / l))
        }
    };
    let mut normals: Vec<Option<P>> = (0..n).map(|i| outward(sub(main[(i + 1) % n], main[i]))).collect();
    // A piece of no length takes the normal of the piece before it.
    if let Some(start) = normals.iter().position(Option::is_some) {
        for k in 1..=n {
            let i = (start + k) % n;
            if normals[i].is_none() {
                normals[i] = normals[(i + n - 1) % n];
            }
        }
    }
    // Each feather point, and the point of the shape it faces; a bevelled
    // corner has two.
    let mut pairs: Vec<(P, P, P)> = Vec::new(); // (shape point, feather point, outward there)
    for i in 0..n {
        let na = normals[(i + n - 1) % n].unwrap_or([0.0, 0.0]);
        let nb = normals[i].unwrap_or([0.0, 0.0]);
        let mut avg = add(na, nb);
        let l = len(avg);
        avg = if l > 1e-12 { scale(avg, 1.0 / l) } else { nb };
        if g == 0.0 {
            pairs.push((main[i], fcurve[i], avg));
            continue;
        }
        let c = dot(na, nb);
        // The corner turns away from the move: moving its edges opens a gap.
        let opens = cross(na, nb) * g * area.signum() > 0.0;
        if c < SMOOTH_TURN && opens {
            pairs.push((main[i], add(fcurve[i], scale(na, g)), na));
            pairs.push((main[i], add(fcurve[i], scale(nb, g)), nb));
        } else {
            let mut m = scale(add(na, nb), 1.0 / (1.0 + c).max(1e-6));
            let ml = len(m);
            if ml > MITRE_LIMIT {
                m = scale(m, MITRE_LIMIT / ml);
            }
            pairs.push((main[i], add(fcurve[i], scale(m, g)), avg));
        }
    }
    let feather: Vec<P> = pairs.iter().map(|p| p.1).collect();
    let ramp_at = |(m, f, out): (P, P, P)| {
        let d = sub(f, m);
        if len(d) < 1e-9 {
            if g >= 0.0 { 1.0 } else { 0.0 }
        } else if dot(d, out) >= 0.0 {
            1.0
        } else {
            0.0
        }
    };
    let k = pairs.len();
    let quads = (0..k)
        .filter_map(|i| {
            let (a, b) = (pairs[i], pairs[(i + 1) % k]);
            let q = Quad { m: [a.0, b.0], f: [a.1, b.1], a: [ramp_at(a), ramp_at(b)] };
            // A quad of no width has no band.
            (len(sub(a.1, a.0)) > 1e-9 || len(sub(b.1, b.0)) > 1e-9).then_some(q)
        })
        .collect();
    (feather, quads)
}

impl Quad {
    /// The ramp at `p` if it lies in the quad: where it is along the
    /// pieces (s) and across from the shape's to the feather curve's (u),
    /// the ramp blended from the four corners.
    #[must_use]
    pub fn ramp(&self, p: P) -> Option<f64> {
        let (s, u) = inverse_bilinear(p, self.m[0], self.m[1], self.f[1], self.f[0])?;
        let at = |a: f64| a + (1.0 - 2.0 * a) * u;
        Some(at(self.a[0]) + (at(self.a[1]) - at(self.a[0])) * s)
    }
}

/// Where `p` lies in the quad `a b c d` (a at (0, 0), b at (1, 0), c at
/// (1, 1), d at (0, 1)), if inside it: Inigo Quilez's inverse bilinear.
#[must_use]
pub fn inverse_bilinear(p: P, a: P, b: P, c: P, d: P) -> Option<(f64, f64)> {
    let e = sub(b, a);
    let f = sub(d, a);
    let g = add(sub(a, b), sub(c, d));
    let h = sub(p, a);
    let k2 = cross(g, f);
    let k1 = cross(e, f) + cross(h, g);
    let k0 = cross(h, e);
    let solve_u = |v: f64| {
        let (dx, dy) = (e[0] + g[0] * v, e[1] + g[1] * v);
        if dx.abs() >= dy.abs() { (h[0] - f[0] * v) / dx } else { (h[1] - f[1] * v) / dy }
    };
    let inside = |u: f64, v: f64| (-1e-9..=1.0 + 1e-9).contains(&u) && (-1e-9..=1.0 + 1e-9).contains(&v);
    let scale_ = (len(e) + len(f) + len(g)).max(1e-12);
    if k2.abs() < 1e-9 * scale_ * scale_ {
        if k1.abs() < 1e-12 * scale_ * scale_ {
            return None;
        }
        let v = -k0 / k1;
        let u = solve_u(v);
        return (u.is_finite() && inside(u, v)).then_some((u.clamp(0.0, 1.0), v.clamp(0.0, 1.0)));
    }
    let w = k1 * k1 - 4.0 * k0 * k2;
    if w < 0.0 {
        return None;
    }
    let w = w.sqrt();
    for v in [(-k1 - w) / (2.0 * k2), (-k1 + w) / (2.0 * k2)] {
        let u = solve_u(v);
        if u.is_finite() && inside(u, v) {
            return Some((u.clamp(0.0, 1.0), v.clamp(0.0, 1.0)));
        }
    }
    None
}

/// Whether `p` lies inside the closed polygon `poly` (non-zero winding).
#[must_use]
pub fn inside(poly: &[P], p: P) -> bool {
    let n = poly.len();
    let mut winding = 0;
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if (a[1] <= p[1]) != (b[1] <= p[1]) {
            let x = a[0] + (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]);
            if x > p[0] {
                winding += if b[1] > a[1] { 1 } else { -1 };
            }
        }
    }
    winding != 0
}

/// How much of pixel `(x, y)`'s area the closed polygon `poly` covers:
/// each edge adds the area of the pixel to its right, signed by the way it
/// runs, so the sum is the area inside.
#[must_use]
pub fn coverage(poly: &[P], x: i32, y: i32) -> f64 {
    let n = poly.len();
    let (px, py) = (f64::from(x), f64::from(y));
    let mut sum = 0.0;
    for i in 0..n {
        sum += edge_area(poly[i], poly[(i + 1) % n], px, py);
    }
    sum.abs().min(1.0)
}

/// The area of pixel `(px, py)` to the right of the edge `a → b`, within
/// the rows the edge spans, signed by whether it runs down or up.
#[must_use]
pub fn edge_area(a: P, b: P, px: f64, py: f64) -> f64 {
    if a[1] == b[1] {
        return 0.0;
    }
    let (sign, top, bottom) = if b[1] > a[1] { (1.0, a, b) } else { (-1.0, b, a) };
    let y0 = top[1].max(py);
    let y1 = bottom[1].min(py + 1.0);
    if y0 >= y1 {
        return 0.0;
    }
    let x_at = |y: f64| top[0] + (bottom[0] - top[0]) * (y - top[1]) / (bottom[1] - top[1]);
    // x across the rows, from the pixel's left side.
    let (xa, xb) = (x_at(y0) - px, x_at(y1) - px);
    let (lo, hi) = (xa.min(xb), xa.max(xb));
    // The share of the pixel's width to the right of x: 1 left of it, 0
    // right of it, falling across it; averaged over x from lo to hi.
    let right = if hi <= 0.0 {
        1.0
    } else if lo >= 1.0 {
        0.0
    } else if hi - lo < 1e-9 {
        1.0 - (0.5 * (lo + hi)).clamp(0.0, 1.0)
    } else {
        let g = |x: f64| {
            if x <= 0.0 {
                x
            } else if x >= 1.0 {
                0.5
            } else {
                x - 0.5 * x * x
            }
        };
        (g(hi) - g(lo)) / (hi - lo)
    };
    sign * (y1 - y0) * right
}

/// The shapes to draw: enabled, with something to show.
///
/// # Errors
/// When the shapes don't read.
pub fn drawn(ctx: &Ctx<'_>) -> Result<Vec<Drawn>> {
    let shapes = shape::shapes_at(ctx.param("shapes")?).map_err(|e| ctx.error(format!("shapes: {e}")))?;
    Ok(shapes.iter().filter(|s| s.enabled && s.opacity > 0.0).map(Drawn::new).collect())
}

/// The matte at pixel `(x, y)` from `shapes`, combined as Nuke's Roto
/// combines them.
#[must_use]
pub fn matte(shapes: &[Drawn], x: i32, y: i32) -> f64 {
    shapes.iter().fold(0.0, |out, s| {
        let a = s.alpha(x, y);
        out + a - out * a
    })
}

/// Where the matte can be other than 0: every shape's pixels, and the
/// whole format if one is inverted.
#[must_use]
pub fn window(shapes: &[Drawn], format: Rect) -> Rect {
    shapes.iter().fold(Rect::EMPTY, |w, s| {
        let r = if s.invert { s.rect().union(&format) } else { s.rect() };
        if w.is_empty() {
            r
        } else if r.is_empty() {
            w
        } else {
            w.union(&r)
        }
    })
}

#[derive(Debug, Default)]
pub struct Roto;

impl Op for Roto {
    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let mut info = match inputs.first().copied().flatten() {
            Some(i) => ImageInfo { layers: vec![LayerInfo::rgba()], ..i.clone() },
            None => ImageInfo::empty(*ctx.format, ctx.working),
        };
        info.data_window = window(&drawn(ctx)?, info.format_rect());
        Ok(info)
    }

    /// No pixels of the input: it gives only the format.
    fn request(&self, _: &Ctx<'_>, _: Rect, _: usize, _: &ImageInfo) -> Rect {
        Rect::EMPTY
    }

    fn render(&self, ctx: &Ctx<'_>, _: &ImageInfo, tile: TileId, _: &[Option<Input>]) -> Result<Tile> {
        let shapes = drawn(ctx)?;
        let r = tile.rect();
        let mut plane = Plane::zero();
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                let m = matte(&shapes, x, y) as f32;
                plane.px[Plane::index(tile, x, y)] = [m; 4];
            }
        }
        let mut out = Tile::default();
        out.layers.insert("rgba".to_owned(), Arc::new(plane));
        Ok(out)
    }
}
