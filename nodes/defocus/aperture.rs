// SPDX-License-Identifier: MIT OR Apache-2.0
//! One aperture model for the CPU, GPU and inspector. The long radius
//! stays fixed when the aspect changes, so the existing ROI still covers it.
use super::DefocusParams;
use protostar_engine::{Ctx, Result};
use std::f32::consts::PI;

#[derive(Clone, Copy, Debug)]
pub struct Aperture {
    blades: u32,
    roundness: f32,
    angle: f32,
    aspect: f32,
}

impl Aperture {
    /// Zero blades makes a circle. Angles run clockwise from the top.
    #[must_use]
    pub fn new(blades: u32, roundness: f32, degrees: f32, aspect: f32) -> Self {
        Self {
            blades: if blades == 0 { 0 } else { blades.clamp(3, 12) },
            roundness: roundness.clamp(0., 1.),
            angle: degrees.rem_euclid(360.).to_radians(),
            aspect: aspect.clamp(0.25, 4.),
        }
    }

    /// # Errors
    /// The aperture controls could not be read.
    pub fn from_ctx(ctx: &Ctx<'_>) -> Result<Self> {
        let blades = if ctx.str("aperture")? == "blades" { ctx.f32("blades")? as u32 } else { 0 };
        Ok(Self::new(blades, ctx.f32("roundness")?, ctx.f32("rotation")?, ctx.f32("aspect")?))
    }

    /// Distance in aperture radii. The nearest blade normal gives a
    /// polygon's supporting line. Blend its gauge with the circular gauge.
    #[must_use]
    pub fn distance(self, x: f32, y: f32) -> f32 {
        let x = x / self.aspect.min(1.);
        let y = y * self.aspect.max(1.);
        let length = (x * x + y * y).sqrt();
        if length == 0. || self.blades == 0 || self.roundness == 1. {
            return length;
        }
        let half = PI / self.blades as f32;
        let to_normal = (x.atan2(-y) - self.angle).rem_euclid(half * 2.) - half;
        let polygon = (to_normal.cos() / half.cos()).max(1.);
        length * (1. + (polygon - 1.) * (1. - self.roundness))
    }

    /// The polar boundary used by the Properties thumbnail.
    #[must_use]
    pub fn outline(self, angle: f32) -> [f32; 2] {
        let (y, x) = angle.sin_cos();
        let d = self.distance(x, y);
        [x / d, y / d]
    }

    /// Unit area for normalising the depth weights. Rotation preserves area
    /// and the aspect contributes a constant determinant. Integrate one blade.
    fn area(self) -> f32 {
        let squeeze = self.aspect.min(1. / self.aspect);
        if self.blades == 0 || self.roundness == 1. {
            return PI * squeeze;
        }
        let half = PI / self.blades as f32;
        let mut area = 0.;
        for i in 0..128 {
            let phi = (i as f32 + 0.5) * half / 128.;
            let ratio = 1. + (phi.cos() / half.cos() - 1.) * (1. - self.roundness);
            area += 1. / (ratio * ratio);
        }
        PI * squeeze * (area / 128.)
    }

    /// Precompute the gather offsets and weights. A highlight at q is
    /// seen at p, so evaluate the outline at p−q, including for odd irises.
    pub(crate) fn kernel(self, p: DefocusParams) -> Kernel {
        let area = self.area();
        let reach = p.reach();
        let radius = if p.by_depth { p.maximum } else { p.size };
        let mut taps = Vec::new();
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let d = self.distance(-dx as f32, -dy as f32);
                if d < radius + 0.5 {
                    taps.push(Tap { dx, dy, d, weight: weight_with_area(area, radius, d) });
                }
            }
        }
        Kernel { area, taps }
    }
}

pub(super) fn weight_with_area(area: f32, radius: f32, distance: f32) -> f32 {
    (radius - distance + 0.5).clamp(0., 1.) / (radius + 0.5).max(area * (radius * radius + 1. / 12.))
}

#[derive(Debug)]
pub(crate) struct Tap {
    pub dx: i32,
    pub dy: i32,
    pub d: f32,
    pub weight: f32,
}
#[derive(Debug)]
pub(crate) struct Kernel {
    pub area: f32,
    pub taps: Vec<Tap>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_and_area_follow_the_kernel() {
        let p = Aperture::new(6, 0., 23., 0.5);
        let hex = 3. * 3.0_f32.sqrt() / 2.;
        assert!((p.area() - hex * 0.5).abs() < 0.0001);
        for i in 0..180 {
            let [x, y] = p.outline(i as f32 * std::f32::consts::TAU / 180.);
            assert!((p.distance(x, y) - 1.).abs() < 0.00001);
            assert!(x.abs() <= 0.501 && y.abs() <= 1.001);
        }
    }
}
