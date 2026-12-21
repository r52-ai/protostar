// SPDX-License-Identifier: MIT OR Apache-2.0
//! Linear interpolation of associated image samples, including coverage.
use protostar_engine::{Ctx, ImageInfo, Input, Op, Result, Tile, TileId};
use std::sync::Arc;

#[derive(Debug, Default)]
pub struct Dissolve;

pub(crate) fn blend(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    if t <= 0.0 {
        a
    } else if t >= 1.0 {
        b
    } else {
        std::array::from_fn(|i| a[i] * (1.0 - t) + b[i] * t)
    }
}

impl Op for Dissolve {
    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let mut info = inputs[0].cloned().ok_or_else(|| ctx.error("connect the starting image to A"))?;
        if let Some(b) = inputs[1] {
            if info.layers != b.layers || info.colour_space != b.colour_space {
                return Err(ctx.error("match the layers and colour space of A and B before dissolving"));
            }
            if ctx.f64("mix")? > 0.0 {
                info.data_window = info.data_window.union(&b.data_window);
            }
        }
        if let Some(matte) = inputs[2] {
            crate::invert_alpha::alpha_slot(ctx, matte)?;
        }
        Ok(info)
    }
    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let a = inputs[0].as_ref().ok_or_else(|| ctx.error("connect A"))?;
        let b = inputs[1].as_ref();
        let matte = inputs[2].as_ref();
        let alpha = matte.map(|m| crate::invert_alpha::alpha_slot(ctx, &m.info)).transpose()?.unwrap_or(3);
        let mix = ctx.f64("mix")? as f32;
        let mut out = Tile::default();
        for l in &info.layers {
            let plane = crate::painted(tile, |x, y| {
                let t = mix * matte.map_or(1.0, |m| m.pixel("rgba", x, y)[alpha].clamp(0.0, 1.0));
                blend(a.pixel(&l.name, x, y), b.map_or([0.0; 4], |i| i.pixel(&l.name, x, y)), t)
            });
            out.layers.insert(l.name.clone(), Arc::new(plane));
        }
        Ok(out)
    }
}
