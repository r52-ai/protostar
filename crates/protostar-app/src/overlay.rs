// SPDX-License-Identifier: MIT OR Apache-2.0
//! What the viewer's overlays share (ui-design.md, Viewer): where the image
//! sits on screen, and how a handle is picked and labelled. The overlays
//! are [`crate::roto`] and [`crate::handles`].

use egui::{Color32, Pos2, Rect, pos2, vec2};
use protostar_gpu::Viewport;

use crate::theme::{self, token};

/// A point in format pixels, x right and y down.
pub type P = [f64; 2];

/// Screen distance at which a handle is picked, in points.
pub const PICK: f32 = 9.0;

#[must_use]
pub fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1]]
}

#[must_use]
pub fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}

/// Format pixels to and from the screen's points.
#[derive(Clone, Copy, Debug)]
pub struct View {
    /// The image's area, in points.
    pub rect: Rect,
    pub ppp: f32,
    pub vp: Viewport,
}

impl View {
    #[must_use]
    pub fn to_image(&self, p: Pos2) -> P {
        let at = |p: f32, min: f32, size: u32, c: f32| {
            f64::from(c + ((p - min) * self.ppp - size as f32 / 2.0) / self.vp.zoom)
        };
        [
            at(p.x, self.rect.min.x, self.vp.width, self.vp.centre[0]),
            at(p.y, self.rect.min.y, self.vp.height, self.vp.centre[1]),
        ]
    }

    #[must_use]
    pub fn to_screen(&self, [x, y]: P) -> Pos2 {
        let at =
            |v: f64, min: f32, size: u32, c: f32| min + ((v as f32 - c) * self.vp.zoom + size as f32 / 2.0) / self.ppp;
        pos2(
            at(x, self.rect.min.x, self.vp.width, self.vp.centre[0]),
            at(y, self.rect.min.y, self.vp.height, self.vp.centre[1]),
        )
    }
}

/// A value beside the pointer, while a handle is dragged.
pub fn readout(painter: &egui::Painter, at: Pos2, text: String) {
    let galley = painter.layout_no_wrap(text, theme::mono(), token::TEXT);
    let at = at + vec2(16.0, 14.0);
    let back = Rect::from_min_size(at, galley.size()).expand2(vec2(6.0, 3.0));
    painter.rect_filled(back, 4.0, Color32::from_black_alpha(200));
    painter.galley(at, galley, token::TEXT);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_the_screen_and_back() {
        let v = View {
            rect: Rect::from_min_size(pos2(40.0, 10.0), vec2(400.0, 300.0)),
            ppp: 2.0,
            vp: Viewport { width: 800, height: 600, zoom: 1.5, centre: [480.0, 270.0] },
        };
        assert_eq!(v.to_screen([480.0, 270.0]), v.rect.center());
        let p = v.to_image(v.to_screen([12.0, 500.0]));
        assert!((p[0] - 12.0).abs() < 1e-3 && (p[1] - 500.0).abs() < 1e-3, "{p:?}");
    }
}
