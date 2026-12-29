// SPDX-License-Identifier: MIT OR Apache-2.0
//! An inverse map. The map supplies the output raster, not the source dimensions.
use protostar_engine::{Ctx, ImageInfo, Input, LayerSet, Op, Rect, Result, Tile, TileId};
use std::sync::Arc;
pub(crate) mod sample;
use sample::Filter;

#[derive(Debug, Default)]
pub struct STMap;

pub(crate) struct Mapping<'a> {
    pub layer: &'a str,
    pub slots: [usize; 2],
    pub alpha: Option<usize>,
    pub scale: [f32; 2],
    pub bias: [f32; 2],
}

impl<'a> Mapping<'a> {
    pub(crate) fn new(ctx: &'a Ctx<'_>, src: &ImageInfo, map: &ImageInfo) -> Result<Self> {
        let layer = ctx.str("map_layer")?;
        let l = map.layer(layer).ok_or_else(|| ctx.error(format!("Map has no {layer} layer. Choose a Map layer.")))?;
        let channels = ctx.str("channels")?;
        let slot = |c: &str| {
            l.slot(c).ok_or_else(|| {
                ctx.error(format!("Map layer {layer} has no {c} channel. Choose a different coordinate pair."))
            })
        };
        let slots = [slot(&channels[..1])?, slot(&channels[1..])?];
        let alpha = if ctx.bool("use_alpha")? && channels != "ba" { l.slot("a") } else { None };
        let w = src.format.width as f32;
        let h = src.format.height as f32;
        let pad = if ctx.str("convention")? == "centres" { 0.5 } else { 0. };
        let bottom = ctx.str("origin")? == "bottom";
        let scale = [w - 2. * pad, if bottom { 2. * pad - h } else { h - 2. * pad }];
        let bias = [pad, if bottom { h - pad } else { pad }];
        Ok(Self { layer, slots, alpha, scale, bias })
    }

    fn coords(&self, pixel: [f32; 4]) -> [f32; 2] {
        std::array::from_fn(|k| {
            let v = pixel[self.slots[k]] * self.scale[k] + self.bias[k];
            // The division in a float32 identity map can be one ULP off.
            let centre = v.floor() + 0.5;
            if (v - centre).abs() <= f32::EPSILON * self.scale[k].abs() { centre } else { v }
        })
    }
}

impl Op for STMap {
    fn narrows(&self) -> bool {
        true
    }
    fn input_layers(&self, ctx: &Ctx<'_>, layers: &LayerSet, input: usize, _: &ImageInfo) -> LayerSet {
        if input == 0 { layers.clone() } else { LayerSet::from([ctx.str("map_layer").unwrap_or("rgba").to_owned()]) }
    }
    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let src = inputs[0].ok_or_else(|| ctx.error("Connect the image to Source."))?;
        let map = inputs[1]
            .ok_or_else(|| ctx.error("Connect a coordinate image to Map. Use Raw data for an imported ST map."))?;
        Mapping::new(ctx, src, map)?;
        let mut out = src.clone();
        out.format = map.format;
        out.data_window = map.data_window;
        Ok(out)
    }
    fn request(&self, _: &Ctx<'_>, region: Rect, input: usize, info: &ImageInfo) -> Rect {
        // A single tile of an arbitrary map can address the entire source.
        if input == 0 && !region.is_empty() { info.data_window } else { region }
    }
    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let src = inputs[0].as_ref().ok_or_else(|| ctx.error("Connect Source."))?;
        let map = inputs[1].as_ref().ok_or_else(|| ctx.error("Connect Map."))?;
        let m = Mapping::new(ctx, &src.info, &map.info)?;
        let filter = Filter::from_ctx(ctx)?;
        let mut out = Tile::default();
        for l in &info.layers {
            let plane = crate::painted(tile, |x, y| {
                if !map.info.data_window.contains(x, y) {
                    return [0.; 4];
                }
                let p = map.pixel(m.layer, x, y);
                let a = m.alpha.map_or(1., |i| p[i].clamp(0., 1.));
                if !a.is_finite() || a <= 0. {
                    return [0.; 4];
                }
                filter.at(src, &l.name, m.coords(p)).map(|v| v * a)
            });
            out.layers.insert(l.name.clone(), Arc::new(plane));
        }
        Ok(out)
    }
}
