// SPDX-License-Identifier: MIT OR Apache-2.0
//! Cryptomatte: a matte for any object of a render, by name. The CPU
//! reference, the source of truth for the kernel (ADR 0013).
//!
//! A render with a Cryptomatte holds, for each pixel, pairs of numbers: an
//! object's ID and how much of the pixel it covers, the most first. The
//! pairs fill layers named after the Cryptomatte and numbered from 00, two
//! pairs a layer: `CryptoObject00` is (ID, coverage, ID, coverage) in its
//! r, g, b and a. An object's matte is the sum of the coverages beside its
//! ID:
//!
//! ```text
//! matte = min(1, Σ coverage where ID is one of those asked for)
//! out   = (rgb / alpha × matte, matte)
//! ```
//!
//! An ID is the 32-bit MurmurHash3 of the object's name, read as a float
//! (Psyop's Cryptomatte specification 1.2). Where the float would be a
//! denormal, an infinity or not a number, whose bits a program might lose,
//! one bit of its exponent is flipped. The file's header can also hold a
//! manifest, a list of every name and its ID; the manifest's ID wins.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, LayerInfo, LayerSet, Op, Plane, Result, Tile, TileId};

/// MurmurHash3, the x86 32-bit kind with seed 0 (Austin Appleby, public
/// domain).
#[must_use]
pub fn murmur3(bytes: &[u8]) -> u32 {
    let scramble = |k: u32| k.wrapping_mul(0xcc9e_2d51).rotate_left(15).wrapping_mul(0x1b87_3593);
    let mut h = 0u32;
    let (chunks, rest) = bytes.as_chunks::<4>();
    for c in chunks {
        h ^= scramble(u32::from_le_bytes(*c));
        h = h.rotate_left(13).wrapping_mul(5).wrapping_add(0xe654_6b64);
    }
    if !rest.is_empty() {
        h ^= scramble(rest.iter().rev().fold(0, |k, b| (k << 8) | u32::from(*b)));
    }
    h ^= bytes.len() as u32;
    h ^= h >> 16;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^ (h >> 16)
}

/// A name's ID, as the bits of the float a render holds.
#[must_use]
pub fn id_of(name: &str) -> u32 {
    let h = murmur3(name.as_bytes());
    match (h >> 23) & 255 {
        0 | 255 => h ^ (1 << 23),
        _ => h,
    }
}

/// The Cryptomattes a file's header names, such as `CryptoObject`, in the
/// header's order.
#[must_use]
pub fn names(attributes: &BTreeMap<String, String>) -> Vec<String> {
    attributes
        .iter()
        .filter(|(k, _)| k.starts_with("cryptomatte/") && k.ends_with("/name"))
        .map(|(_, v)| v.clone())
        .collect()
}

/// Which of Cryptomatte `name`'s layers `layer` is: 0 for `CryptoObject00`.
/// `None` for another layer, its preview (`CryptoObject`) included.
#[must_use]
pub fn level(layer: &str, name: &str) -> Option<usize> {
    let digits = layer.strip_prefix(name)?;
    (digits.len() == 2 && digits.bytes().all(|b| b.is_ascii_digit())).then(|| digits.parse().ok())?
}

/// The Cryptomattes an image holds: those its header names, or when it
/// names none, those its layers' names give away.
#[must_use]
pub fn held(info: &ImageInfo) -> Vec<String> {
    let mut out = names(&info.attributes);
    if out.is_empty() {
        for l in &info.layers {
            if let Some(base) = l.name.strip_suffix("00")
                && base.to_ascii_lowercase().contains("crypto")
            {
                out.push(base.to_owned());
            }
        }
    }
    out.retain(|n| info.layers.iter().any(|l| level(&l.name, n).is_some()));
    out
}

/// The layers that hold Cryptomatte `name`'s pairs, in order.
#[must_use]
pub fn levels(info: &ImageInfo, name: &str) -> Vec<String> {
    let mut out: Vec<(usize, String)> =
        info.layers.iter().filter_map(|l| Some((level(&l.name, name)?, l.name.clone()))).collect();
    out.sort();
    out.into_iter().map(|(_, l)| l).collect()
}

/// Whether `layer` holds IDs, which must never be converted or filtered as
/// colour is.
#[must_use]
pub fn is_ids(info: &ImageInfo, layer: &str) -> bool {
    held(info).iter().any(|n| level(layer, n).is_some())
}

/// Every name the header's manifest lists for Cryptomatte `name`, and its
/// ID. Empty when the header holds none.
#[must_use]
pub fn manifest(attributes: &BTreeMap<String, String>, name: &str) -> BTreeMap<String, u32> {
    let text = attributes.iter().find_map(|(k, v)| {
        let key = k.strip_suffix("/name").filter(|k| k.starts_with("cryptomatte/") && v == name)?;
        attributes.get(&format!("{key}/manifest"))
    });
    let doc: BTreeMap<String, String> = text.and_then(|t| serde_json::from_str(t).ok()).unwrap_or_default();
    doc.into_iter().filter_map(|(n, hex)| Some((n, u32::from_str_radix(&hex, 16).ok()?))).collect()
}

/// Whether `name` fits `pattern`, where each `*` stands for anything.
#[must_use]
pub fn fits(pattern: &str, name: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = name.strip_prefix(first) else { return false };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else { return rest.is_empty() };
    for p in middle {
        match rest.find(p) {
            Some(i) => rest = &rest[i + p.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

/// The IDs `wanted` asks for: names with commas between them, matched
/// against the manifest where they hold a `*`, else the manifest's ID or
/// the name's own hash. `#1a2b3c4d` is an ID itself, for a render with no
/// manifest. Sorted.
#[must_use]
pub fn ids(wanted: &str, manifest: &BTreeMap<String, u32>) -> Vec<u32> {
    let mut out = BTreeSet::new();
    for w in wanted.split(',').map(str::trim).filter(|w| !w.is_empty()) {
        if let Some(id) = w.strip_prefix('#').filter(|h| h.len() == 8).and_then(|h| u32::from_str_radix(h, 16).ok()) {
            out.insert(id);
        } else if w.contains('*') {
            out.extend(manifest.iter().filter(|(n, _)| fits(w, n)).map(|(_, id)| *id));
        } else {
            out.insert(manifest.get(w).copied().unwrap_or_else(|| id_of(w)));
        }
    }
    out.into_iter().collect()
}

/// What the node works from, worked out once.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    /// The layers to read pairs from.
    pub levels: Vec<String>,
    /// The IDs asked for, sorted.
    pub ids: Vec<u32>,
}

impl Pick {
    /// # Errors
    /// When the image holds no Cryptomatte, or not the one asked for.
    pub fn from_ctx(ctx: &Ctx<'_>, info: &ImageInfo) -> Result<Self> {
        let there = held(info);
        let wanted = ctx.str("cryptomatte")?.trim();
        let name = match (wanted, there.first()) {
            (_, None) => {
                let layers: Vec<&str> = info.layers.iter().map(|l| l.name.as_str()).collect();
                return Err(
                    ctx.error(format!("finds no Cryptomatte in its input, whose layers are {}", layers.join(", ")))
                );
            }
            ("", Some(first)) => first,
            (w, _) => there
                .iter()
                .find(|n| *n == w)
                .ok_or_else(|| ctx.error(format!("has no Cryptomatte called {w}: there is {}", there.join(", "))))?,
        };
        Ok(Self { levels: levels(info, name), ids: ids(ctx.str("names")?, &manifest(&info.attributes, name)) })
    }

    /// The matte from one pixel's pairs, a level at a time.
    pub fn matte(&self, pairs: impl Iterator<Item = [f32; 4]>) -> f32 {
        let mut sum = 0.0;
        for [a, ca, b, cb] in pairs {
            for (id, c) in [(a, ca), (b, cb)] {
                if self.ids.binary_search(&id.to_bits()).is_ok() {
                    sum += c;
                }
            }
        }
        sum.clamp(0.0, 1.0)
    }
}

/// The colour inside the matte, premultiplied by it: what the object keeps
/// of a pixel it shares with others.
#[must_use]
pub fn cut(c: [f32; 4], alpha: Option<usize>, matte: f32) -> [f32; 4] {
    let share = match alpha.map(|s| c[s]) {
        Some(a) if a > matte => matte / a,
        Some(_) if matte > 0.0 => 1.0,
        _ => matte,
    };
    [c[0] * share, c[1] * share, c[2] * share, matte]
}

#[derive(Debug, Default)]
pub struct Cryptomatte;

impl Op for Cryptomatte {
    fn narrows(&self) -> bool {
        true
    }

    fn input_layers(&self, ctx: &Ctx<'_>, layers: &LayerSet, _: usize, info: &ImageInfo) -> LayerSet {
        let mut l = if ctx.output == "matte" { LayerSet::new() } else { layers.clone() };
        if layers.contains("rgba") {
            l.extend(Pick::from_ctx(ctx, info).map(|p| p.levels).unwrap_or_default());
        }
        l
    }

    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let input = inputs[0].ok_or_else(|| ctx.error("needs its in input connected"))?;
        Pick::from_ctx(ctx, input)?;
        let mut info = input.clone();
        if ctx.output == "matte" {
            info.layers = vec![LayerInfo::rgba()];
            return Ok(info);
        }
        match info.layers.iter_mut().find(|l| l.name == "rgba") {
            Some(l) if l.channels.len() >= 3 => l.channels = LayerInfo::rgba().channels,
            _ => return Err(ctx.error(crate::no_layer(input, "rgba"))),
        }
        Ok(info)
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let input = inputs[0].as_ref().ok_or_else(|| ctx.error("needs its in input connected"))?;
        let mut out = Tile::default();
        for l in info.layers.iter().filter(|l| l.name != "rgba") {
            out.layers.insert(l.name.clone(), input.plane(&l.name, tile));
        }
        if info.layer("rgba").is_none() {
            return Ok(out); // not asked for
        }
        let p = Pick::from_ctx(ctx, &input.info)?;
        let pairs: Vec<Arc<Plane>> = p.levels.iter().map(|l| input.plane(l, tile)).collect();
        let colour = input.plane("rgba", tile);
        let alpha = input.info.layer("rgba").and_then(|l| l.slot("a"));
        let mut plane = Plane::zero();
        for (i, px) in plane.px.iter_mut().enumerate() {
            let m = p.matte(pairs.iter().map(|l| l.px[i]));
            *px = if ctx.output == "matte" { [m; 4] } else { cut(colour.px[i], alpha, m) };
        }
        out.layers.insert("rgba".to_owned(), Arc::new(plane));
        Ok(out)
    }
}
