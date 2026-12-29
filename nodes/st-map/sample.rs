// SPDX-License-Identifier: MIT OR Apache-2.0
//! The lens and ST map use the same continuous pixel centres and black exterior.
use protostar_engine::{Ctx, Input, Rect, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Filter {
    Linear,
    Cubic,
    Nearest,
}

impl Filter {
    pub(crate) fn from_ctx(ctx: &Ctx<'_>) -> Result<Self> {
        Ok(match ctx.str("filter")? {
            "nearest" => Self::Nearest,
            "cubic" => Self::Cubic,
            _ => Self::Linear,
        })
    }

    pub(crate) fn taps(self) -> f64 {
        match self {
            Self::Nearest => 1.,
            Self::Linear => 4.,
            Self::Cubic => 16.,
        }
    }

    /// A full footprint is required for a white valid-area preview.
    pub(crate) fn valid(self, [x, y]: [f32; 2], w: Rect) -> bool {
        let inside = |t: f32, lo: i32, hi: i32| match self {
            Self::Nearest => t >= lo as f32 && t < hi as f32,
            _ => {
                let i = t - 0.5;
                let pad = i32::from(self == Self::Cubic && i.fract() != 0.);
                i.floor() >= (lo + pad) as f32 && i.ceil() < (hi - pad) as f32
            }
        };
        inside(x, w.x0, w.x1) && inside(y, w.y0, w.y1)
    }

    pub(crate) fn at(self, source: &Input, layer: &str, [x, y]: [f32; 2]) -> [f32; 4] {
        if !(x.abs() < 1e8 && y.abs() < 1e8) {
            return [0.; 4];
        }
        let px = |x, y| source.pixel(layer, x, y);
        if self == Self::Nearest {
            return px(x.floor() as i32, y.floor() as i32);
        }
        let [u, v] = [x - 0.5, y - 0.5];
        let (i, j) = (u.floor() as i32, v.floor() as i32);
        let (a, b) = (u - i as f32, v - j as f32);
        if a == 0. && b == 0. {
            return px(i, j);
        }
        if self == Self::Linear {
            let lerp = |l: [f32; 4], r: [f32; 4], t: f32| std::array::from_fn(|k| l[k] + t * (r[k] - l[k]));
            let line = |j| lerp(px(i, j), px(i + 1, j), a);
            return lerp(line(j), line(j + 1), b);
        }
        // Interpolating Catmull-Rom. Preserve negative and HDR scene values.
        let weights = |t: f32| {
            let s = 1. - t;
            [-0.5 * t * s * s, 1. + t * t * (1.5 * t - 2.5), 1. + s * s * (1.5 * s - 2.5), -0.5 * s * t * t]
        };
        let mut sum = [0.; 4];
        for (row, wy) in weights(b).into_iter().enumerate() {
            for (col, wx) in weights(a).into_iter().enumerate() {
                let p = px(i + col as i32 - 1, j + row as i32 - 1);
                for k in 0..4 {
                    sum[k] += p[k] * wx * wy;
                }
            }
        }
        sum
    }
}
