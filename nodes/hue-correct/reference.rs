// SPDX-License-Identifier: MIT OR Apache-2.0
//! All three adjustments read the same incoming hue. Keep the input's
//! working-space luminance during rotation and saturation, then expose.
use protostar_engine::{Ctx, ImageInfo, Input, Op, Result, Tile, TileId};
use protostar_graph::curve;
use std::sync::Arc;

pub const AXES: [&str; 3] = ["saturation", "hue", "luminance"];

/// RGB sector angle and absolute chroma, also valid for negative inputs.
#[must_use]
pub fn polar([r, g, b]: [f32; 3]) -> Option<(f32, f32, f32)> {
    let hi = r.max(g).max(b);
    let lo = r.min(g).min(b);
    let d = hi - lo;
    if !d.is_finite() || d <= 1e-8 {
        return None;
    }
    let h = if hi == r {
        (g - b) / d
    } else if hi == g {
        2. + (b - r) / d
    } else {
        4. + (r - g) / d
    };
    let relative = d / hi.abs().max(lo.abs());
    // Ease out on near-neutral pixels to avoid magnifying chroma noise.
    let t = ((relative - 0.02) / 0.08).clamp(0., 1.);
    if t == 0. {
        return None;
    }
    Some(((h * 60.).rem_euclid(360.), d, t * t * (3. - 2. * t)))
}

#[must_use]
pub fn wheel(h: f32) -> [f32; 3] {
    let x = h.rem_euclid(360.) / 60.;
    [(x - 3.).abs() - 1., 2. - (x - 2.).abs(), 2. - (x - 4.).abs()].map(|v| v.clamp(0., 1.))
}

/// Join the last point to the first through red, with zero slope at
/// every handle. No duplicate 360-degree point is stored.
#[must_use]
pub fn sample(points: &[[f32; 2]], h: f32) -> f32 {
    let j = points.partition_point(|p| p[0] <= h);
    let [mut a, y] = points[if j == 0 { points.len() - 1 } else { j - 1 }];
    let [mut b, z] = points[j % points.len()];
    if j == 0 {
        a -= 360.;
    }
    if j == points.len() {
        b += 360.;
    }
    let t = (h - a) / (b - a);
    y + (z - y) * t * t * (3. - 2. * t)
}

pub(crate) struct Grade {
    pub weights: [f32; 3],
    pub shapes: [Vec<[f32; 2]>; 3],
}

impl Grade {
    pub fn new(ctx: &Ctx<'_>) -> Result<Self> {
        let mut shapes = std::array::from_fn(|_| Vec::new());
        for (dst, name) in shapes.iter_mut().zip(AXES) {
            let v = curve::points(ctx.param(name)?).map_err(|e| ctx.error(e))?;
            *dst = v.iter().map(|p| p.map(|x| x as f32)).collect();
        }
        Ok(Self { weights: crate::despill::luma_weights(ctx)?, shapes })
    }

    fn apply(&self, rgb: [f32; 3]) -> [f32; 3] {
        let Some((h, d, protection)) = polar(rgb) else { return rgb };
        let [sat, shift, stops] = self.shapes.each_ref().map(|s| sample(s, h));
        if sat == 1. && shift == 0. && stops == 0. {
            return rgb;
        }
        let dot = |p: [f32; 3]| self.weights[0] * p[0] + self.weights[1] * p[1] + self.weights[2] * p[2];
        let grey = dot(rgb);
        let rotated = if shift == 0. { rgb } else { wheel(h + shift).map(|v| v * d) };
        let y = dot(rotated);
        let gain = stops.exp2();
        std::array::from_fn(|i| {
            let result = (grey + sat * (rotated[i] - y)) * gain;
            rgb[i] + (result - rgb[i]) * protection
        })
    }
}

#[derive(Debug, Default)]
pub struct HueCorrect;
impl Op for HueCorrect {
    fn narrows(&self) -> bool {
        true
    }
    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let layer = ctx.str("layer")?;
        let info = crate::with_layer(ctx, inputs[0], layer)?;
        crate::needs_rgb(ctx, &info, layer)?;
        Ok(info)
    }
    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let layer = ctx.str("layer")?;
        let mut out = Tile::default();
        if info.layer(layer).is_none() {
            return Ok(out);
        }
        let grade = Grade::new(ctx)?;
        let input = inputs[0].as_ref().ok_or_else(|| ctx.error("needs its in input connected"))?;
        let mut plane = input.plane(layer, tile);
        if grade.shapes.iter().zip([1., 0., 0.]).any(|(s, v)| s.iter().any(|p| p[1] != v)) {
            for p in &mut Arc::make_mut(&mut plane).px {
                let rgb = grade.apply([p[0], p[1], p[2]]);
                p[..3].copy_from_slice(&rgb);
            }
        }
        out.layers.insert(layer.to_owned(), plane);
        Ok(out)
    }
}
