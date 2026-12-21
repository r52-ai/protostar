// SPDX-License-Identifier: MIT OR Apache-2.0
//! ColourSpace: convert colour from one colour space to another, through
//! the comp's OCIO config (ADR 0009). The CPU reference (ADR 0013).
//!
//! A colour space is two things: **primaries**, the exact red, green and
//! blue the three numbers mean (with a white point), and a **curve**, how
//! the numbers are stored. A conversion undoes the source's curve, changes
//! primaries, and applies the destination's curve. OCIO does the maths from
//! the config, so a conversion here matches one in any other OCIO app.
//!
//! `from` empty means the space the image says it is in (its `colour_space`
//! field: the working space after a Read); `to` empty means the comp's
//! working space. So a new ColourSpace changes nothing until it is set.
//! Alpha passes through. The output says it is in `to`.
//!
//! Into a log space (OCIO `encoding: log`, as ACEScct) the layer it
//! converts is stored as f32 between GPU nodes: half's rounding, small in
//! log, grows about 12 times when the image comes back to linear. Out of a
//! log space it goes back to half, the working default (ADR 0015); any
//! other conversion keeps the layer's precision.
//!
//! Rewritten on OCIO from r52Protostar's built-in transforms; checked
//! against Nuke 17.1v3's OCIOColorSpace (`tests/nuke.json`).

use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, Op, Precision, Result, Tile, TileId};

#[derive(Debug, Default)]
pub struct ColourSpace;

impl ColourSpace {
    /// The two spaces by their names in the config, empty fields filled in.
    pub(crate) fn spaces(ctx: &Ctx<'_>, image_space: &str) -> Result<(String, String)> {
        let pick = |name: &str, fallback: &str| -> Result<String> {
            let name = if name.is_empty() { fallback } else { name };
            ctx.colour
                .resolve(name)
                .map(str::to_owned)
                .ok_or_else(|| ctx.error(format!("names {name}, which the OCIO config doesn't have")))
        };
        Ok((pick(ctx.str("from")?, image_space)?, pick(ctx.str("to")?, ctx.working)?))
    }
}

impl Op for ColourSpace {
    fn narrows(&self) -> bool {
        true
    }

    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let mut info = inputs[0].cloned().ok_or_else(|| ctx.error("needs its in input connected"))?;
        let (from, to) = Self::spaces(ctx, &info.colour_space)?;
        let log = |space: &str| ctx.colour.encoding(space) == "log";
        let precision = match (log(&from), log(&to)) {
            (_, true) => Some(Precision::Float),
            (true, false) => Some(Precision::Half),
            (false, false) => None,
        };
        let layer = ctx.str("layer")?;
        if let Some(p) = precision
            && let Some(l) = info.layers.iter_mut().find(|l| l.name == layer)
        {
            l.precision = p;
        }
        info.colour_space = to;
        Ok(info)
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let input = inputs[0].as_ref().ok_or_else(|| ctx.error("needs its in input connected"))?;
        let (from, to) = Self::spaces(ctx, &input.info.colour_space)?;
        let layer = ctx.str("layer")?;
        if info.layer(layer).is_none() {
            return Ok(Tile::default()); // not asked for: the others pass through
        }
        let plane = input.plane(layer, tile);
        let transform = ctx.colour.convert(&from, &to)?;
        let mut out = Tile::default();
        if transform.is_no_op() {
            out.layers.insert(layer.to_owned(), plane);
            return Ok(out);
        }
        let mut plane = (*plane).clone();
        transform.apply_rgba_slice(plane.px.as_flattened_mut());
        out.layers.insert(layer.to_owned(), Arc::new(plane));
        Ok(out)
    }
}
