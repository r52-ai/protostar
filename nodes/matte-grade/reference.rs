// SPDX-License-Identifier: MIT OR Apache-2.0
//! Grade coverage once, then replicate it to all four slots.
use crate::invert_alpha::alpha_slot;
use protostar_engine::{Ctx, ImageInfo, Input, LayerInfo, Op, Result, Tile, TileId};
use std::sync::Arc;

#[derive(Debug, Default)]
pub struct MatteGrade;

impl Op for MatteGrade {
    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let mut info = inputs[0].cloned().ok_or_else(|| ctx.error("connect a matte"))?;
        alpha_slot(ctx, &info)?;
        if ctx.f64("white")? as f32 <= ctx.f64("black")? as f32 {
            return Err(ctx.error("White point must be above Black point"));
        }
        info.layers = vec![LayerInfo::rgba()];
        if ctx.f64("black")? < 0.0 || !ctx.bool("clamp")? {
            info.data_window = info.data_window.union(&info.format_rect());
        }
        Ok(info)
    }
    fn render(&self, ctx: &Ctx<'_>, _: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let src = inputs[0].as_ref().ok_or_else(|| ctx.error("connect a matte"))?;
        let a = alpha_slot(ctx, &src.info)?;
        let black = ctx.f64("black")? as f32;
        let span = ctx.f64("white")? as f32 - black;
        let exponent = (1.0 / ctx.f64("gamma")?) as f32;
        let softness = ctx.f64("softness")? as f32;
        let clamp = ctx.bool("clamp")?;
        let plane = crate::painted(tile, |x, y| {
            let v = (src.pixel("rgba", x, y)[a] - black) / span;
            let v = if clamp { v.clamp(0.0, 1.0) } else { v };
            let t = v.abs().powf(exponent).copysign(v);
            let q = if (0.0..=1.0).contains(&t) { t + softness * (t * t * (3.0 - 2.0 * t) - t) } else { t };
            [q; 4]
        });
        let mut out = Tile::default();
        out.layers.insert("rgba".into(), Arc::new(plane));
        Ok(out)
    }
}
