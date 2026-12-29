// SPDX-License-Identifier: MIT OR Apache-2.0
//! Grain: adds film grain, a different random texture in each channel and
//! on each frame. The CPU reference, the source of truth for the kernel
//! (ADR 0013).
//!
//! This is Nuke's Grain gizmo (Grain2), its graph read from the gizmo and
//! checked by sampling Nuke: three Noise nodes, one a channel, then
//!
//! ```text
//! n   = fBm(R(x / size, y / size, frame + k × seed + irregularity / 2)) × LEVEL
//! out = max(minimum, c + amount × n × (c × intensity + black))
//! out = c + (out − c) × alpha                       with Through alpha
//! ```
//!
//! `k` is 1, 2 and 3 for red, green and blue; `R` turns the noise space by
//! `irregularity × 45°` about y and then about x, which hides the noise's
//! grid (the noise repeats every 256, so the turned z, large at late
//! frames, is wrapped into 0..256 in f64 first, keeping f32's precision); `fBm` sums two octaves of Perlin noise, each twice as fine and
//! half as strong, fewer when the size is small (Nuke's Nyquist clip: one
//! octave up to 2 pixels, then one more each time the size doubles).
//! `amount` is ours, 1 being Nuke's grain; everything else is Grain2's.
//!
//! The noise is Ken Perlin's improved noise (2002), his permutation, with
//! the cubic fade `3t² − 2t³`: Nuke's `noise()` is the same function with
//! its own permutation, which is Foundry's and not copied, so the grain's
//! pattern differs from Nuke's while its size and look match. Nuke's
//! permutation gives noise about 1.13 times quieter, so `LEVEL` scales
//! ours to Nuke's strength: the same settings give the same grain
//! (ADR 0022, `tests/nuke.json`).
//!
//! Everything runs in f32, as the kernel does, and the grain is the same
//! in every tile and on every run: a function of the pixel, the frame and
//! the seed.

use std::hash::Hasher;
use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, Op, Result, Tile, TileId};

use crate::premult::alpha_source;

#[path = "match.rs"]
pub mod matching;

/// Ken Perlin's permutation, from his improved noise (2002).
pub const PERMUTATION: [u8; 256] = [
    151, 160, 137, 91, 90, 15, 131, 13, 201, 95, 96, 53, 194, 233, 7, 225, 140, 36, 103, 30, 69, 142, 8, 99, 37, 240,
    21, 10, 23, 190, 6, 148, 247, 120, 234, 75, 0, 26, 197, 62, 94, 252, 219, 203, 117, 35, 11, 32, 57, 177, 33, 88,
    237, 149, 56, 87, 174, 20, 125, 136, 171, 168, 68, 175, 74, 165, 71, 134, 139, 48, 27, 166, 77, 146, 158, 231, 83,
    111, 229, 122, 60, 211, 133, 230, 220, 105, 92, 41, 55, 46, 245, 40, 244, 102, 143, 54, 65, 25, 63, 161, 1, 216,
    80, 73, 209, 76, 132, 187, 208, 89, 18, 169, 200, 196, 135, 130, 116, 188, 159, 86, 164, 100, 109, 198, 173, 186,
    3, 64, 52, 217, 226, 250, 124, 123, 5, 202, 38, 147, 118, 126, 255, 82, 85, 212, 207, 206, 59, 227, 47, 16, 58, 17,
    182, 189, 28, 42, 223, 183, 170, 213, 119, 248, 152, 2, 44, 154, 163, 70, 221, 153, 101, 155, 167, 43, 172, 9, 129,
    22, 39, 253, 19, 98, 108, 110, 79, 113, 224, 232, 178, 185, 112, 104, 218, 246, 97, 228, 251, 34, 242, 193, 238,
    210, 144, 12, 191, 179, 162, 241, 81, 51, 145, 235, 249, 14, 239, 107, 49, 192, 214, 31, 181, 199, 106, 157, 184,
    84, 204, 176, 115, 121, 50, 45, 127, 4, 150, 254, 138, 236, 205, 93, 222, 114, 67, 29, 24, 72, 243, 141, 128, 195,
    78, 66, 215, 61, 156, 180,
];

/// How much quieter Nuke's grain is than this noise gives, measured over
/// Nuke's six film presets (`tests/nuke.json`): ours is 1.13 times
/// stronger at the same settings, so it is scaled by this.
pub const LEVEL: f32 = 0.885;

fn perm(i: i32) -> i32 {
    i32::from(PERMUTATION[(i & 255) as usize])
}

/// The gradient `h` picks, dotted with `(x, y, z)`: Perlin's twelve cube
/// edges, four of them twice.
fn grad(h: i32, x: f32, y: f32, z: f32) -> f32 {
    let h = h & 15;
    let u = if h < 8 { x } else { y };
    let v = if h < 4 {
        y
    } else if h == 12 || h == 14 {
        x
    } else {
        z
    };
    (if h & 1 == 0 { u } else { -u }) + (if h & 2 == 0 { v } else { -v })
}

fn fade(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

fn lerp(t: f32, a: f32, b: f32) -> f32 {
    a + t * (b - a)
}

/// The gradient Perlin's permutation gives the lattice point `(x, y, z)`.
#[must_use]
pub fn gradient(x: i32, y: i32, z: i32) -> [f32; 3] {
    let h = perm(perm(perm(x & 255) + (y & 255)) + (z & 255));
    [grad(h, 1.0, 0.0, 0.0), grad(h, 0.0, 1.0, 0.0), grad(h, 0.0, 0.0, 1.0)]
}

/// Perlin noise at `(x, y, z)`, between about −1 and 1, 0 at every
/// lattice point.
#[must_use]
pub fn noise(x: f32, y: f32, z: f32) -> f32 {
    noise_with(x, y, z, gradient)
}

/// Perlin noise with the gradients `gradient(x, y, z)` gives each lattice
/// point: each corner of the cell around the point gives its gradient
/// dotted with the way to the point, blended by the cubic fade.
#[must_use]
pub fn noise_with(x: f32, y: f32, z: f32, gradient: impl Fn(i32, i32, i32) -> [f32; 3]) -> f32 {
    let (fx, fy, fz) = (x.floor(), y.floor(), z.floor());
    let (xi, yi, zi) = (fx as i32, fy as i32, fz as i32);
    let (x, y, z) = (x - fx, y - fy, z - fz);
    let (u, v, w) = (fade(x), fade(y), fade(z));
    let corner = |i: i32, j: i32, k: i32| {
        let g = gradient(xi + i, yi + j, zi + k);
        g[0] * (x - i as f32) + g[1] * (y - j as f32) + g[2] * (z - k as f32)
    };
    lerp(
        w,
        lerp(v, lerp(u, corner(0, 0, 0), corner(1, 0, 0)), lerp(u, corner(0, 1, 0), corner(1, 1, 0))),
        lerp(v, lerp(u, corner(0, 0, 1), corner(1, 0, 1)), lerp(u, corner(0, 1, 1), corner(1, 1, 1))),
    )
}

/// How many octaves Nuke's Noise keeps of `wanted` at `size` pixels: one
/// up to 2 pixels, then one more each time the size doubles.
#[must_use]
pub fn octaves(size: f32, wanted: u32) -> u32 {
    if size <= 2.0 { 1 } else { ((size.log2().floor() as u32) + 1).min(wanted) }
}

/// One channel's grain settings, worked out once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Channel {
    pub size: f32,
    /// The turn's cosine and sine.
    pub cos: f32,
    pub sin: f32,
    /// Where pixel (0, 0) lies in the noise: the turned z (the frame, the
    /// seed and the irregularity), worked out in f64 and wrapped into
    /// 0..256, where the noise repeats, so every frame keeps f32's
    /// precision.
    pub origin: [f32; 3],
    pub octaves: u32,
    pub intensity: f32,
    pub black: f32,
    pub minimum: f32,
}

impl Channel {
    /// The noise at pixel `(x, y)`, scaled to Nuke's strength.
    #[must_use]
    pub fn noise_at(&self, x: i32, y: i32) -> f32 {
        self.fbm_with(x, y, noise) * LEVEL
    }

    /// Where pixel `(x, y)` lies in the noise: `(x / size, y / size, z)`
    /// turned about y and then about x by the same angle, the turned z
    /// being `origin`, less whole repeats of 256.
    #[must_use]
    pub fn point(&self, x: i32, y: i32) -> (f32, f32, f32) {
        let (px, py) = (x as f32 / self.size, y as f32 / self.size);
        let (c, s, o) = (self.cos, self.sin, self.origin);
        (px * c + o[0], py * c + px * s * s + o[1], px * s * c - py * s + o[2])
    }

    /// The octaves at pixel `(x, y)` summed, each twice as fine and half as
    /// strong, of the noise `noise`; 0 at size 0.
    #[must_use]
    pub fn fbm_with(&self, x: i32, y: i32, noise: impl Fn(f32, f32, f32) -> f32) -> f32 {
        if self.size <= 0.0 {
            return 0.0;
        }
        let (px, py, pz) = self.point(x, y);
        let mut sum = 0.0;
        let mut scale = 1.0;
        for _ in 0..self.octaves {
            sum += noise(px * scale, py * scale, pz * scale) / scale;
            scale *= 2.0;
        }
        sum
    }

    /// Value `c` with grain `n` added, by `amount`.
    #[must_use]
    pub fn apply(&self, c: f32, n: f32, amount: f32) -> f32 {
        (c + amount * n * (c * self.intensity + self.black)).max(self.minimum)
    }
}

/// Coefficients for mixing three independent noise fields with equal
/// pairwise correlation. For Yᵢ = a Xᵢ + b Σ X, Var(Yᵢ) = a² + 2ab + 3b²
/// and Cov(Yᵢ,Yⱼ) = 2ab + 3b² for unit-variance inputs. Keep RMS stable.
#[must_use]
pub fn mixing(shared: f32) -> [f32; 2] {
    let r = shared.clamp(0., 1.);
    let a = (1. - r).sqrt();
    [a, ((1. + 2. * r).sqrt() - a) / 3.]
}

/// The settings, read once.
#[derive(Clone, Debug, PartialEq)]
pub struct GrainParams {
    pub amount: f32,
    pub through_alpha: bool,
    pub channels: [Channel; 3],
}

impl GrainParams {
    /// # Errors
    /// When a setting doesn't read.
    pub fn from_ctx(ctx: &Ctx<'_>) -> Result<Self> {
        let v3 = |name: &str| -> Result<[f64; 3]> {
            let n = ctx.numbers(name)?;
            Ok(std::array::from_fn(|i| n.get(i).copied().unwrap_or(0.0)))
        };
        let (size, irr, intensity, black, minimum) =
            (v3("size")?, v3("irregularity")?, v3("intensity")?, v3("black")?, v3("minimum")?);
        Ok(Self::new(
            ctx.f32("amount")?,
            ctx.bool("through_alpha")?,
            ctx.frame,
            ctx.f64("seed")?,
            std::array::from_fn(|i| [size[i], irr[i], intensity[i], black[i], minimum[i]]),
        ))
    }

    /// The same combination of noise fields used for the preview and the render.
    #[must_use]
    pub fn texture(&self, x: i32, y: i32, [own, shared]: [f32; 2]) -> [f32; 3] {
        let n = self.channels.map(|ch| ch.noise_at(x, y));
        if shared == 0. {
            return n;
        }
        let common = shared * (n[0] + n[1] + n[2]);
        std::array::from_fn(|i| if self.channels[i].size > 0. { own * n[i] + common } else { 0. })
    }

    /// From each channel's size, irregularity, intensity, black and minimum.
    #[must_use]
    pub fn new(amount: f32, through_alpha: bool, frame: f64, seed: f64, per: [[f64; 5]; 3]) -> Self {
        let channels = std::array::from_fn(|i| {
            let [size, irr, intensity, black, minimum] = per[i];
            let (s, c) = (irr * 45.0).to_radians().sin_cos();
            let z = frame + (i as f64 + 1.0) * seed + irr / 2.0;
            Channel {
                size: size as f32,
                cos: c as f32,
                sin: s as f32,
                origin: [-z * s, z * c * s, z * c * c].map(|v| v.rem_euclid(256.0) as f32),
                octaves: octaves(size as f32, 2),
                intensity: intensity as f32,
                black: black as f32,
                minimum: minimum as f32,
            }
        });
        Self { amount, through_alpha, channels }
    }
}

/// The alpha slot in `layer` and the layer it comes from, or `None`.
fn alpha_of(info: &ImageInfo, layer: &str) -> Option<(String, usize)> {
    alpha_source(info, layer).map(|(l, s)| (l.to_owned(), s))
}

/// The layer's slots that take grain: the first three, but not its alpha.
#[must_use]
pub fn grained(info: &ImageInfo, layer: &str) -> [bool; 4] {
    let l = info.layer(layer);
    std::array::from_fn(|s| s < 3 && l.is_some_and(|l| l.channels.get(s).is_some_and(|c| c != "a")))
}

#[derive(Debug, Default)]
pub struct Grain;

impl Op for Grain {
    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let info = inputs[0].ok_or_else(|| ctx.error("needs its in input connected"))?;
        let layer = ctx.str("layer")?;
        if info.layer(layer).is_none() {
            return Err(ctx.error(format!("has no layer {layer} in its input")));
        }
        if ctx.bool("through_alpha")? && alpha_of(info, layer).is_none() {
            return Err(ctx.error(format!(
                "has no alpha to apply grain through: neither {layer}.a nor rgba.a; turn off Through alpha"
            )));
        }
        Ok(info.clone())
    }

    /// The grain is new each frame, whether or not a setting is animated.
    fn key(&self, ctx: &Ctx<'_>, hasher: &mut dyn Hasher) -> Result<()> {
        hasher.write_u64(ctx.frame.to_bits());
        Ok(())
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let layer = ctx.str("layer")?;
        let p = GrainParams::from_ctx(ctx)?;
        let weights = mixing(ctx.f32("shared_grain")?);
        let input = inputs[0].as_ref().ok_or_else(|| ctx.error("needs its in input connected"))?;
        let alpha = if p.through_alpha {
            let (l, s) = alpha_of(info, layer).ok_or_else(|| ctx.error("has no alpha to apply grain through"))?;
            Some((input.plane(&l, tile), s))
        } else {
            None
        };
        let take = grained(info, layer);
        let mut plane = (*input.plane(layer, tile)).clone();
        let r = tile.rect();
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                let i = protostar_engine::Plane::index(tile, x, y);
                let a = alpha.as_ref().map_or(1.0, |(pl, s)| pl.px[i][*s].clamp(0.0, 1.0));
                let texture = p.texture(x, y, weights);
                for (s, ch) in p.channels.iter().enumerate() {
                    if !take[s] {
                        continue;
                    }
                    let c = plane.px[i][s];
                    let g = ch.apply(c, texture[s], p.amount);
                    plane.px[i][s] = c + (g - c) * a;
                }
            }
        }
        let mut out = Tile::default();
        out.layers.insert(layer.to_owned(), Arc::new(plane));
        Ok(out)
    }
}
