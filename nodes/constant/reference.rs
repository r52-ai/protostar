// SPDX-License-Identifier: MIT OR Apache-2.0
//! Constant: one colour over the comp's whole format. The CPU reference,
//! the source of truth for the kernel (ADR 0013).

use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, Op, Plane, Result, Tile, TileId};

#[derive(Debug, Default)]
pub struct Constant;

impl Op for Constant {
    fn info(&self, ctx: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        Ok(crate::generated(ctx))
    }

    fn render(&self, ctx: &Ctx<'_>, _: &ImageInfo, _: TileId, _: &[Option<Input>]) -> Result<Tile> {
        let mut plane = Plane::zero();
        plane.px.fill(ctx.rgba("colour")?);
        let mut out = Tile::default();
        out.layers.insert("rgba".to_owned(), Arc::new(plane));
        Ok(out)
    }
}
