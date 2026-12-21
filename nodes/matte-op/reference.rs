// SPDX-License-Identifier: MIT OR Apache-2.0
//! MatteOp: combines two mattes, or inverts one, then takes a garbage
//! matte away. The CPU reference, the source of truth for the kernel
//! (ADR 0013).
//!
//! ```text
//! max:       out = max(a, b)
//! min:       out = min(a, b)
//! multiply:  out = a × b
//! subtract:  out = a − b
//! invert:    out = 1 − a           (B is ignored)
//! then, with a garbage matte g:   out × (1 − clamp(g, 0, 1))
//! ```
//!
//! Nothing else is clamped, as in Nuke's ChannelMerge and Invert, whose
//! results these are to the last bit (`tests/nuke.json`): a subtract can
//! go below 0, and an invert of a matte above 1 does too.
//!
//! Every channel of every layer of A changes alike, against the same
//! channel of B's layer of that name (0 where B hasn't one, or isn't
//! connected): a matte holds the same value in all four. The garbage
//! matte is read from its `rgba` alpha, as a mask is. The data window is
//! the union of A's and B's; an invert also covers the format, since past
//! A's window, where A is 0, it gives 1.

use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, Op, Plane, Result, Tile, TileId};

/// MatteOp's operations, in the manifest's order (the kernel's
/// `params.op`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatteOpKind {
    Max,
    Min,
    Multiply,
    Subtract,
    Invert,
}

impl MatteOpKind {
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "max" => Self::Max,
            "min" => Self::Min,
            "multiply" => Self::Multiply,
            "subtract" => Self::Subtract,
            "invert" => Self::Invert,
            _ => return None,
        })
    }

    /// The operation's setting.
    ///
    /// # Errors
    /// When `op` doesn't read or names no operation.
    pub fn from_ctx(ctx: &Ctx<'_>) -> Result<Self> {
        let op = ctx.str("op")?;
        Self::named(op).ok_or_else(|| ctx.error(format!("has no operation {op}")))
    }

    /// One value: `a` and `b` the two mattes there.
    #[inline]
    #[must_use]
    pub fn apply(self, a: f32, b: f32) -> f32 {
        match self {
            Self::Max => a.max(b),
            Self::Min => a.min(b),
            Self::Multiply => a * b,
            Self::Subtract => a - b,
            Self::Invert => 1.0 - a,
        }
    }
}

/// One output value: the operation on `a` and `b`, then the garbage matte
/// `g` taken away (`None` with none connected).
#[inline]
#[must_use]
pub fn matte_op(op: MatteOpKind, a: f32, b: f32, g: Option<f32>) -> f32 {
    let v = op.apply(a, b);
    g.map_or(v, |g| v * (1.0 - g.clamp(0.0, 1.0)))
}

#[derive(Debug, Default)]
pub struct MatteOp;

impl Op for MatteOp {
    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let a = inputs[0].ok_or_else(|| ctx.error("needs its a input connected"))?;
        let (b, garbage) = (inputs.get(1).copied().flatten(), inputs.get(2).copied().flatten());
        if garbage.is_some_and(|g| g.layer("rgba").is_none()) {
            return Err(ctx.error("needs an rgba layer in its garbage matte"));
        }
        let op = MatteOpKind::from_ctx(ctx)?;
        let mut info = a.clone();
        match (op, b) {
            (MatteOpKind::Invert, _) => info.data_window = info.data_window.union(&info.format_rect()),
            (_, Some(b)) => info.data_window = info.data_window.union(&b.data_window),
            (_, None) => {}
        }
        Ok(info)
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let a = inputs[0].as_ref().ok_or_else(|| ctx.error("needs its a input connected"))?;
        let (b, garbage) = (inputs.get(1).and_then(Option::as_ref), inputs.get(2).and_then(Option::as_ref));
        let op = MatteOpKind::from_ctx(ctx)?;
        let g = garbage.map(|g| g.plane("rgba", tile));
        let zero = Arc::new(Plane::zero());
        let r = tile.rect();
        let mut out = Tile::default();
        for l in &info.layers {
            let pa = a.plane(&l.name, tile);
            let pb = match b {
                Some(b) if op != MatteOpKind::Invert && b.info.layer(&l.name).is_some() => b.plane(&l.name, tile),
                _ => Arc::clone(&zero),
            };
            let mut plane = Plane::zero();
            for y in r.y0..r.y1 {
                for x in r.x0..r.x1 {
                    let i = Plane::index(tile, x, y);
                    let gv = g.as_ref().map(|g| g.px[i][3]);
                    for s in 0..4 {
                        plane.px[i][s] = matte_op(op, pa.px[i][s], pb.px[i][s], gv);
                    }
                }
            }
            out.layers.insert(l.name.clone(), Arc::new(plane));
        }
        Ok(out)
    }
}
