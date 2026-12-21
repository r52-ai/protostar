// SPDX-License-Identifier: MIT OR Apache-2.0
//! Glow: light spreading out from the bright parts of an image. The CPU
//! reference, the source of truth for the kernel (ADR 0013).
//!
//! One node is one band of glow, the way one pass of r52Glow (Nuke) is,
//! with the same maths. A typical glow is three in a row: a tight core, an
//! inner bloom and a wide, faint halo, each adding its light to `in` and
//! taking what glows from `emitter`, so they chain without any Merges. With
//! no emitter, `in` is what glows. For each pixel of the emitter E:
//!
//! ```text
//! level  = max(0, key(E))                  the brightness the threshold sees
//! K      = max(E, 0) × keep(level)         what glows
//! B      = (1 − falloff) blur(K, 0.64 size) + falloff blur(K, 1.48 size)
//! light  = gain × 2^exposure × (B (1 − tint amount) + max(B) × tint × tint amount)
//! out    = in + light                      or screen
//! ```
//!
//! `keep` is a soft knee: nothing below `threshold − knee`, the part over
//! the threshold above `threshold + knee`, and a parabola joining the two.
//! The blurs are Nuke's gaussian (`crate::blur`), the emitter's edge pixels
//! repeated past its window. Past how far they reach there is no light.
//!
//! Ported from r52Protostar's `glow.rs`, whose samples of r52Glow in Nuke
//! 17.1v3 are in `tests/`.

use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, LayerSet, Op, Plane, Rect, Result, Tile, TileId};

use crate::blur::{Filter, blur_each, grown, reach_request, repeat_edge, weights};
use crate::merge::MergeOp;

/// How wide the two blurs are, as shares of the size.
pub const SCALES: [f32; 2] = [0.64, 1.48];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Result,
    Glow,
    Key,
}

/// Glow's settings at one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct GlowParams {
    /// The threshold's weights; `None` for the strongest channel.
    pub key: Option<[f32; 3]>,
    pub threshold: f32,
    pub knee: f32,
    pub falloff: f32,
    /// Gain and exposure together.
    pub gain: f32,
    pub tint: [f32; 3],
    pub tint_amount: f32,
    pub screen: bool,
    pub view: View,
    /// The small and the wide blur's weights, across then down, from the
    /// centre out, with each channel's own in its slot.
    pub kernels: [[Vec<[f32; 4]>; 2]; 2],
}

/// Three channels' weights side by side, the shorter ones padded with 0.
fn together(per: [Vec<f32>; 3]) -> Vec<[f32; 4]> {
    let n = per.iter().map(Vec::len).max().unwrap_or(1);
    let at = |c: usize, i: usize| per[c].get(i).copied().unwrap_or(0.0);
    (0..n).map(|i| [at(0, i), at(1, i), at(2, i), 0.0]).collect()
}

impl GlowParams {
    /// # Errors
    /// When a setting doesn't read.
    pub fn from_ctx(ctx: &Ctx<'_>) -> Result<Self> {
        let key = match ctx.str("key")? {
            "max_rgb" => None,
            luma => Some(crate::saturation::weights(ctx, luma)?),
        };
        let (size, stretch) = (ctx.f32("size")?, ctx.f32("stretch")?);
        let widths = ctx.numbers("widths")?;
        let width = |c: usize| widths.get(c).copied().unwrap_or(1.0) as f32;
        let kernels = SCALES.map(|scale| {
            [stretch, 1.0].map(|s| together([0, 1, 2].map(|c| weights(Filter::Gaussian, size * width(c) * scale * s))))
        });
        let t = ctx.rgba("tint")?;
        Ok(Self {
            key,
            threshold: ctx.f32("threshold")?,
            knee: ctx.f32("knee")?,
            falloff: ctx.f32("falloff")?,
            gain: ctx.f32("gain")? * ctx.f32("exposure")?.exp2(),
            tint: [t[0], t[1], t[2]],
            tint_amount: ctx.f32("tint_amount")?,
            screen: ctx.str("combine")? == "screen",
            view: match ctx.str("view")? {
                "glow" => View::Glow,
                "key" => View::Key,
                _ => View::Result,
            },
            kernels,
        })
    }

    /// How far the light spreads, across and down.
    #[must_use]
    pub fn reach(&self) -> (i32, i32) {
        let r = |way: usize| self.kernels.iter().map(|k| k[way].len() as i32 - 1).max().unwrap_or(0);
        (r(0), r(1))
    }

    /// What glows of an emitter's pixel.
    #[must_use]
    pub fn glows(&self, e: [f32; 4]) -> [f32; 4] {
        let level = match self.key {
            None => e[0].max(e[1]).max(e[2]),
            Some(w) => w[0] * e[0] + w[1] * e[1] + w[2] * e[2],
        };
        let k = keep(level.max(0.0), self.threshold, self.knee);
        [e[0].max(0.0) * k, e[1].max(0.0) * k, e[2].max(0.0) * k, 0.0]
    }

    /// The light from the two blurs at a pixel.
    #[must_use]
    pub fn light(&self, small: [f32; 4], wide: [f32; 4]) -> [f32; 3] {
        let b: [f32; 3] = std::array::from_fn(|c| (1.0 - self.falloff) * small[c] + self.falloff * wide[c]);
        let peak = b[0].max(b[1]).max(b[2]);
        let t = self.tint_amount;
        std::array::from_fn(|c| self.gain * (b[c] * (1.0 - t) + peak * self.tint[c] * t))
    }
}

/// How much of a pixel of brightness `level` glows.
#[must_use]
pub fn keep(level: f32, threshold: f32, knee: f32) -> f32 {
    if threshold <= 0.0 {
        return 1.0;
    }
    let half = knee.max(0.0).min(threshold);
    let ramp = (level - threshold + half).clamp(0.0, 2.0 * half);
    (level - threshold).max(0.0).max(ramp * ramp / (4.0 * half).max(1e-8)) / level.max(1e-8)
}

/// The emitter: its own input when connected, else the main one.
fn emitter<T>(inputs: &[Option<T>]) -> Option<&T> {
    inputs.get(1).and_then(Option::as_ref).or_else(|| inputs.first().and_then(Option::as_ref))
}

/// Where there is light: the emitter's window grown by the glow's reach.
#[must_use]
pub fn lit(p: &GlowParams, emitter: &ImageInfo) -> Rect {
    let (rx, ry) = p.reach();
    grown(emitter.data_window, emitter.format_rect(), rx, ry)
}

#[derive(Debug, Default)]
pub struct Glow;

impl Op for Glow {
    fn narrows(&self) -> bool {
        true
    }

    fn input_layers(&self, ctx: &Ctx<'_>, layers: &LayerSet, input: usize, _: &ImageInfo) -> LayerSet {
        let mut l = if input == 0 { layers.clone() } else { LayerSet::new() };
        if layers.contains(ctx.str("layer").unwrap_or_default()) {
            l.extend(ctx.str("emitter_layer").map(String::from));
        }
        l
    }

    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let layer = ctx.str("layer")?;
        let mut info = crate::with_layer(ctx, inputs[0], layer)?;
        crate::needs_rgb(ctx, &info, layer)?;
        let name = ctx.str("emitter_layer")?;
        let e = crate::with_layer(ctx, emitter(inputs).copied(), name)?;
        crate::needs_rgb(ctx, &e, name)?;
        info.data_window = info.data_window.union(&lit(&GlowParams::from_ctx(ctx)?, &e));
        Ok(info)
    }

    // Input 0 is asked for the wider region too: it may be the emitter.
    fn request(&self, ctx: &Ctx<'_>, region: Rect, _: usize, info: &ImageInfo) -> Rect {
        let (rx, ry) = GlowParams::from_ctx(ctx).map_or((0, 0), |p| p.reach());
        reach_request(region, rx, ry, info.data_window)
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let layer = ctx.str("layer")?;
        let mut out = Tile::default();
        if info.layer(layer).is_none() {
            return Ok(out); // not asked for: the others pass through
        }
        let p = GlowParams::from_ctx(ctx)?;
        let input = inputs[0].as_ref().ok_or_else(|| ctx.error("needs its in input connected"))?;
        let e = emitter(inputs).unwrap_or(input);
        let from = ctx.str("emitter_layer")?;
        let window = e.info.data_window;
        let at = |x: i32, y: i32| repeat_edge(window, x, y).map_or([0.0; 4], |(x, y)| p.glows(e.pixel(from, x, y)));
        let mut plane = (*input.plane(layer, tile)).clone();
        let rect = tile.rect().intersect(&lit(&p, &e.info));
        let w = rect.width() as usize;
        let bands = if p.view == View::Key || rect.is_empty() {
            None
        } else {
            Some(p.kernels.each_ref().map(|[kx, ky]| blur_each(kx, ky, rect, at)))
        };
        for y in tile.rect().y0..tile.rect().y1 {
            for x in tile.rect().x0..tile.rect().x1 {
                let light = if p.view == View::Key {
                    let k = if window.contains(x, y) { at(x, y) } else { [0.0; 4] };
                    [k[0], k[1], k[2]]
                } else if let Some([small, wide]) = bands.as_ref().filter(|_| rect.contains(x, y)) {
                    let i = (y - rect.y0) as usize * w + (x - rect.x0) as usize;
                    p.light(small[i], wide[i])
                } else {
                    [0.0; 3]
                };
                let px = &mut plane.px[Plane::index(tile, x, y)];
                for (v, l) in px.iter_mut().zip(light) {
                    *v = match (p.view, p.screen) {
                        (View::Result, false) => *v + l,
                        (View::Result, true) => MergeOp::Screen.apply(l, *v, 0.0, 0.0),
                        _ => l,
                    };
                }
            }
        }
        out.layers.insert(layer.to_owned(), Arc::new(plane));
        Ok(out)
    }
}
