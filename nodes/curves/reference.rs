// SPDX-License-Identifier: MIT OR Apache-2.0
//! Curves operates on the chosen RGB layer. Prepare the shape once per
//! evaluation, then share the knots with the graph editor and GPU.

use protostar_engine::{Ctx, ImageInfo, Input, Op, Result, Tile, TileId};
use protostar_graph::curve;
use std::sync::Arc;

pub const CHANNELS: [&str; 4] = ["master", "red", "green", "blue"];

/// Each knot stores x, y and a slope. The last component keeps the same
/// layout as one vec4 in the GPU job buffer.
#[derive(Clone, Debug, Default)]
pub struct Transfer {
    pub(crate) knots: Vec<[f32; 4]>,
}

impl Transfer {
    /// Inputs have been validated by the graph. A diagonal needs no
    /// arithmetic, even for negative and out-of-range samples.
    #[must_use]
    pub fn new(points: &[[f64; 2]]) -> Self {
        if points.len() < 2 || points.iter().all(|[x, y]| x == y) {
            return Self::default();
        }
        let mut knots: Vec<_> = points.iter().map(|&[x, y]| [x as f32, y as f32, 0., 0.]).collect();
        let slope = |a: [f32; 4], b: [f32; 4]| (b[1] - a[1]) / (b[0] - a[0]);
        let last = knots.len() - 1;
        knots[0][2] = slope(knots[0], knots[1]);
        knots[last][2] = slope(knots[last - 1], knots[last]);
        // A harmonic mean bounds the tangent by twice the smaller
        // secant. Zero at a reversal keeps each segment inside its ends.
        for i in 1..last {
            let a = slope(knots[i - 1], knots[i]);
            let b = slope(knots[i], knots[i + 1]);
            knots[i][2] = if a * b > 0. { 2. * a * b / (a + b) } else { 0. };
        }
        Self { knots }
    }

    #[must_use]
    pub fn sample(&self, x: f32, smooth: bool, outside: &str) -> f32 {
        let k = &self.knots;
        if k.is_empty() || !x.is_finite() {
            return x;
        }
        let tail = |p: [f32; 4]| {
            let slope = match outside {
                "hold" => 0.,
                "extend" => p[2],
                _ => 1.,
            };
            p[1] + (x - p[0]) * slope
        };
        if x <= k[0][0] {
            return tail(k[0]);
        }
        if x >= k[k.len() - 1][0] {
            return tail(k[k.len() - 1]);
        }
        let j = k.partition_point(|p| p[0] <= x);
        let (a, b) = (k[j - 1], k[j]);
        let width = b[0] - a[0];
        let t = (x - a[0]) / width;
        let dy = b[1] - a[1];
        if !smooth {
            return a[1] + dy * t;
        }
        let m = width * a[2];
        let n = width * b[2];
        a[1] + t * (m + t * (3. * dy - 2. * m - n + t * (m + n - 2. * dy)))
    }
}

pub(crate) fn transfers(ctx: &Ctx<'_>) -> Result<Vec<Transfer>> {
    CHANNELS
        .iter()
        .map(|name| {
            let points = curve::points(ctx.param(name)?).map_err(|e| ctx.error(e))?;
            Ok(Transfer::new(&points))
        })
        .collect()
}

#[derive(Debug, Default)]
pub struct Curves;

impl Op for Curves {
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
        let curves = transfers(ctx)?;
        let smooth = ctx.str("interpolation")? == "smooth";
        let outside = ctx.str("outside")?;
        let input = inputs[0].as_ref().ok_or_else(|| ctx.error("needs its in input connected"))?;
        let mut plane = input.plane(layer, tile);
        if curves.iter().any(|c| !c.knots.is_empty()) {
            let mut adjusted = (*plane).clone();
            for px in &mut adjusted.px {
                for (i, c) in px[..3].iter_mut().enumerate() {
                    let v = curves[0].sample(*c, smooth, outside);
                    *c = curves[i + 1].sample(v, smooth, outside);
                }
            }
            plane = Arc::new(adjusted);
        }
        out.layers.insert(layer.to_owned(), plane);
        Ok(out)
    }
}
