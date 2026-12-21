// SPDX-License-Identifier: MIT OR Apache-2.0
//! Constant speed mapping anchored to an explicit pair of frames. Calculate
//! every seek from the anchor, never by adding a rounded step repeatedly.
use protostar_engine::{Ctx, ImageInfo, Input, Op, Result, Tile, TileId};
use std::hash::Hasher;
use std::sync::Arc;

#[derive(Debug, Default)]
pub struct TimeWarp;

#[derive(Clone, Copy)]
struct Map {
    start: f64,
    source: f64,
    step: f64,
    bounds: Option<[f64; 2]>,
    clear: bool,
    linear: bool,
}

impl Map {
    fn at(ctx: &Ctx<'_>) -> Self {
        let number = |s| ctx.f64(s).unwrap_or(0.0);
        let n = number("numerator");
        let [num, den] = ctx.fps;
        let rate = if n == 0.0 { 1.0 } else { n * f64::from(den) / (number("denominator") * f64::from(num)) };
        let outside = ctx.str("outside").unwrap_or("input");
        Self {
            start: number("start"),
            source: number("source_start"),
            step: number("speed") * rate,
            bounds: (outside != "input").then(|| [number("first"), number("last")]),
            clear: outside == "transparent",
            linear: matches!(ctx.str("filter"), Ok("linear")),
        }
    }

    fn sample(self, frame: f64) -> (f64, f32, bool) {
        let t = self.source + (frame - self.start) * self.step;
        let mut f = if self.linear { t } else { t.round() };
        if let Some([lo, hi]) = self.bounds {
            if lo > hi {
                return (lo, 0.0, true);
            }
            if self.clear && (f < lo || f > hi) {
                return (f.clamp(lo, hi), 0.0, true);
            }
            f = f.clamp(lo, hi);
        }
        (f.floor(), (f - f.floor()) as f32, false)
    }
}

impl Op for TimeWarp {
    fn input_frame(&self, ctx: &Ctx<'_>, _: usize) -> f64 {
        Map::at(ctx).sample(ctx.source_frame).0
    }
    fn adjacent_frame(&self, ctx: &Ctx<'_>) -> Option<f64> {
        let (a, t, _) = Map::at(ctx).sample(ctx.source_frame);
        (t > 0.0).then_some(a + 1.0)
    }
    fn key(&self, ctx: &Ctx<'_>, h: &mut dyn Hasher) -> Result<()> {
        let (_, weight, clear) = Map::at(ctx).sample(ctx.source_frame);
        h.write_u32(weight.to_bits());
        h.write_u8(u8::from(clear));
        Ok(())
    }
    fn frame_range(&self, ctx: &Ctx<'_>, input: Option<[f64; 2]>) -> Result<Option<[f64; 2]>> {
        let m = Map::at(ctx);
        if m.step == 0.0 {
            return Ok(None);
        }
        let start = m.start + ctx.frame - ctx.source_frame;
        Ok(m.bounds.or(input).map(|r| {
            let [a, b] = r.map(|v| start + (v - m.source) / m.step);
            [a.min(b), a.max(b)]
        }))
    }
    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let m = Map::at(ctx);
        if m.bounds.is_some_and(|[lo, hi]| lo > hi) {
            return Err(ctx.error("First must be at or before Last"));
        }
        let mut out =
            inputs.iter().flatten().next().map_or_else(|| ImageInfo::empty(*ctx.format, ctx.working), |i| (*i).clone());
        for other in inputs.iter().flatten().skip(1) {
            if other.format != out.format || other.layers != out.layers || other.colour_space != out.colour_space {
                return Err(ctx.error("cannot blend frames of different formats, layers or colour spaces"));
            }
            out.data_window = out.data_window.union(&other.data_window);
        }
        if m.sample(ctx.source_frame).2 {
            out.data_window = protostar_engine::Rect::EMPTY;
        }
        Ok(out)
    }
    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let (_, weight, clear) = Map::at(ctx).sample(ctx.source_frame);
        if !clear && weight == 0.0 && inputs[0].is_some() {
            return crate::pass_through(ctx, info, tile, inputs);
        }
        let mut out = Tile::default();
        for l in &info.layers {
            let plane = crate::painted(tile, |x, y| {
                if clear {
                    return [0.0; 4];
                }
                let at = |i: usize| inputs.get(i).and_then(Option::as_ref).map_or([0.0; 4], |s| s.pixel(&l.name, x, y));
                crate::dissolve::blend(at(0), at(1), weight)
            });
            out.layers.insert(l.name.clone(), Arc::new(plane));
        }
        Ok(out)
    }
}
