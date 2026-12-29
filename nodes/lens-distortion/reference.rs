// SPDX-License-Identifier: MIT OR Apache-2.0
//! Manual radial lens. The same output-to-source mapping drives the image,
//! float UV export, coverage preview and source tile bounds.
use crate::st_map::sample::Filter;
use protostar_engine::{Ctx, ImageInfo, Input, LayerInfo, Op, Precision, Rect, Result, Tile, TileId};
use std::sync::Arc;

#[derive(Debug, Default)]
pub struct LensDistortion;

#[derive(Clone, Copy)]
pub(crate) struct Lens {
    pub center: [f64; 2],
    pub unit: [f64; 2],
    pub k: [f64; 2],
    pub limit: f64,
    pub inverse: bool,
}

impl Lens {
    pub(crate) fn new(ctx: &Ctx<'_>, src: &ImageInfo) -> Result<Self> {
        let offset = ctx.numbers("center")?;
        let aspect = match ctx.f64("pixel_aspect")? {
            0. => src.format.aspect,
            a => a,
        };
        let w = f64::from(src.format.width);
        let h = f64::from(src.format.height);
        if !aspect.is_finite() || aspect <= 0. || w <= 0. || h <= 0. {
            return Err(ctx.error("The lens needs a positive format and pixel aspect."));
        }
        let norm = 0.5 * (w * aspect).hypot(h);
        let center = [w * 0.5 + offset[0], h * 0.5 + offset[1]];
        let k = [ctx.f64("k1")?, ctx.f64("k2")?];
        let unit = [aspect / norm, 1. / norm];
        let inverse = ctx.str("direction")? == "redistort";
        // Stop at the first fold, where 1 + 3k1*r² + 5k2*r⁴ changes sign.
        // Work in reciprocal r² to include the single-coefficient case.
        let b = 3. * k[0];
        let d = b * b - 20. * k[1];
        let fold = if d > 0. && d.sqrt() > b { (2. / (d.sqrt() - b)).sqrt() } else { f64::INFINITY };
        let pad = ctx.f64("overscan")?;
        let max_r =
            ((w * 0.5 + offset[0].abs() + pad + 1.) * unit[0]).hypot((h * 0.5 + offset[1].abs() + pad + 1.) * unit[1]);
        let mut lens = Self { center, unit, k, inverse, limit: max_r.min(fold) };
        if inverse {
            while lens.limit < fold && lens.distort(lens.limit) < max_r {
                lens.limit = (2. * lens.limit).min(fold);
            }
        }
        Ok(lens)
    }
    fn gain(self, r: f64) -> f64 {
        1. + r * r * (self.k[0] + r * r * self.k[1])
    }
    fn distort(self, r: f64) -> f64 {
        r * self.gain(r)
    }
    fn solve(self, rd: f64) -> f64 {
        if rd == 0. {
            return 0.;
        }
        let (mut lo, mut hi) = (0., self.limit);
        let mut r = rd.min(hi);
        // Newton in the monotone branch, with bisection at a weak slope.
        for _ in 0..24 {
            let error = self.distort(r) - rd;
            if error.abs() < 1e-12 {
                break;
            }
            if error < 0. {
                lo = r;
            } else {
                hi = r;
            }
            let slope = 1. + r * r * (3. * self.k[0] + r * r * 5. * self.k[1]);
            let next = r - error / slope;
            r = if next > lo && next < hi { next } else { (lo + hi) * 0.5 };
        }
        r
    }
    fn source(self, p: [f64; 2]) -> Option<[f32; 2]> {
        if self.k == [0., 0.] {
            return Some(p.map(|v| v as f32));
        }
        let delta = [p[0] - self.center[0], p[1] - self.center[1]];
        let r = (delta[0] * self.unit[0]).hypot(delta[1] * self.unit[1]);
        let gain = if self.inverse {
            if r > self.distort(self.limit) {
                return None;
            }
            if r == 0. { 1. } else { self.solve(r) / r }
        } else {
            if r > self.limit {
                return None;
            }
            self.gain(r)
        };
        Some(std::array::from_fn(|i| (self.center[i] + delta[i] * gain) as f32))
    }

    // A curved edge can extend beyond its endpoints. Bound the radial gain
    // over the entire radius interval, including its interior extremum.
    fn bounds(self, region: Rect, window: Rect) -> Rect {
        if region.is_empty() {
            return Rect::EMPTY;
        }
        if self.k == [0., 0.] {
            return region.intersect(&window);
        }
        let x = [f64::from(region.x0) - self.center[0], f64::from(region.x1) - self.center[0]];
        let y = [f64::from(region.y0) - self.center[1], f64::from(region.y1) - self.center[1]];
        let far = |v: [f64; 2]| v[0].abs().max(v[1].abs());
        let near = |v: [f64; 2]| v[0].max(-v[1]).max(0.);
        let radius = |x: f64, y: f64| (x * self.unit[0]).hypot(y * self.unit[1]);
        let mut a = radius(near(x), near(y));
        let mut b = radius(far(x), far(y));
        if self.inverse {
            let max = self.distort(self.limit);
            if a > max {
                return Rect::EMPTY;
            }
            a = self.solve(a);
            b = self.solve(b.min(max));
        } else {
            if a > self.limit {
                return Rect::EMPTY;
            }
            b = b.min(self.limit);
        }
        let mut min = self.gain(a).min(self.gain(b));
        let mut max = self.gain(a).max(self.gain(b));
        if self.k[1] != 0. {
            let r = (-0.5 * self.k[0] / self.k[1]).sqrt();
            if r > a && r < b {
                min = min.min(self.gain(r));
                max = max.max(self.gain(r));
            }
        }
        if self.inverse {
            (min, max) = (1. / max, 1. / min);
        }
        let interval = |i: usize, v: [f64; 2]| {
            let lo = self.center[i] + (v[0] * min).min(v[0] * max);
            let hi = self.center[i] + (v[1] * min).max(v[1] * max);
            [lo.floor().clamp(-1e8, 1e8) as i32 - 3, hi.ceil().clamp(-1e8, 1e8) as i32 + 3]
        };
        let [l, r] = interval(0, x);
        let [t, b] = interval(1, y);
        Rect::new(l, t, r, b).intersect(&window)
    }
}

impl Op for LensDistortion {
    fn narrows(&self) -> bool {
        true
    }
    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let mut info = inputs[0].cloned().ok_or_else(|| ctx.error("Connect an image to define the lens format."))?;
        Lens::new(ctx, &info)?;
        let pad = ctx.f64("overscan")? as i32;
        info.data_window = info.format_rect().expand(pad, pad);
        if ctx.str("output")? != "image" {
            let mut rgba = LayerInfo::rgba();
            rgba.precision = Precision::Float;
            info.layers = vec![rgba];
            info.attributes = Arc::default();
            info.colour_space = ctx.colour.resolve(ctx.working).unwrap_or(ctx.working).to_owned();
        }
        Ok(info)
    }
    fn request(&self, ctx: &Ctx<'_>, region: Rect, _: usize, info: &ImageInfo) -> Rect {
        if !matches!(ctx.str("output"), Ok("image")) {
            return Rect::EMPTY;
        }
        Lens::new(ctx, info).map_or(Rect::EMPTY, |lens| lens.bounds(region, info.data_window))
    }
    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let src = inputs[0].as_ref().ok_or_else(|| ctx.error("Connect an image."))?;
        let lens = Lens::new(ctx, &src.info)?;
        let filter = Filter::from_ctx(ctx)?;
        let mode = ctx.str("output")?;
        let w = info.format.width as f32;
        let h = info.format.height as f32;
        let mut out = Tile::default();
        for l in &info.layers {
            let plane = crate::painted(tile, |x, y| {
                if !info.data_window.contains(x, y) {
                    return [0.; 4];
                }
                let q = lens.source([f64::from(x) + 0.5, f64::from(y) + 0.5]);
                if mode == "valid" {
                    let v = f32::from(q.is_some_and(|p| filter.valid(p, src.info.data_window)));
                    return [v, v, v, 1.];
                }
                let Some([u, v]) = q else {
                    return [0.; 4];
                };
                if mode == "stmap" {
                    return [u / w, 1. - v / h, 0., 1.];
                }
                filter.at(src, &l.name, [u, v])
            });
            out.layers.insert(l.name.clone(), Arc::new(plane));
        }
        Ok(out)
    }
}
