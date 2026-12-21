// SPDX-License-Identifier: MIT OR Apache-2.0
//! Resampling, which Transform and Reformat share: the CPU reference for
//! their kernels (ADR 0013).
//!
//! Each output pixel's centre is mapped back into the input by the inverse
//! of the transform, and the input around that point is filtered to give
//! its value. When the image shrinks, each output pixel covers more than
//! one input pixel, so the filter widens by how much it shrinks and
//! averages everything the output pixel covers; otherwise fine detail
//! would alias.
//!
//! The work is done as Nuke does it, so the same settings give the same
//! pixels: in two passes, columns then rows, with filter positions snapped
//! to 1/64 of a pixel. Near a quarter turn the column pass would have to
//! stretch without limit, so there the input's axes are swapped first.
//!
//! Positions are the engine's: pixels from the format's top-left, y down,
//! pixel `k` covering `k..k+1`. Nuke counts y up from the bottom, so a
//! matrix built from Nuke's settings is flipped into the engine's
//! coordinates with [`Affine::y_down`].
//!
//! Each tile is rendered on its own: the input it needs is the region its
//! pixels map back to, widened by the filter's reach ([`Warp::source`]).
//! Anything outside the input is black, faded in through the filter. Nuke
//! repeats the edge pixel for about a pixel instead, so the outermost pixel
//! or two differ.
//!
//! Ported from r52Protostar's `resample.rs`, which was found by comparing
//! with Nuke pixel by pixel, and rebuilt to work tile by tile.

use protostar_engine::{Input, Plane, Rect};

/// Nuke's filters. All but Impulse are cubics of the Mitchell–Netravali
/// family, or Lanczos windowed sincs. Nuke's Sinc4 is left out: on a
/// half-pixel move Nuke weights its two sides unequally, which no symmetric
/// filter reproduces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Filter {
    /// The nearest pixel, unfiltered: blocky, exact for whole-pixel moves.
    Impulse,
    Cubic,
    Keys,
    Simon,
    Rifman,
    Mitchell,
    Parzen,
    Notch,
    Lanczos4,
    Lanczos6,
}

impl Filter {
    pub const ALL: [Filter; 10] = [
        Filter::Impulse,
        Filter::Cubic,
        Filter::Keys,
        Filter::Simon,
        Filter::Rifman,
        Filter::Mitchell,
        Filter::Parzen,
        Filter::Notch,
        Filter::Lanczos4,
        Filter::Lanczos6,
    ];

    /// The parameter value: the lower-case Nuke name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Filter::Impulse => "impulse",
            Filter::Cubic => "cubic",
            Filter::Keys => "keys",
            Filter::Simon => "simon",
            Filter::Rifman => "rifman",
            Filter::Mitchell => "mitchell",
            Filter::Parzen => "parzen",
            Filter::Notch => "notch",
            Filter::Lanczos4 => "lanczos4",
            Filter::Lanczos6 => "lanczos6",
        }
    }

    /// The filter named `name`, any case.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.name().eq_ignore_ascii_case(name))
    }

    /// How far from its centre the filter reaches, in pixels.
    #[must_use]
    pub fn support(self) -> f64 {
        match self {
            Filter::Impulse => 0.5,
            Filter::Lanczos6 => 3.0,
            _ => 2.0,
        }
    }

    /// The filter's weight at distance `x`, in pixels.
    #[must_use]
    pub fn weight(self, x: f64) -> f64 {
        let x = x.abs();
        match self {
            Filter::Impulse => f64::from(u8::from(x < 0.5)),
            Filter::Cubic => bc_cubic(0.0, 0.0, x),
            Filter::Keys => bc_cubic(0.0, 0.5, x),
            Filter::Simon => bc_cubic(0.0, 0.75, x),
            Filter::Rifman => bc_cubic(0.0, 1.0, x),
            Filter::Mitchell => bc_cubic(1.0 / 3.0, 1.0 / 3.0, x),
            Filter::Parzen => bc_cubic(1.0, 0.0, x),
            Filter::Notch => bc_cubic(1.5, -0.25, x),
            Filter::Lanczos4 => lanczos(2.0, x),
            Filter::Lanczos6 => lanczos(3.0, x),
        }
    }
}

/// The Mitchell–Netravali cubics: B blurs, C sharpens.
fn bc_cubic(b: f64, c: f64, x: f64) -> f64 {
    let (x2, x3) = (x * x, x * x * x);
    if x < 1.0 {
        ((12.0 - 9.0 * b - 6.0 * c) * x3 + (-18.0 + 12.0 * b + 6.0 * c) * x2 + (6.0 - 2.0 * b)) / 6.0
    } else if x < 2.0 {
        ((-b - 6.0 * c) * x3 + (6.0 * b + 30.0 * c) * x2 + (-12.0 * b - 48.0 * c) * x + (8.0 * b + 24.0 * c)) / 6.0
    } else {
        0.0
    }
}

fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        1.0
    } else {
        let px = std::f64::consts::PI * x;
        px.sin() / px
    }
}

fn lanczos(a: f64, x: f64) -> f64 {
    if x < a { sinc(x) * sinc(x / a) } else { 0.0 }
}

/// A 2D affine transform: `x' = a x + b y + c`, `y' = d x + e y + f`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine(pub [[f64; 3]; 2]);

impl Affine {
    pub const IDENTITY: Affine = Affine([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);

    #[must_use]
    pub fn translate(x: f64, y: f64) -> Affine {
        Affine([[1.0, 0.0, x], [0.0, 1.0, y]])
    }

    #[must_use]
    pub fn scale(x: f64, y: f64) -> Affine {
        Affine([[x, 0.0, 0.0], [0.0, y, 0.0]])
    }

    /// Counter-clockwise when y is up.
    #[must_use]
    pub fn rotate(degrees: f64) -> Affine {
        let (s, c) = degrees.to_radians().sin_cos();
        Affine([[c, -s, 0.0], [s, c, 0.0]])
    }

    /// `x' = x + sx y`, `y' = y + sy x`.
    #[must_use]
    pub fn skew(sx: f64, sy: f64) -> Affine {
        Affine([[1.0, sx, 0.0], [sy, 1.0, 0.0]])
    }

    /// `self` after `other`: applies `other` first.
    #[must_use]
    pub fn then_after(self, other: Affine) -> Affine {
        let (a, b) = (self.0, other.0);
        let mut out = [[0.0; 3]; 2];
        for i in 0..2 {
            for j in 0..3 {
                out[i][j] = a[i][0] * b[0][j] + a[i][1] * b[1][j] + if j == 2 { a[i][2] } else { 0.0 };
            }
        }
        Affine(out)
    }

    #[must_use]
    pub fn apply(self, [x, y]: [f64; 2]) -> [f64; 2] {
        let m = self.0;
        [m[0][0] * x + m[0][1] * y + m[0][2], m[1][0] * x + m[1][1] * y + m[1][2]]
    }

    /// The inverse, unless the transform squashes the plane flat.
    #[must_use]
    pub fn inverse(self) -> Option<Affine> {
        let [[a, b, c], [d, e, f]] = self.0;
        let det = a * e - b * d;
        if !det.is_finite() || det.abs() < 1e-12 {
            return None;
        }
        let (ia, ib, id, ie) = (e / det, -b / det, -d / det, a / det);
        Some(Affine([[ia, ib, -(ia * c + ib * f)], [id, ie, -(id * c + ie * f)]]))
    }

    #[must_use]
    pub fn is_identity(self) -> bool {
        self == Self::IDENTITY
    }

    /// A transform built with y up, from an input `in_height` high to an
    /// output `out_height` high (Nuke's convention), as the engine's y-down
    /// transform: `flip(out) · self · flip(in)`, where `flip(h)` is
    /// `y → h − y`.
    #[must_use]
    pub fn y_down(self, in_height: f64, out_height: f64) -> Affine {
        let flip = |h: f64| Affine([[1.0, 0.0, 0.0], [0.0, -1.0, h]]);
        flip(out_height).then_after(self).then_after(flip(in_height))
    }
}

/// Filter positions are snapped to 1/64 of a pixel, as Nuke's are.
const STEPS: f64 = 64.0;

/// A millionth of a pixel (2^-20): positions this close to a boundary
/// (a pixel edge for Impulse, a half step for the snapping) count as on
/// it. A move like a 0.3 skew puts positions on boundaries in principle,
/// and rounding noise would otherwise pick the side; this way they go as
/// an exact tie does, and the GPU kernel agrees.
const NEAR: f64 = 1.0 / 1_048_576.0;

/// A rectangle of one layer's input pixels, copied out of its tiles; zero
/// outside.
#[derive(Debug)]
pub struct Source {
    pub rect: Rect,
    pub px: Vec<[f32; 4]>,
}

impl Source {
    /// `layer` of `input` over `rect` (zero outside its data window).
    #[must_use]
    pub fn gather(input: &Input, layer: &str, rect: Rect) -> Source {
        let rect = rect.intersect(&input.info.data_window);
        let (w, h) = (rect.width() as usize, rect.height() as usize);
        let mut px = vec![[0.0; 4]; w * h];
        for id in rect.tiles() {
            let plane = input.plane(layer, id);
            let part = id.rect().intersect(&rect);
            for y in part.y0..part.y1 {
                let row = (y - rect.y0) as usize * w;
                for x in part.x0..part.x1 {
                    px[row + (x - rect.x0) as usize] = plane.px[Plane::index(id, x, y)];
                }
            }
        }
        Source { rect, px }
    }

    #[inline]
    fn get(&self, x: i64, y: i64) -> [f32; 4] {
        let r = self.rect;
        if x < i64::from(r.x0) || y < i64::from(r.y0) || x >= i64::from(r.x1) || y >= i64::from(r.y1) {
            return [0.0; 4];
        }
        self.px[(y - i64::from(r.y0)) as usize * r.width() as usize + (x - i64::from(r.x0)) as usize]
    }
}

/// One transform, ready to render tiles.
#[derive(Clone, Debug)]
pub struct Warp {
    pub(crate) forward: Affine,
    pub(crate) inverse: Affine,
    /// The input's axes are swapped before the two passes (near a quarter
    /// turn).
    pub(crate) swap: bool,
    /// `forward`, after the swap.
    pub(crate) m: [[f64; 3]; 2],
    /// How much the filter widens along each pass: across (rows) and down
    /// (columns), in the swapped frame.
    pub(crate) wide_x: f64,
    pub(crate) wide_y: f64,
    pub(crate) filter: Filter,
}

impl Warp {
    /// The warp for `forward`, which maps input positions to output
    /// positions, y down; `None` when it squashes the image flat.
    #[must_use]
    pub fn new(forward: Affine, filter: Filter) -> Option<Warp> {
        let inverse = forward.inverse()?;
        let [[a, b, tx], [c, d, ty]] = forward.0;
        // Near a quarter turn, |d| < |c|: swapping the input's x and y,
        // which moves whole pixels and loses nothing, leaves a transform
        // whose column pass is well behaved.
        let swap = d.abs() < c.abs();
        let m = if swap { [[b, a, tx], [d, c, ty]] } else { [[a, b, tx], [c, d, ty]] };
        // The filter widens by how much the whole transform shrinks the
        // input along each of its axes, not by each pass's own stretch: a
        // plain turn shrinks nothing.
        let wide_x = (1.0 / m[0][0].hypot(m[1][0])).max(1.0);
        let wide_y = (1.0 / m[0][1].hypot(m[1][1])).max(1.0);
        Some(Warp { forward, inverse, swap, m, wide_x, wide_y, filter })
    }

    /// How far, in input pixels, the filter reaches around a point, along
    /// either axis, with a pixel to spare.
    fn margin(&self) -> f64 {
        // The column pass samples columns up to the row pass's reach either
        // side, each at its own height, which can lie that much further off.
        let s = self.filter.support();
        s * (2.0 * self.wide_x + self.wide_y) + 2.0
    }

    /// The input pixels needed to render `out`.
    #[must_use]
    pub fn source(&self, out: Rect) -> Rect {
        if out.is_empty() {
            return Rect::EMPTY;
        }
        bounds(self.inverse, out, self.margin())
    }

    /// Where the output can be other than zero, for input pixels in
    /// `window`.
    #[must_use]
    pub fn window(&self, window: Rect) -> Rect {
        if window.is_empty() {
            return Rect::EMPTY;
        }
        let s = self.filter.support();
        let reach = (s * (self.wide_x + self.wide_y)).ceil() as i32 + 2;
        bounds(self.forward, window.expand(reach, reach), 0.0)
    }

    /// The output over `out`, from `src`, which must hold [`Warp::source`]
    /// of it. Rows from the top.
    #[must_use]
    pub fn render(&self, src: &Source, out: Rect) -> Vec<[f32; 4]> {
        let [[a, b, tx], [c, d, ty]] = self.m;
        let (w, h) = (out.width() as usize, out.height() as usize);
        let get = |i: i64, j: i64| if self.swap { src.get(j, i) } else { src.get(i, j) };
        // Which axis each pass runs along, for Impulse's tie-break.
        let (first_is_y, second_is_y) = (!self.swap, self.swap);

        // Pass two samples, on output row y1, input x = (x2 − tx − (b/d)(y1 −
        // ty)) / e: find the columns it reaches across the whole tile.
        let e = a - b * c / d;
        let x_at = |x2: f64, y1: f64| (x2 - tx - b / d * (y1 - ty)) / e;
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for (x2, y1) in [(out.x0, out.y0), (out.x1, out.y0), (out.x0, out.y1), (out.x1, out.y1)] {
            let x = x_at(f64::from(x2), f64::from(y1));
            lo = lo.min(x);
            hi = hi.max(x);
        }
        let reach = self.filter.support() * self.wide_x + 2.0;
        let (i0, i1) = ((lo - reach).floor() as i64, (hi + reach).ceil() as i64);
        let cols = (i1 - i0).max(0) as usize;

        // Pass one: input column i, output row centre y1, from input height
        // y = (y1 − c x − ty) / d.
        let mut mid = vec![[0.0f32; 4]; cols * h];
        for row in 0..h {
            let y1 = f64::from(out.y0) + row as f64 + 0.5;
            for col in 0..cols {
                let i = i0 + col as i64;
                let y = (y1 - c * (i as f64 + 0.5) - ty) / d;
                mid[row * cols + col] = sample(|j| get(i, j), y, self.wide_y, self.filter, first_is_y);
            }
        }

        // Pass two, along each output row.
        let mut px = vec![[0.0f32; 4]; w * h];
        for row in 0..h {
            let y1 = f64::from(out.y0) + row as f64 + 0.5;
            let line = &mid[row * cols..(row + 1) * cols];
            for col in 0..w {
                let x2 = f64::from(out.x0) + col as f64 + 0.5;
                let x = x_at(x2, y1);
                let at = |k: i64| {
                    let k = k - i0;
                    if k < 0 || k as usize >= cols { [0.0; 4] } else { line[k as usize] }
                };
                px[row * w + col] = sample(at, x, self.wide_x, self.filter, second_is_y);
            }
        }
        px
    }
}

/// The pixel bounds of `rect` mapped through `m`, grown by `margin`.
fn bounds(m: Affine, rect: Rect, margin: f64) -> Rect {
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in [
        [f64::from(rect.x0), f64::from(rect.y0)],
        [f64::from(rect.x1), f64::from(rect.y0)],
        [f64::from(rect.x0), f64::from(rect.y1)],
        [f64::from(rect.x1), f64::from(rect.y1)],
    ] {
        let q = m.apply(p);
        for k in 0..2 {
            lo[k] = lo[k].min(q[k]);
            hi[k] = hi[k].max(q[k]);
        }
    }
    let clamp = |v: f64| v.clamp(-1e9, 1e9) as i32;
    Rect::new(
        clamp((lo[0] - margin).floor()),
        clamp((lo[1] - margin).floor()),
        clamp((hi[0] + margin).ceil()),
        clamp((hi[1] + margin).ceil()),
    )
}

/// The value at `pos` along a line, where pixel `k` covers `k..k+1`.
/// `widen` stretches the filter when the image shrinks. `along_y` picks
/// Impulse's tie-break: on a boundary between two pixels Nuke takes the
/// lower one on screen, which is the later row and the earlier column.
fn sample(value: impl Fn(i64) -> [f32; 4], pos: f64, widen: f64, filter: Filter, along_y: bool) -> [f32; 4] {
    if filter == Filter::Impulse {
        let k = if along_y { (pos + NEAR).floor() } else { (pos - NEAR).ceil() - 1.0 };
        return value(k as i64);
    }
    let centre = pos - 0.5;
    let reach = filter.support() * widen;
    let (k0, k1) = ((centre - reach).ceil() as i64, (centre + reach).floor() as i64);
    let (mut sum, mut total) = ([0.0f64; 4], 0.0);
    for k in k0..=k1 {
        let v = (k as f64 - centre) / widen * STEPS;
        let at = (v + (NEAR * STEPS).copysign(v)).round() / STEPS;
        let wgt = filter.weight(at);
        if wgt == 0.0 {
            continue;
        }
        let v = value(k);
        for s in 0..4 {
            sum[s] += wgt * f64::from(v[s]);
        }
        total += wgt;
    }
    if total == 0.0 {
        return [0.0; 4];
    }
    std::array::from_fn(|s| (sum[s] / total) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cubics_sum_to_one() {
        for f in Filter::ALL.into_iter().filter(|f| *f != Filter::Impulse) {
            for phase in [0.0, 0.25, 0.5] {
                let s: f64 = (-8..=8).map(|i| f.weight(f64::from(i) + phase)).sum();
                assert!((s - 1.0).abs() < 0.03, "{f:?} at {phase}: {s}");
            }
        }
    }

    #[test]
    fn the_inverse_undoes() {
        let m = Affine::translate(4.0, -3.0).then_after(Affine::rotate(15.0)).then_after(Affine::scale(1.2, 0.9));
        let p = [3.0, 7.0];
        let back = m.inverse().unwrap().apply(m.apply(p));
        assert!((back[0] - p[0]).abs() < 1e-12 && (back[1] - p[1]).abs() < 1e-12);
    }

    #[test]
    fn y_down_flips_a_move_up_into_a_move_up_the_screen() {
        // Up 2 in Nuke is 2 fewer rows from the top.
        let m = Affine::translate(0.0, 2.0).y_down(24.0, 24.0);
        assert_eq!(m.apply([5.0, 10.0]), [5.0, 8.0]);
    }
}
