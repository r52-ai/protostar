// SPDX-License-Identifier: MIT OR Apache-2.0
//! Keyer: a colour difference key in the style of Nuke's IBK. The CPU
//! reference, the source of truth for the kernel (ADR 0013).
//!
//! For each pixel the plate `fg` is measured against the screen `c`: the
//! screen colour, or the clean plate's pixel when one is connected. On a
//! green screen, with red weight `rw` and the other (blue) weight `ow`:
//!
//! ```text
//! d   = fg.g − rw·fg.r − ow·fg.b        how far the plate leans to green
//! ds  = c.g  − rw·c.r  − ow·c.b         how far the screen does
//! a   = 1 − d / ds                      0 on the screen, 1 off it
//! rgb = max(fg − c·(1 − min(a, 1)), 0)  the screen subtracted
//! matte = clamp(max(a, luma(rgb)), 0, 1)
//! ```
//!
//! A blue screen swaps green and blue. `luma` uses the weights Nuke's IBK
//! does, whatever the working space: (0.2125, 0.7154, 0.0721), an older
//! rounding of Rec. 709's (0.2126, 0.7152, 0.0722) that Nuke uses in
//! several nodes, found by sampling it. Taking the larger of `a` and the subtracted colour's luma keeps
//! detail brighter than the screen, such as hair lit from behind, which the
//! difference alone would key away. With `subtract` off the colour is the
//! plate times the matte instead. Where the screen leans no further to its
//! colour than the plate could (`ds` at or below 0), nothing is keyed.
//!
//! These are the formulas Nuke's IBKGizmo gives with its defaults (luminance
//! match, autolevels and the background input off), sampled in
//! `tests/nuke.json`. The plate's own alpha is ignored.
//!
//! `out` is the plate's layers with `rgba` replaced by the keyed colour and
//! the matte; `matte` is one `rgba` layer holding the matte in every
//! channel, so it reads the same whichever channel a mask input picks.

use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, LayerInfo, LayerSet, Op, Plane, Result, Tile, TileId};

/// Below this the screen doesn't lean to its colour at all.
const TINY: f32 = 1e-6;

/// Luma weights, as IBK uses: Rec. 709's, rounded as Nuke does.
pub const LUMA: [f32; 3] = [0.2125, 0.7154, 0.0721];

/// The settings, read once per tile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyerParams {
    pub screen_colour: [f32; 3],
    /// Green when true, else blue.
    pub green: bool,
    pub red_weight: f32,
    pub other_weight: f32,
    pub subtract: bool,
    pub clip_black: f32,
    pub clip_white: f32,
}

impl KeyerParams {
    /// # Errors
    /// When a parameter is missing or of the wrong kind.
    pub fn from_ctx(ctx: &Ctx<'_>) -> Result<Self> {
        let c = ctx.rgba("screen_colour")?;
        let green = match ctx.str("screen")? {
            "green" => true,
            "blue" => false,
            _ => c[1] > c[2],
        };
        Ok(Self {
            screen_colour: [c[0], c[1], c[2]],
            green,
            red_weight: ctx.f32("red_weight")?,
            other_weight: ctx.f32("other_weight")?,
            subtract: ctx.bool("subtract")?,
            clip_black: ctx.f32("clip_black")?,
            clip_white: ctx.f32("clip_white")?,
        })
    }

    /// How far `px` leans to the screen's colour.
    fn lean(&self, px: [f32; 3]) -> f32 {
        let (screen, other) = if self.green { (px[1], px[2]) } else { (px[2], px[1]) };
        screen - self.red_weight * px[0] - self.other_weight * other
    }

    /// The keyed colour and the matte of plate pixel `fg` against screen
    /// pixel `c`.
    #[must_use]
    pub fn key(&self, fg: [f32; 3], c: [f32; 3]) -> ([f32; 3], f32) {
        let ds = self.lean(c);
        let a = if ds > TINY { 1.0 - self.lean(fg) / ds } else { 1.0 };
        let keep = 1.0 - a.min(1.0);
        let sub: [f32; 3] = std::array::from_fn(|i| (fg[i] - c[i] * keep).max(0.0));
        let luma = LUMA[0] * sub[0] + LUMA[1] * sub[1] + LUMA[2] * sub[2];
        let initial = a.max(luma).clamp(0.0, 1.0);
        let matte = clip(initial, self.clip_black, self.clip_white);
        // Clipping changes coverage. Preserve the unassociated colour of
        // surviving detail instead of leaking additive RGB into a cleared key.
        let rgb = if !self.subtract {
            fg.map(|v| v * matte)
        } else if initial <= 0.0 || matte <= 0.0 {
            [0.0; 3]
        } else if initial == matte {
            sub
        } else {
            sub.map(|v| v * (matte / initial))
        };
        (rgb, matte)
    }
}

/// The matte stretched so `black` and below give 0 and `white` and above 1;
/// with `white` at or below `black`, a hard step at `black`.
#[must_use]
pub fn clip(m: f32, black: f32, white: f32) -> f32 {
    if white > black {
        ((m - black) / (white - black)).clamp(0.0, 1.0)
    } else if m >= black {
        1.0
    } else {
        0.0
    }
}

#[derive(Debug, Default)]
pub struct Keyer;

impl Op for Keyer {
    fn narrows(&self) -> bool {
        true
    }

    /// The key is made from the plate's `rgba`, and the clean plate's.
    fn input_layers(&self, _: &Ctx<'_>, layers: &LayerSet, input: usize, _: &ImageInfo) -> LayerSet {
        let mut l = if input == 0 { layers.clone() } else { LayerSet::new() };
        l.insert("rgba".to_owned());
        l
    }

    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let input = inputs[0].ok_or_else(|| ctx.error("needs its in input connected"))?;
        let mut info = input.clone();
        if ctx.output == "matte" {
            info.layers = vec![LayerInfo::rgba()];
        } else {
            info.layers.retain(|l| l.name != "rgba");
            info.layers.insert(0, LayerInfo::rgba());
        }
        Ok(info)
    }

    fn render(&self, ctx: &Ctx<'_>, _: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let p = KeyerParams::from_ctx(ctx)?;
        let input = inputs[0].as_ref().ok_or_else(|| ctx.error("needs its in input connected"))?;
        let plate = input.plane("rgba", tile);
        let clean = inputs.get(1).and_then(Option::as_ref).map(|c| c.plane("rgba", tile));
        let mut plane = Plane::zero();
        for (i, px) in plane.px.iter_mut().enumerate() {
            let fg = [plate.px[i][0], plate.px[i][1], plate.px[i][2]];
            let c = clean.as_ref().map_or(p.screen_colour, |c| [c.px[i][0], c.px[i][1], c.px[i][2]]);
            let (rgb, matte) = p.key(fg, c);
            *px = if ctx.output == "matte" { [matte; 4] } else { [rgb[0], rgb[1], rgb[2], matte] };
        }
        let mut out = Tile::default();
        out.layers.insert("rgba".to_owned(), Arc::new(plane));
        if ctx.output != "matte" {
            // The plate's other layers pass through.
            for l in input.info.layers.iter().filter(|l| l.name != "rgba") {
                out.layers.insert(l.name.clone(), input.plane(&l.name, tile));
            }
        }
        Ok(out)
    }
}
