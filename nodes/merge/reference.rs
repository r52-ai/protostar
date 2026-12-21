// SPDX-License-Identifier: MIT OR Apache-2.0
//! Merge: combines A and B, channel by channel. The CPU reference, the
//! source of truth for the kernel (ADR 0013).
//!
//! Every operation works on premultiplied colour, which is what renderers
//! write and what makes `over` a single line: `A + B (1 − a)`, where `a` is
//! A's alpha. The names and formulas are Nuke's Merge's, B being the main
//! line and A what comes in from the side.
//!
//! The output is B with one layer, `output`, written: `op(A[a_layer],
//! B[b_layer])` for every channel either layer has, matched by name. A
//! channel one side lacks is 0 there. An existing output layer keeps the
//! channels Merge doesn't compute. Each input's alpha is its layer's own
//! `a`, else its `rgba.a`, else 0, so an RGB-only light group merged `over`
//! still respects the object's edges.
//!
//! Mix and the mask blend towards B's own output layer: where the mask is 0
//! the layer is as B had it. The data window is the union of A's and B's.
//! With no A, B passes through; with no B, A merges onto nothing.
//!
//! Ported from r52Protostar's `merge.rs`, with `atop`, `xor`, `in`, `out`,
//! `mask` and `stencil` added for the A3_FIGHT comp.

use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, LayerInfo, LayerSet, Op, Plane, Precision, Result, Tile, TileId};

/// Merge's operations, by their Nuke names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeOp {
    Over,
    Under,
    Plus,
    Minus,
    From,
    Multiply,
    Screen,
    Max,
    Min,
    Difference,
    Atop,
    Xor,
    In,
    Out,
    Mask,
    Stencil,
}

impl MergeOp {
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "over" => Self::Over,
            "under" => Self::Under,
            "plus" => Self::Plus,
            "minus" => Self::Minus,
            "from" => Self::From,
            "multiply" => Self::Multiply,
            "screen" => Self::Screen,
            "max" => Self::Max,
            "min" => Self::Min,
            "difference" => Self::Difference,
            "atop" => Self::Atop,
            "xor" => Self::Xor,
            "in" => Self::In,
            "out" => Self::Out,
            "mask" => Self::Mask,
            "stencil" => Self::Stencil,
            _ => return None,
        })
    }

    /// One channel: `a` and `b` the values, `aa` and `ba` the alphas.
    #[inline]
    #[must_use]
    pub fn apply(self, a: f32, b: f32, aa: f32, ba: f32) -> f32 {
        match self {
            Self::Over => a + b * (1.0 - aa),
            Self::Under => a * (1.0 - ba) + b,
            Self::Plus => a + b,
            Self::Minus => a - b,
            Self::From => b - a,
            Self::Multiply => a * b,
            // Defined for 0..1; where both are above 1 (scene-linear
            // highlights) the formula would darken, so take the larger.
            Self::Screen => {
                if a <= 1.0 || b <= 1.0 {
                    a + b - a * b
                } else {
                    a.max(b)
                }
            }
            Self::Max => a.max(b),
            Self::Min => a.min(b),
            Self::Difference => (a - b).abs(),
            Self::Atop => a * ba + b * (1.0 - aa),
            Self::Xor => a * (1.0 - ba) + b * (1.0 - aa),
            Self::In => a * ba,
            Self::Out => a * (1.0 - ba),
            Self::Mask => b * aa,
            Self::Stencil => b * (1.0 - aa),
        }
    }
}

/// Channels in their usual order: r g b a, then x y z, then the rest.
fn rank(c: &str) -> (usize, &str) {
    (["r", "g", "b", "a", "x", "y", "z"].iter().position(|n| *n == c).unwrap_or(7), c)
}

/// The output layer: what B has there, plus every channel either merged
/// layer has.
fn output_layer(ctx: &Ctx<'_>, a: &ImageInfo, b: Option<&ImageInfo>) -> Result<LayerInfo> {
    let (out, la, lb) = (ctx.str("output")?, ctx.str("a_layer")?, ctx.str("b_layer")?);
    let existing = b.and_then(|b| b.layer(out));
    let mut channels: Vec<String> = existing.map(|l| l.channels.clone()).unwrap_or_default();
    let sources = [a.layer(la), b.and_then(|b| b.layer(lb))];
    if sources.iter().all(Option::is_none) {
        return Err(ctx.error(format!("has neither A layer {la} nor B layer {lb} to merge")));
    }
    for c in sources.iter().flatten().flat_map(|l| &l.channels) {
        if !channels.contains(c) {
            channels.push(c.clone());
        }
    }
    if existing.is_none() {
        channels.sort_by(|x, y| rank(x).cmp(&rank(y)));
    }
    if channels.len() > 4 {
        return Err(ctx.error(format!("would put {} channels in {out}; a layer holds 4", channels.len())));
    }
    let precision = sources.iter().flatten().map(|l| l.precision).max_by_key(|p| *p == Precision::Float);
    Ok(LayerInfo {
        name: out.to_owned(),
        channels,
        precision: existing.map_or(precision.unwrap_or_default(), |l| l.precision),
    })
}

/// Where one channel of the output layer comes from: its slot in A's
/// layer, B's layer and B's own output layer, and whether Merge computes it.
struct Slot {
    a: Option<usize>,
    b: Option<usize>,
    before: Option<usize>,
    computed: bool,
}

/// An input's alpha for `layer`: the layer's own, else `rgba`'s.
pub(crate) fn alpha_of(info: &ImageInfo, layer: &str) -> Option<(String, usize)> {
    if let Some(s) = info.layer(layer).and_then(|l| l.slot("a")) {
        return Some((layer.to_owned(), s));
    }
    info.layer("rgba").and_then(|l| l.slot("a")).map(|s| ("rgba".to_owned(), s))
}

#[derive(Debug, Default)]
pub struct Merge;

impl Op for Merge {
    fn narrows(&self) -> bool {
        true
    }

    fn input_layers(&self, ctx: &Ctx<'_>, layers: &LayerSet, input: usize, info: &ImageInfo) -> LayerSet {
        // B supplies all pass-through layers and the pre-mix output. Only
        // the computed layer needs the merge inputs, their alpha and the mask.
        let mut wanted = if input == 0 { layers.clone() } else { LayerSet::new() };
        if !layers.contains(ctx.str("output").unwrap_or_default()) {
            return wanted;
        }
        if input == 2 {
            return LayerSet::from(["rgba".to_owned()]);
        }
        let layer = ctx.str(if input == 0 { "b_layer" } else { "a_layer" }).unwrap_or_default();
        wanted.insert(layer.to_owned());
        if let Some((alpha, _)) = alpha_of(info, layer) {
            wanted.insert(alpha);
        }
        wanted
    }

    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let (b, a) = (inputs[0], inputs.get(1).copied().flatten());
        let Some(a) = a else {
            return b.cloned().ok_or_else(|| ctx.error("needs an input connected"));
        };
        let layer = output_layer(ctx, a, b)?;
        let mut info = match b {
            Some(b) => b.clone(),
            None => ImageInfo { layers: Vec::new(), ..ImageInfo::empty(a.format, &a.colour_space) },
        };
        info.data_window = info.data_window.union(&a.data_window);
        match info.layers.iter_mut().find(|l| l.name == layer.name) {
            Some(l) => *l = layer,
            None => info.layers.push(layer),
        }
        Ok(info)
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let (b, a, mask) =
            (inputs[0].as_ref(), inputs.get(1).and_then(Option::as_ref), inputs.get(2).and_then(Option::as_ref));
        let Some(a) = a else {
            let b = b.ok_or_else(|| ctx.error("needs an input connected"))?;
            let mut out = Tile::default();
            for l in &info.layers {
                out.layers.insert(l.name.clone(), b.plane(&l.name, tile));
            }
            return Ok(out);
        };
        let op = ctx.str("operation")?;
        let op = MergeOp::named(op).ok_or_else(|| ctx.error(format!("has no operation {op}")))?;
        let (out_name, la, lb) = (ctx.str("output")?, ctx.str("a_layer")?, ctx.str("b_layer")?);
        let mix = ctx.f32("mix")?.clamp(0.0, 1.0);

        let mut out = Tile::default();
        if let Some(b) = b {
            for l in &info.layers {
                if l.name != out_name {
                    out.layers.insert(l.name.clone(), b.plane(&l.name, tile));
                }
            }
        }

        let Some(out_layer) = info.layer(out_name) else { return Ok(out) };
        let zero = Arc::new(Plane::zero());
        let plane_of = |input: Option<&Input>, layer: &str| match input {
            Some(i) if i.info.layer(layer).is_some() => i.plane(layer, tile),
            _ => Arc::clone(&zero),
        };
        let a_info = a.info.layer(la);
        let b_info = b.and_then(|b| b.info.layer(lb));
        let (pa, pb) = (plane_of(Some(a), la), plane_of(b, lb));
        let before = plane_of(b, out_name);
        let before_info = b.and_then(|b| b.info.layer(out_name));
        let alpha_a = alpha_of(&a.info, la).map(|(l, s)| (plane_of(Some(a), &l), s));
        let alpha_b = b.and_then(|b| alpha_of(&b.info, lb)).map(|(l, s)| (plane_of(b, &l), s));

        // For each output slot: where it is in A's layer, B's layer and B's
        // own output layer, and whether Merge computes it.
        let slots: Vec<Slot> = out_layer
            .channels
            .iter()
            .map(|c| {
                let a = a_info.and_then(|l| l.slot(c));
                let b = b_info.and_then(|l| l.slot(c));
                Slot { a, b, before: before_info.and_then(|l| l.slot(c)), computed: a.is_some() || b.is_some() }
            })
            .collect();

        let r = tile.rect();
        let mut plane = Plane::zero();
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                let i = Plane::index(tile, x, y);
                let aa = alpha_a.as_ref().map_or(0.0, |(p, s)| p.px[i][*s]);
                let ba = alpha_b.as_ref().map_or(0.0, |(p, s)| p.px[i][*s]);
                let mut m = mix;
                if let Some(mask) = mask {
                    m *= mask.pixel("rgba", x, y)[3].clamp(0.0, 1.0);
                }
                for (o, slot) in slots.iter().enumerate() {
                    let old = slot.before.map_or(0.0, |s| before.px[i][s]);
                    plane.px[i][o] = if slot.computed {
                        let av = slot.a.map_or(0.0, |s| pa.px[i][s]);
                        let bv = slot.b.map_or(0.0, |s| pb.px[i][s]);
                        let v = op.apply(av, bv, aa, ba);
                        if m == 1.0 { v } else { old + (v - old) * m }
                    } else {
                        old
                    };
                }
            }
        }
        out.layers.insert(out_name.to_owned(), Arc::new(plane));
        Ok(out)
    }
}
