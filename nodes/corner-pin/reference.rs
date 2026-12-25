// SPDX-License-Identifier: MIT OR Apache-2.0
//! CornerPin: puts the image's four corners on four points, as if it were
//! printed on a flat card seen in perspective. The CPU reference, the source
//! of truth for the kernel (ADR 0013).
//!
//! The map from the image to the frame is the one projective map that takes
//! the format's corners to the four points. Its inverse `H` gives, for each
//! output position, the place in the image it shows:
//!
//! ```text
//! (u, v, w) = H (x, y, 1)      from = (u / w, v / w)      nothing where w ≤ 0
//! ```
//!
//! The image is read there by blending the four nearest pixels, with nothing
//! past its edge, so the edge is one pixel soft. Where the image is made
//! smaller, `n × n` such reads spread over each output pixel are averaged, `n`
//! being how much smaller, up to 8. Every layer moves together.

use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, LayerSet, Op, Rect, Result, Tile, TileId};

/// The most reads across a pixel.
const MOST: i32 = 8;

/// What a CornerPin does at one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pin {
    /// Output positions to image positions, row by row.
    pub h: [[f32; 3]; 3],
    /// Reads across each pixel.
    pub n: i32,
    pub solid: bool,
}

type M = [[f64; 3]; 3];

/// The map taking the unit square's corners, clockwise from the top left,
/// to `c`; `None` when three of them are in line.
pub(crate) fn from_square(c: [[f64; 2]; 4]) -> Option<M> {
    let [a, b, e, d] = c;
    let s = [a[0] - b[0] + e[0] - d[0], a[1] - b[1] + e[1] - d[1]];
    let p = [b[0] - e[0], b[1] - e[1]];
    let q = [d[0] - e[0], d[1] - e[1]];
    let det = p[0] * q[1] - q[0] * p[1];
    if det.abs() < 1e-9 {
        return None;
    }
    let g = (s[0] * q[1] - q[0] * s[1]) / det;
    let h = (p[0] * s[1] - s[0] * p[1]) / det;
    Some([
        [b[0] - a[0] + g * b[0], d[0] - a[0] + h * d[0], a[0]],
        [b[1] - a[1] + g * b[1], d[1] - a[1] + h * d[1], a[1]],
        [g, h, 1.0],
    ])
}

pub(crate) fn inverse(m: &M) -> Option<M> {
    let c = |r: usize, k: usize| {
        let (r1, r2, k1, k2) = ((r + 1) % 3, (r + 2) % 3, (k + 1) % 3, (k + 2) % 3);
        m[r1][k1] * m[r2][k2] - m[r1][k2] * m[r2][k1]
    };
    let det = m[0][0] * c(0, 0) + m[0][1] * c(0, 1) + m[0][2] * c(0, 2);
    if det.abs() < 1e-12 {
        return None;
    }
    Some(std::array::from_fn(|r| std::array::from_fn(|k| c(k, r) / det)))
}

impl Pin {
    /// `None` when the corners leave nothing to see.
    ///
    /// # Errors
    /// When a setting doesn't read.
    pub fn from_ctx(ctx: &Ctx<'_>, info: &ImageInfo) -> Result<Option<Self>> {
        let point = |name: &str| -> Result<[f64; 2]> {
            let n = ctx.numbers(name)?;
            Ok([0, 1].map(|i| n.get(i).copied().unwrap_or(0.0)))
        };
        let to = [point("top_left")?, point("top_right")?, point("bottom_right")?, point("bottom_left")?];
        let solid = ctx.bool("solid")?;
        let (w, h) = (f64::from(info.format.width), f64::from(info.format.height));
        let Some(inv) = from_square(to).and_then(|m| inverse(&m)) else { return Ok(None) };
        let m: M = [inv[0].map(|v| v * w), inv[1].map(|v| v * h), inv[2]];
        // How far one step across the output goes in the image, at the
        // corners and the middle.
        let at = |x: f64, y: f64| {
            let r = m.map(|r| r[0] * x + r[1] * y + r[2]);
            (r[2] > 1e-9).then(|| [r[0] / r[2], r[1] / r[2]])
        };
        let middle = [0, 1].map(|i| to.iter().map(|c| c[i]).sum::<f64>() / 4.0);
        let mut step = 1.0f64;
        for [x, y] in to.into_iter().chain([middle]) {
            for [dx, dy] in [[0.5, 0.0], [0.0, 0.5]] {
                if let (Some(a), Some(b)) = (at(x - dx, y - dy), at(x + dx, y + dy)) {
                    step = step.max((a[0] - b[0]).hypot(a[1] - b[1]));
                }
            }
        }
        // A hair over 1 is still 1: an image that isn't shrunk stays sharp.
        let n = ((step - 0.05).ceil().min(f64::from(MOST)) as i32).max(1);
        Ok(Some(Self { h: m.map(|r| r.map(|v| v as f32)), n, solid }))
    }

    fn from(&self, x: f32, y: f32) -> Option<[f32; 2]> {
        let r = self.h.map(|r| r[0] * x + r[1] * y + r[2]);
        (r[2] > 1e-9).then(|| [r[0] / r[2], r[1] / r[2]])
    }

    /// The part of the image `region` of the output shows.
    #[must_use]
    pub fn source(&self, region: Rect, window: Rect) -> Rect {
        if region.is_empty() {
            return Rect::EMPTY;
        }
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for x in [region.x0, region.x1] {
            for y in [region.y0, region.y1] {
                // Past the horizon: any of the image may show.
                let Some(p) = self.from(x as f32, y as f32) else { return window };
                for i in 0..2 {
                    lo[i] = lo[i].min(p[i]);
                    hi[i] = hi[i].max(p[i]);
                }
            }
        }
        let far = |v: f32| v.clamp(-1e8, 1e8) as i32;
        Rect::new(far(lo[0].floor()) - 2, far(lo[1].floor()) - 2, far(hi[0].ceil()) + 2, far(hi[1].ceil()) + 2)
            .intersect(&window)
    }

    /// What the kernel takes: `H`'s rows, with `n` and `solid` after two.
    #[must_use]
    pub fn packed(&self, solid: bool) -> Vec<[f32; 4]> {
        let [a, b, c] = self.h;
        vec![[a[0], a[1], a[2], self.n as f32], [b[0], b[1], b[2], f32::from(u8::from(solid))], [c[0], c[1], c[2], 0.0]]
    }

    /// The output pixel `(x, y)`; `pixel` gives the image's, with 0 outside.
    pub fn at(&self, x: i32, y: i32, pixel: impl Fn(i32, i32) -> [f32; 4]) -> [f32; 4] {
        let n = self.n as f32;
        let mut sum = [0.0f32; 4];
        for j in 0..self.n {
            for i in 0..self.n {
                let (px, py) = (x as f32 + (i as f32 + 0.5) / n, y as f32 + (j as f32 + 0.5) / n);
                let Some([u, v]) = self.from(px, py) else { continue };
                if !(u.abs() < 1e8 && v.abs() < 1e8) {
                    continue;
                }
                let (u, v) = (u - 0.5, v - 0.5);
                let (fu, fv) = (u.floor(), v.floor());
                let (tu, tv) = (u - fu, v - fv);
                let (iu, iv) = (fu as i32, fv as i32);
                let [a, b] = [pixel(iu, iv), pixel(iu + 1, iv)];
                let [c, d] = [pixel(iu, iv + 1), pixel(iu + 1, iv + 1)];
                for s in 0..4 {
                    let top = a[s] + tu * (b[s] - a[s]);
                    let low = c[s] + tu * (d[s] - c[s]);
                    sum[s] += top + tv * (low - top);
                }
            }
        }
        sum.map(|v| v / (n * n))
    }
}

#[derive(Debug, Default)]
pub struct CornerPin;

impl Op for CornerPin {
    fn narrows(&self) -> bool {
        true
    }

    fn input_layers(&self, _: &Ctx<'_>, layers: &LayerSet, _: usize, _: &ImageInfo) -> LayerSet {
        layers.clone()
    }

    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let mut info = inputs[0].cloned().ok_or_else(|| ctx.error("needs its in input connected"))?;
        info.data_window = if Pin::from_ctx(ctx, &info)?.is_some() { info.format_rect() } else { Rect::EMPTY };
        Ok(info)
    }

    fn request(&self, ctx: &Ctx<'_>, region: Rect, _: usize, info: &ImageInfo) -> Rect {
        match Pin::from_ctx(ctx, info) {
            Ok(Some(p)) => p.source(region, info.data_window),
            _ => Rect::EMPTY,
        }
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let input = inputs[0].as_ref().ok_or_else(|| ctx.error("needs its in input connected"))?;
        let mut out = Tile::default();
        let Some(pin) = Pin::from_ctx(ctx, &input.info)? else { return Ok(out) };
        let window = input.info.data_window;
        for l in &info.layers {
            let solid = pin.solid && l.name == "rgba";
            let plane = crate::painted(tile, |x, y| {
                pin.at(x, y, |u, v| {
                    if u < window.x0 || v < window.y0 || u >= window.x1 || v >= window.y1 {
                        return [0.0; 4];
                    }
                    let mut p = input.pixel(&l.name, u, v);
                    if solid {
                        p[3] = 1.0;
                    }
                    p
                })
            });
            out.layers.insert(l.name.clone(), Arc::new(plane));
        }
        Ok(out)
    }
}
