// SPDX-License-Identifier: MIT OR Apache-2.0
//! Shuffle: picks a layer and moves channels, from one image or two. The
//! CPU reference, the source of truth for the kernel (ADR 0013).
//!
//! Each of the output layer's four channels comes from a channel of the
//! `from` layer of `in`, from one of the `copy_layer` layer of `copy_from`,
//! or is 0 or 1. Channels go by place, so `r` is the first channel of a
//! layer whatever it is called, as `z` is of `depth`.
//!
//! A pick the source doesn't have writes nothing: the output layer keeps
//! what it had there, and a light with no alpha brought into `rgba` leaves
//! the alpha alone. An output layer that isn't there yet is added, with the
//! channels `r`, `g`, `b` and `a`. Every other layer passes through.
//!
//! The `matte` output is what Alpha's setting picks, on its own, so that any
//! channel of an image can go where a matte is wanted.
//!
//! Ported from r52Protostar's `shuffle.rs`.

use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, LayerInfo, LayerSet, Op, Plane, Precision, Result, Tile, TileId};

/// Where one output channel comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    /// What the output layer had, or 0.
    Keep,
    /// A slot of `in`'s layer.
    In(usize),
    /// A slot of `copy_from`'s layer.
    Copy(usize),
    Const(f32),
}

/// What a Shuffle does, worked out from its settings and its inputs.
#[derive(Clone, Debug, PartialEq)]
pub struct Routes {
    pub from: String,
    pub copy: String,
    pub to: String,
    /// For each slot of the output layer.
    pub picks: [Pick; 4],
    /// The output layer as it comes out.
    pub layer: LayerInfo,
}

const SETTINGS: [&str; 4] = ["red", "green", "blue", "alpha"];

fn picked(ctx: &Ctx<'_>, setting: &str) -> Result<Pick> {
    let v = ctx.str(setting)?;
    let slot = |s: &str| ["r", "g", "b", "a"].iter().position(|c| *c == s);
    match (v, v.strip_prefix("copy_").and_then(slot), slot(v)) {
        ("zero", _, _) => Ok(Pick::Const(0.0)),
        ("one", _, _) => Ok(Pick::Const(1.0)),
        (_, Some(s), _) => Ok(Pick::Copy(s)),
        (_, _, Some(s)) => Ok(Pick::In(s)),
        _ => Err(ctx.error(format!("can't take {setting} from {v}"))),
    }
}

/// # Errors
/// When a layer it picks from isn't there, or it picks from `copy_from` and
/// that isn't connected.
pub fn routes(ctx: &Ctx<'_>, input: &ImageInfo, copy: Option<&ImageInfo>) -> Result<Routes> {
    let (from, copy_layer, to) = (ctx.str("from")?, ctx.str("copy_layer")?, ctx.str("to")?);
    if to.is_empty() {
        return Err(ctx.error("needs a layer to fill in To layer"));
    }
    let mut picks = [Pick::Keep; 4];
    for (p, s) in picks.iter_mut().zip(SETTINGS) {
        *p = picked(ctx, s)?;
    }
    let source =
        |info: &ImageInfo, name: &str| info.layer(name).cloned().ok_or_else(|| ctx.error(crate::no_layer(info, name)));
    let a = if picks.iter().any(|p| matches!(p, Pick::In(_))) { Some(source(input, from)?) } else { None };
    let b = if picks.iter().any(|p| matches!(p, Pick::Copy(_))) {
        let copy = copy.ok_or_else(|| ctx.error("takes a channel from Copy from, which isn't connected"))?;
        Some(source(copy, copy_layer)?)
    } else {
        None
    };
    // What the sources don't have writes nothing.
    for p in &mut picks {
        let there = match *p {
            Pick::In(s) => a.as_ref().is_some_and(|l| s < l.channels.len()),
            Pick::Copy(s) => b.as_ref().is_some_and(|l| s < l.channels.len()),
            _ => true,
        };
        if !there {
            *p = Pick::Keep;
        }
    }
    let float = a.iter().chain(&b).any(|l| l.precision == Precision::Float);
    let mut layer = input.layer(to).cloned().unwrap_or_else(|| LayerInfo {
        name: to.to_owned(),
        channels: ["r", "g", "b", "a"].map(String::from).to_vec(),
        precision: Precision::Half,
    });
    if float {
        layer.precision = Precision::Float;
    }
    // An RGB layer gains an alpha when one is written; any other layer keeps
    // the channels it has.
    if layer.channels == ["r", "g", "b"] && picks[3] != Pick::Keep {
        layer.channels.push("a".into());
    }
    for p in picks.iter_mut().skip(layer.channels.len()) {
        *p = Pick::Keep;
    }
    Ok(Routes { from: from.to_owned(), copy: copy_layer.to_owned(), to: to.to_owned(), picks, layer })
}

#[derive(Debug, Default)]
pub struct Shuffle;

impl Op for Shuffle {
    fn narrows(&self) -> bool {
        true
    }

    fn input_layers(&self, ctx: &Ctx<'_>, layers: &LayerSet, input: usize, _: &ImageInfo) -> LayerSet {
        let name = |p: &str| ctx.str(p).unwrap_or_default().to_owned();
        if ctx.output == "matte" {
            return if input == 0 { [name("from"), name("to")].into() } else { [name("copy_layer")].into() };
        }
        let filled = layers.contains(&name("to"));
        match (input, filled) {
            (0, true) => layers.iter().cloned().chain([name("from")]).collect(),
            (0, false) => layers.clone(),
            (_, true) => LayerSet::from([name("copy_layer")]),
            (_, false) => LayerSet::new(),
        }
    }

    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let input = inputs[0].ok_or_else(|| ctx.error("needs its in input connected"))?;
        let copy = inputs.get(1).copied().flatten();
        let r = routes(ctx, input, copy)?;
        let mut info = input.clone();
        if r.picks.iter().any(|p| matches!(p, Pick::Copy(_)))
            && let Some(c) = copy
        {
            info.data_window = info.data_window.union(&c.data_window);
        }
        if ctx.output == "matte" {
            info.layers = vec![LayerInfo::rgba()];
            return Ok(info);
        }
        match info.layers.iter_mut().find(|l| l.name == r.to) {
            Some(l) => *l = r.layer,
            None => info.layers.push(r.layer),
        }
        Ok(info)
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let input = inputs[0].as_ref().ok_or_else(|| ctx.error("needs its in input connected"))?;
        let copy = inputs.get(1).and_then(Option::as_ref);
        let to = ctx.str("to")?;
        let matte = ctx.output == "matte";
        let mut out = Tile::default();
        if !matte {
            for l in info.layers.iter().filter(|l| l.name != to) {
                out.layers.insert(l.name.clone(), input.plane(&l.name, tile));
            }
            if info.layer(to).is_none() {
                return Ok(out); // not asked for
            }
        }
        let r = routes(ctx, &input.info, copy.map(|c| &c.info))?;
        let from = input.plane(&r.from, tile);
        let second = copy.map(|c| c.plane(&r.copy, tile));
        let mut plane = (*input.plane(to, tile)).clone();
        for (i, px) in plane.px.iter_mut().enumerate() {
            for (v, p) in px.iter_mut().zip(r.picks) {
                *v = match p {
                    Pick::Keep => *v,
                    Pick::In(s) => from.px[i][s],
                    Pick::Copy(s) => second.as_ref().map_or(0.0, |c: &Arc<Plane>| c.px[i][s]),
                    Pick::Const(c) => c,
                };
            }
            if matte {
                *px = [px[3]; 4];
            }
        }
        out.layers.insert(if matte { "rgba" } else { to }.to_owned(), Arc::new(plane));
        Ok(out)
    }
}
