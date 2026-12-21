// SPDX-License-Identifier: MIT OR Apache-2.0
//! Proxy scales (ADR 0044): a render at ½ or ¼ of full resolution, every
//! node working on fewer pixels.
//!
//! At a proxy scale the comp's format, every parameter in pixels
//! (`unit = "px"` in its manifest) and Roto's shapes are scaled down
//! before a node sees them, so most nodes need nothing of their own. A
//! source that reads pixels, such as Read, averages each 2 × 2 or 4 × 4
//! block of full-resolution pixels into one. Regions, tiles and windows
//! are then in proxy pixels.

use std::collections::BTreeMap;

use protostar_graph::comp::Format;
use protostar_graph::manifest::{Manifest, ParamType};
use protostar_graph::{Plain, shape};

use crate::geom::Rect;
use crate::{EngineError, Result};

/// How much smaller than full resolution a render is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Proxy {
    #[default]
    Full,
    Half,
    Quarter,
}

impl Proxy {
    /// Full-resolution pixels across one proxy pixel: 1, 2 or 4.
    #[must_use]
    pub fn factor(self) -> i32 {
        match self {
            Proxy::Full => 1,
            Proxy::Half => 2,
            Proxy::Quarter => 4,
        }
    }

    /// A length in full-resolution pixels, in proxy pixels.
    #[must_use]
    pub fn length(self, px: f64) -> f64 {
        px / f64::from(self.factor())
    }

    /// A format at this scale: its size divided, rounded up.
    #[must_use]
    pub fn format(self, f: Format) -> Format {
        let k = self.factor() as u32;
        Format { width: f.width.div_ceil(k).max(1), height: f.height.div_ceil(k).max(1), aspect: f.aspect }
    }

    /// A full-resolution rectangle at this scale: every proxy pixel any of
    /// its pixels falls in.
    #[must_use]
    pub fn rect(self, r: Rect) -> Rect {
        if r.is_empty() {
            return Rect::EMPTY;
        }
        let k = self.factor();
        Rect { x0: r.x0.div_euclid(k), y0: r.y0.div_euclid(k), x1: -(-r.x1).div_euclid(k), y1: -(-r.y1).div_euclid(k) }
    }

    /// Scales a node's parameters, as [`params_at`](crate::params_at) gives
    /// them, to this scale: those in pixels, and shapes.
    ///
    /// # Errors
    /// When a `shapes` value isn't a list of shapes.
    pub fn params(self, manifest: &Manifest, params: &mut BTreeMap<String, Plain>) -> Result<()> {
        if self == Proxy::Full {
            return Ok(());
        }
        let k = 1.0 / f64::from(self.factor());
        for (name, spec) in &manifest.params {
            let Some(v) = params.get_mut(name) else { continue };
            if spec.ty == ParamType::Shapes {
                let shapes = shape::shapes_at(v).map_err(|e| EngineError::new(format!("{name} {e}")))?;
                *v = Plain::List(shapes.iter().map(|s| s.scaled(k).to_plain()).collect());
            } else if spec.unit.as_deref() == Some("px") {
                scale(v, k);
            }
        }
        Ok(())
    }
}

/// A number, or a list of them, times `k`; whole numbers stay whole, and a
/// positive one stays at least 1.
fn scale(v: &mut Plain, k: f64) {
    match v {
        Plain::Float(f) => *f *= k,
        Plain::Int(i) => {
            let s = (*i as f64 * k).round() as i64;
            *i = if *i > 0 { s.max(1) } else { s };
        }
        Plain::List(items) => items.iter_mut().for_each(|i| scale(i, k)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rects_cover_every_pixel() {
        let q = Proxy::Quarter;
        assert_eq!(q.rect(Rect::new(0, 0, 3840, 2160)), Rect::new(0, 0, 960, 540));
        assert_eq!(q.rect(Rect::new(-5, 3, 9, 4)), Rect::new(-2, 0, 3, 1));
        assert_eq!(Proxy::Half.format(Format { width: 1921, height: 1080, aspect: 1.0 }).width, 961);
        assert_eq!(Proxy::Full.rect(Rect::new(-5, 3, 9, 4)), Rect::new(-5, 3, 9, 4));
    }

    #[test]
    fn numbers_scale_and_whole_ones_stay_whole() {
        let mut v = Plain::List(vec![Plain::Float(100.0), Plain::Int(3), Plain::Int(1), Plain::Int(-6)]);
        scale(&mut v, 0.25);
        assert_eq!(v, Plain::List(vec![Plain::Float(25.0), Plain::Int(1), Plain::Int(1), Plain::Int(-2)]));
    }
}
