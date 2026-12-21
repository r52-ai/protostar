// SPDX-License-Identifier: MIT OR Apache-2.0
//! Pixel aligned crop in input space, including negative overscan.
use protostar_engine::{Ctx, ImageInfo, Input, Op, Rect, Result, Tile, TileId};
use std::sync::Arc;

#[derive(Debug, Default)]
pub struct Crop;

fn bounds(ctx: &Ctx<'_>, info: &ImageInfo) -> Result<Rect> {
    let p = ctx.numbers("position")?;
    let size = ctx.numbers("size")?;
    let axis = |i: usize, full: u32| {
        let n = size.get(i).unwrap_or(&size[0]).round().clamp(1.0, 16384.0) as i32;
        let start = ((f64::from(full) - f64::from(n)) * 0.5 + p.get(i).unwrap_or(&p[0])).round() as i32;
        (start, start + n)
    };
    let (x, r) = axis(0, info.format.width);
    let (y, b) = axis(1, info.format.height);
    Ok(Rect::new(x, y, r, b))
}

impl Op for Crop {
    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let mut out = inputs[0].cloned().ok_or_else(|| ctx.error("connect an image"))?;
        let rect = bounds(ctx, &out)?;
        match ctx.str("mode")? {
            "resize" => {
                out.format.width = rect.width();
                out.format.height = rect.height();
                out.data_window = out.data_window.intersect(&rect).offset(-rect.x0, -rect.y0);
            }
            "window" => out.data_window = out.data_window.intersect(&rect),
            _ => {}
        }
        Ok(out)
    }

    fn request(&self, ctx: &Ctx<'_>, region: Rect, _: usize, info: &ImageInfo) -> Rect {
        let Ok(rect) = bounds(ctx, info) else { return region };
        if matches!(ctx.str("mode"), Ok("resize")) { region.offset(rect.x0, rect.y0) } else { region.intersect(&rect) }
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let src = inputs[0].as_ref().ok_or_else(|| ctx.error("connect an image"))?;
        let rect = bounds(ctx, &src.info)?;
        let (dx, dy) = if ctx.str("mode")? == "resize" { (rect.x0, rect.y0) } else { (0, 0) };
        let mut out = Tile::default();
        for l in &info.layers {
            let plane = crate::painted(tile, |x, y| {
                if rect.contains(x + dx, y + dy) { src.pixel(&l.name, x + dx, y + dy) } else { [0.0; 4] }
            });
            out.layers.insert(l.name.clone(), Arc::new(plane));
        }
        Ok(out)
    }
}
