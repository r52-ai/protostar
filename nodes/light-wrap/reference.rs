// SPDX-License-Identifier: MIT OR Apache-2.0
//! LightWrap: lets light from the background spill over the inside edge of
//! the foreground, as real light does around a subject in front of a
//! bright background. The CPU reference, the source of truth for the
//! kernel (ADR 0013).
//!
//! `a` is the matte, `bg` the background's colour:
//!
//! ```text
//! e    = a × (1 − blur(a, edge width))             the inside edge
//! k    = clamp((luma(bg) − threshold) / (1 − threshold), 0, 1)
//! L    = blur(bg × k, background blur)             the bright parts
//! w    = blur(L × e, spread) × amount
//! w    = luma(w) + saturation × (w − luma(w))
//! w    = w × a                                     unless Glow outside
//! out  = in + w                                    rgb only; alpha as it was
//! ```
//!
//! With Bright parts only off, `L` is the background as it is, unblurred.
//! This is Nuke's LightWrap gizmo, its Diffuse our spread, FGBlur our edge
//! width, BGBlur our background blur, LumaTolerance our threshold, read
//! from its graph and matched by sampling it (`tests/nuke.json`). Nuke
//! applies it to the foreground before the merge; adding the wrap after
//! `fg over bg` gives the same pixels, because the wrap lies inside the
//! matte and the merge adds the foreground's colour as it is. Luma is the
//! working space's (Despill's weights), Rec. 709's in Nuke.
//!
//! The blurs are Nuke's gaussian (`crate::blur`), and as in Nuke each
//! repeats its input's edge pixels past its data window (ADR 0019). The
//! blurred images' windows grow as Nuke's do; the wrap covers the matte's
//! window, or with Glow outside the spread's reach past the background's
//! and the edge's. Only `rgba`'s colour changes; Wrap only gives the wrap
//! alone, with alpha 0.

use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, Op, Plane, Rect, Result, Tile, TileId};

use crate::blur::{Filter, blur, clamped, grown, reach_request, repeat_edge, weights};
use crate::despill::luma_weights;

/// The settings, read once.
#[derive(Clone, Debug, PartialEq)]
pub struct LightWrapParams {
    pub amount: f32,
    /// The weights of the spread, the edge width and the background blur,
    /// from the centre out.
    pub spread: Vec<f32>,
    pub edge: Vec<f32>,
    pub background: Vec<f32>,
    pub bright_only: bool,
    pub threshold: f32,
    pub saturation: f32,
    pub glow: bool,
    pub wrap_only: bool,
    pub luma: [f32; 3],
}

impl LightWrapParams {
    /// # Errors
    /// When a setting doesn't read.
    pub fn from_ctx(ctx: &Ctx<'_>) -> Result<Self> {
        let g = |name: &str| ctx.f32(name).map(|s| weights(Filter::Gaussian, s));
        Ok(Self {
            amount: ctx.f32("amount")?,
            spread: g("spread")?,
            edge: g("edge_width")?,
            background: g("background_blur")?,
            bright_only: ctx.bool("bright_only")?,
            threshold: ctx.f32("threshold")?,
            saturation: ctx.f32("saturation")?,
            glow: ctx.bool("glow")?,
            wrap_only: ctx.bool("wrap_only")?,
            luma: luma_weights(ctx)?,
        })
    }

    /// How far each blur reaches: the spread, the edge width and the
    /// background blur (none with Bright parts only off, which skips it).
    #[must_use]
    pub fn reaches(&self) -> (i32, i32, i32) {
        let r = |k: &[f32]| k.len() as i32 - 1;
        (r(&self.spread), r(&self.edge), if self.bright_only { r(&self.background) } else { 0 })
    }

    /// The data windows: of the image the spread blurs (`L × e`), and of
    /// the wrap, from the matte's and the background's.
    #[must_use]
    pub fn windows(&self, matte: Rect, background: Rect, format: Rect) -> (Rect, Rect) {
        let (rd, rf, rb) = self.reaches();
        let m = grown(matte, format, rf, rf).union(&grown(background, format, rb, rb));
        let wrap = if self.glow { grown(m, format, rd, rd) } else { matte };
        (m, wrap)
    }

    /// How much of `rgb` the luma key keeps.
    #[must_use]
    pub fn key(&self, rgb: [f32; 3]) -> f32 {
        let l = self.luma[0] * rgb[0] + self.luma[1] * rgb[1] + self.luma[2] * rgb[2];
        ((l - self.threshold) / (1.0 - self.threshold).max(1e-6)).clamp(0.0, 1.0)
    }
}

/// The wrap over `rect`, row by row: `matte(x, y)` and `bg(x, y)` read the
/// inputs, 0 past their windows, `matte_win` and `bg_win`; `m_win` is the
/// window of `L × e` (`LightWrapParams::windows`).
#[must_use]
pub fn wrap_over(
    p: &LightWrapParams,
    rect: Rect,
    (matte_win, bg_win, m_win): (Rect, Rect, Rect),
    matte: impl Fn(i32, i32) -> f32,
    bg: impl Fn(i32, i32) -> [f32; 3],
) -> Vec<[f32; 3]> {
    let (rd, _, _) = p.reaches();
    let need = clamped(rect.expand(rd, rd), m_win);
    let (w, n) = (need.width() as usize, (need.width() * need.height()) as usize);
    let mut m = vec![[0.0f32; 4]; n];
    if n > 0 {
        let a_rep =
            |x: i32, y: i32| repeat_edge(matte_win, x, y).map_or([0.0; 4], |(x, y)| [matte(x, y), 0.0, 0.0, 0.0]);
        let blurred_a = blur(&p.edge, &p.edge, need, a_rep);
        let light: Vec<[f32; 4]> = if p.bright_only {
            let keyed = |x: i32, y: i32| {
                repeat_edge(bg_win, x, y).map_or([0.0; 4], |(x, y)| {
                    let c = bg(x, y);
                    let k = p.key(c);
                    [c[0] * k, c[1] * k, c[2] * k, 0.0]
                })
            };
            blur(&p.background, &p.background, need, keyed)
        } else {
            (need.y0..need.y1)
                .flat_map(|y| (need.x0..need.x1).map(move |x| (x, y)))
                .map(|(x, y)| {
                    let c = bg(x, y);
                    [c[0], c[1], c[2], 0.0]
                })
                .collect()
        };
        for (i, v) in m.iter_mut().enumerate() {
            let (x, y) = (need.x0 + (i % w) as i32, need.y0 + (i / w) as i32);
            let e = matte(x, y) * (1.0 - blurred_a[i][0]);
            *v = [light[i][0] * e, light[i][1] * e, light[i][2] * e, 0.0];
        }
    }
    let at = |x: i32, y: i32| {
        repeat_edge(m_win, x, y).map_or([0.0; 4], |(x, y)| m[((y - need.y0) as usize) * w + (x - need.x0) as usize])
    };
    let spread = blur(&p.spread, &p.spread, rect, at);
    let rw = rect.width() as usize;
    spread
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let d = [d[0] * p.amount, d[1] * p.amount, d[2] * p.amount];
            let l = p.luma[0] * d[0] + p.luma[1] * d[1] + p.luma[2] * d[2];
            let mut v = d.map(|c| l + p.saturation * (c - l));
            if !p.glow {
                let a = matte(rect.x0 + (i % rw) as i32, rect.y0 + (i / rw) as i32);
                v = v.map(|c| c * a);
            }
            v
        })
        .collect()
}

/// The matte's alpha slot, and the slots of r, g and b in the
/// background's and the input's `rgba`.
struct Slots {
    matte: usize,
    bg: [usize; 3],
    out: [Option<usize>; 4],
}

fn slots(ctx: &Ctx<'_>, input: &ImageInfo, matte: &ImageInfo, bg: &ImageInfo) -> Result<Slots> {
    let ma = matte.layer("rgba").and_then(|l| l.slot("a")).ok_or_else(|| ctx.error("needs rgba.a in its matte"))?;
    let b = bg.layer("rgba").ok_or_else(|| ctx.error("needs an rgba layer in its background"))?;
    let bg = ["r", "g", "b"].map(|c| b.slot(c));
    let [Some(r), Some(g), Some(bl)] = bg else {
        return Err(ctx.error("needs rgb in its background's rgba"));
    };
    let o = input.layer("rgba").ok_or_else(|| ctx.error("needs an rgba layer in its in input"))?;
    Ok(Slots { matte: ma, bg: [r, g, bl], out: ["r", "g", "b", "a"].map(|c| o.slot(c)) })
}

/// The three inputs' descriptions, all needed.
fn infos<'a>(ctx: &Ctx<'_>, inputs: &[Option<&'a ImageInfo>]) -> Result<[&'a ImageInfo; 3]> {
    let get = |i: usize, name: &str| {
        inputs.get(i).copied().flatten().ok_or_else(|| ctx.error(format!("needs its {name} input connected")))
    };
    Ok([get(0, "in")?, get(1, "matte")?, get(2, "background")?])
}

#[derive(Debug, Default)]
pub struct LightWrap;

impl Op for LightWrap {
    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let [input, matte, bg] = infos(ctx, inputs)?;
        slots(ctx, input, matte, bg)?;
        let p = LightWrapParams::from_ctx(ctx)?;
        let mut info = input.clone();
        let (_, wrap) = p.windows(matte.data_window, bg.data_window, input.format_rect());
        info.data_window = if p.wrap_only { wrap } else { info.data_window.union(&wrap) };
        Ok(info)
    }

    fn request(&self, ctx: &Ctx<'_>, region: Rect, input: usize, info: &ImageInfo) -> Rect {
        let Ok(p) = LightWrapParams::from_ctx(ctx) else { return region };
        let (rd, rf, rb) = p.reaches();
        match input {
            1 => reach_request(region.expand(rd, rd), rf, rf, info.data_window),
            2 => reach_request(region.expand(rd, rd), rb, rb, info.data_window),
            _ => region,
        }
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let get = |i: usize| inputs.get(i).and_then(Option::as_ref).ok_or_else(|| ctx.error("needs every input"));
        let (input, matte, bg) = (get(0)?, get(1)?, get(2)?);
        let p = LightWrapParams::from_ctx(ctx)?;
        let s = slots(ctx, &input.info, &matte.info, &bg.info)?;
        let (m_win, wrap_win) = p.windows(matte.info.data_window, bg.info.data_window, info.format_rect());
        let wins = (matte.info.data_window, bg.info.data_window, m_win);

        let mut out = Tile::default();
        for l in &info.layers {
            if l.name != "rgba" {
                out.layers.insert(l.name.clone(), input.plane(&l.name, tile));
            }
        }
        let mut plane = if p.wrap_only { Plane::zero() } else { (*input.plane("rgba", tile)).clone() };
        let rect = tile.rect().intersect(&wrap_win);
        if !rect.is_empty() {
            let w = wrap_over(
                &p,
                rect,
                wins,
                |x, y| matte.pixel("rgba", x, y)[s.matte],
                |x, y| {
                    let c = bg.pixel("rgba", x, y);
                    s.bg.map(|i| c[i])
                },
            );
            let rw = rect.width() as usize;
            for (i, v) in w.iter().enumerate() {
                let (x, y) = (rect.x0 + (i % rw) as i32, rect.y0 + (i / rw) as i32);
                let px = &mut plane.px[Plane::index(tile, x, y)];
                for (c, slot) in s.out.iter().take(3).enumerate() {
                    if let Some(slot) = slot {
                        px[*slot] += v[c];
                    }
                }
            }
        }
        out.layers.insert("rgba".to_owned(), Arc::new(plane));
        Ok(out)
    }
}
