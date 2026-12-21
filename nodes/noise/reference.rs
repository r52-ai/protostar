// SPDX-License-Identifier: MIT OR Apache-2.0
//! Noise: smooth random clouds over the comp's format. The CPU reference,
//! the source of truth for the kernel (ADR 0013).
//!
//! Octaves of Perlin noise are added, each `lacunarity` times finer than
//! the last and `roughness` times as strong, and divided by the sum of
//! their strengths:
//!
//! ```text
//! n = Σ rough^i × noise(p × lac^i / size + o_i) / Σ rough^i
//! v = 0.5 + contrast × n              soft
//! v = 2 × contrast × n                billowy, of |noise|
//! ```
//!
//! held to 0..1 and used to mix the two colours. `o_i` is where octave i
//! starts: scattered by its number and the seed, so the octaves' grids,
//! where Perlin noise is always 0, don't lie on each other. Its z moves with
//! the frame by `speed × lac^i`. The noise repeats every 256, so the
//! starts are worked out in f64 and wrapped there, which keeps f32's
//! precision on any frame. An octave finer than 2 pixels can't be drawn and
//! is left out, but the first.
//!
//! The noise is Grain's (`crate::grain::noise`), Perlin's own table.

use std::hash::Hasher;
use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, Op, Result, Tile, TileId};

use crate::grain::noise;

/// One layer of the noise.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Octave {
    /// Lumps per pixel.
    pub frequency: f32,
    /// Its share of the sum.
    pub strength: f32,
    /// Where the pixel (0, 0) lies in the noise.
    pub origin: [f32; 3],
}

/// Noise's settings at one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct NoiseParams {
    pub turbulence: bool,
    pub contrast: f32,
    pub colours: [[f32; 4]; 2],
    pub octaves: Vec<Octave>,
}

impl NoiseParams {
    /// # Errors
    /// When a setting doesn't read.
    pub fn from_ctx(ctx: &Ctx<'_>) -> Result<Self> {
        let offset = ctx.numbers("offset")?;
        let off = |i: usize| offset.get(i).copied().unwrap_or(0.0);
        let (size, lacunarity, rough) = (ctx.f64("size")?.max(1e-3), ctx.f64("lacunarity")?, ctx.f64("roughness")?);
        let (seed, z) = (ctx.f64("seed")?, ctx.frame * ctx.f64("speed")?);
        let wanted = ctx.f64("octaves")?.round().clamp(1.0, 8.0) as i32;
        let mut octaves = Vec::new();
        for i in 0..wanted {
            let finer = lacunarity.powi(i);
            if i > 0 && size / finer < 2.0 {
                break;
            }
            // Steps of three irrational shares of 256 land evenly and never
            // on a grid line twice.
            let n = seed * 8.0 + f64::from(i) + 1.0;
            let start = [0.618_033_988_7, 0.754_877_666_2, 0.569_840_290_9].map(|s| (n * s).fract() * 256.0);
            let f = finer / size;
            let at = [start[0] - off(0) * f, start[1] - off(1) * f, start[2] + z * finer];
            octaves.push(Octave {
                frequency: f as f32,
                strength: rough.powi(i) as f32,
                origin: at.map(|v| v.rem_euclid(256.0) as f32),
            });
        }
        let total: f32 = octaves.iter().map(|o| o.strength).sum();
        for o in &mut octaves {
            o.strength /= total;
        }
        Ok(Self {
            turbulence: ctx.str("kind")? == "turbulence",
            contrast: ctx.f32("contrast")?,
            colours: [ctx.rgba("dark_colour")?, ctx.rgba("bright_colour")?],
            octaves,
        })
    }

    /// The noise at a pixel, 0 to 1.
    #[must_use]
    pub fn value(&self, x: i32, y: i32) -> f32 {
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        let mut n = 0.0;
        for o in &self.octaves {
            let v = noise(px * o.frequency + o.origin[0], py * o.frequency + o.origin[1], o.origin[2]);
            n += o.strength * if self.turbulence { v.abs() } else { v };
        }
        let v = if self.turbulence { 2.0 * self.contrast * n } else { 0.5 + self.contrast * n };
        v.clamp(0.0, 1.0)
    }

    #[must_use]
    pub fn at(&self, x: i32, y: i32) -> [f32; 4] {
        let t = self.value(x, y);
        let [a, b] = self.colours;
        std::array::from_fn(|s| a[s] + t * (b[s] - a[s]))
    }
}

#[derive(Debug, Default)]
pub struct Noise;

impl Op for Noise {
    fn info(&self, ctx: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        Ok(crate::generated(ctx))
    }

    /// With a speed, the pattern is new each frame.
    fn key(&self, ctx: &Ctx<'_>, hasher: &mut dyn Hasher) -> Result<()> {
        if ctx.f64("speed")? != 0.0 {
            hasher.write_u64(ctx.frame.to_bits());
        }
        Ok(())
    }

    fn render(&self, ctx: &Ctx<'_>, _: &ImageInfo, tile: TileId, _: &[Option<Input>]) -> Result<Tile> {
        let p = NoiseParams::from_ctx(ctx)?;
        let mut out = Tile::default();
        out.layers.insert("rgba".to_owned(), Arc::new(crate::painted(tile, |x, y| p.at(x, y))));
        Ok(out)
    }
}
