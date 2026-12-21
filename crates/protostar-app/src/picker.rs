// SPDX-License-Identifier: MIT OR Apache-2.0
//! The colour picker (ui-design.md, Properties; r52 ADR 0032): a popup
//! under a colour row's swatch, with hue, saturation and lightness in
//! OkHSL, and intensity in stops for values above 1. Values stay
//! scene-linear in the comp's working space; the picker works on the same
//! colour in linear sRGB.

use std::sync::Arc;

use egui::{Color32, Rect, Sense, Stroke, Ui, pos2, vec2};
use protostar_color::Transform;

use crate::okhsl::{linear_from_okhsl, okhsl_from_linear};
use crate::theme::token;

/// The working space to linear sRGB, and back.
#[derive(Clone)]
pub struct ScreenColour {
    pub to: Arc<Transform>,
    pub from: Arc<Transform>,
}

impl std::fmt::Debug for ScreenColour {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScreenColour").finish_non_exhaustive()
    }
}

fn through(t: &Transform, c: [f64; 3]) -> [f64; 3] {
    let mut p = [c[0] as f32, c[1] as f32, c[2] as f32, 1.0];
    t.apply_rgba(&mut p);
    [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])]
}

/// What the picker did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Picked {
    /// Dragging in it gave this colour, in the working space.
    Dragged([f64; 3]),
    /// The probe's reading, taken as the colour.
    Probe([f64; 3]),
}

fn encode(v: f64) -> f64 {
    if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// Linear sRGB as a screen colour, clipped.
fn screen_colour(c: [f64; 3]) -> Color32 {
    let b = |v: f64| (encode(v.clamp(0.0, 1.0)) * 255.0).round() as u8;
    Color32::from_rgb(b(c[0]), b(c[1]), b(c[2]))
}

/// A colour as one the screen can show and stops above it.
fn split_intensity(c: [f64; 3]) -> ([f64; 3], f64) {
    let top = c[0].max(c[1]).max(c[2]);
    if top > 1.0 { (c.map(|v| v / top), top.log2()) } else { (c, 0.0) }
}

/// Draws `rgb`'s swatch, `size` points, and the picker under it when open.
pub fn swatch(
    ui: &mut Ui,
    key: &str,
    label: &str,
    rgb: [f64; 3],
    size: egui::Vec2,
    screen: Option<&ScreenColour>,
    probe: Option<[f64; 3]>,
) -> Option<Picked> {
    let on_screen = screen.map_or(rgb, |s| through(&s.to, rgb));
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    ui.painter().rect(r, 3.0, screen_colour(on_screen), Stroke::new(1.0, token::LINE), egui::StrokeKind::Inside);
    let resp = resp.on_hover_text("Pick a colour").accessible_name(format!("{label} swatch"));
    let screen = screen?;
    let memory = ui.scope_id().with(("picker", key));
    egui::Popup::from_toggle_button_response(&resp)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .width(260.0)
        .show(|ui| {
            ui.reset_style();
            contents(ui, memory, on_screen, screen, probe)
        })
        .and_then(|r| r.inner)
}

fn contents(
    ui: &mut Ui,
    memory: egui::Id,
    on_screen: [f64; 3],
    screen: &ScreenColour,
    probe: Option<[f64; 3]>,
) -> Option<Picked> {
    let (base, mut stops) = split_intensity(on_screen.map(|v| v.max(0.0)));
    let fresh = okhsl_from_linear(base.map(|v| v.clamp(0.0, 1.0)));
    // The last pick while it is still the colour, so a grey keeps its hue.
    let close = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 2e-3);
    let mut hsl = match ui.data(|d| d.get_temp::<[f64; 3]>(memory)) {
        Some(k) if close(linear_from_okhsl(k), base) => k,
        Some(k) if fresh[1] < 1e-4 => [k[0], fresh[1], fresh[2]],
        _ => fresh,
    };
    let mut changed = plane(ui, &mut hsl);
    changed |= hue_bar(ui, &mut hsl);
    ui.horizontal(|ui| {
        let l = ui.label("Intensity");
        ui.spacing_mut().slider_width = 110.0;
        let s = egui::Slider::new(&mut stops, 0.0..=6.0).suffix(" stops").fixed_decimals(1);
        changed |= ui.add(s).labelled_by(l.id).changed();
    });
    let tip = "The viewer's last reading: hover for a pixel, or Ctrl+drag a box for its mean. A click in the picture lets the box go.";
    if let Some(p) = probe
        && ui.button("Use the probe's colour").on_hover_text(tip).clicked()
    {
        return Some(Picked::Probe(p));
    }
    changed.then(|| {
        ui.data_mut(|d| d.insert_temp(memory, hsl));
        let c = linear_from_okhsl(hsl).map(|v| v.max(0.0) * stops.exp2());
        Picked::Dragged(through(&screen.from, c).map(|x| (x * 1e5).round() / 1e5))
    })
}

const WIDTH: f32 = 244.0;

/// Saturation across and lightness up, at the colour's hue.
fn plane(ui: &mut Ui, hsl: &mut [f64; 3]) -> bool {
    const N: u32 = 24;
    let (r, resp) = ui.allocate_exact_size(vec2(WIDTH, 150.0), Sense::click_and_drag());
    let mut mesh = egui::Mesh::default();
    for y in 0..=N {
        for x in 0..=N {
            let (s, l) = (f64::from(x) / f64::from(N), 1.0 - f64::from(y) / f64::from(N));
            let p = pos2(r.min.x + r.width() * s as f32, r.min.y + r.height() * (1.0 - l) as f32);
            mesh.colored_vertex(p, screen_colour(linear_from_okhsl([hsl[0], s, l])));
        }
    }
    let at = |x: u32, y: u32| y * (N + 1) + x;
    for y in 0..N {
        for x in 0..N {
            mesh.add_triangle(at(x, y), at(x + 1, y), at(x, y + 1));
            mesh.add_triangle(at(x + 1, y), at(x + 1, y + 1), at(x, y + 1));
        }
    }
    ui.painter().add(mesh);
    let resp = resp.accessible_name("Saturation and lightness");
    let mut changed = false;
    if (resp.dragged() || resp.clicked())
        && let Some(p) = resp.interact_pointer_pos()
    {
        hsl[1] = f64::from(((p.x - r.min.x) / r.width()).clamp(0.0, 1.0));
        hsl[2] = f64::from(1.0 - ((p.y - r.min.y) / r.height()).clamp(0.0, 1.0));
        changed = true;
    }
    let c = pos2(r.min.x + r.width() * hsl[1] as f32, r.max.y - r.height() * hsl[2] as f32);
    ui.painter().circle_stroke(c, 5.0, Stroke::new(3.0, Color32::BLACK));
    ui.painter().circle_stroke(c, 5.0, Stroke::new(1.5, Color32::WHITE));
    changed
}

fn hue_bar(ui: &mut Ui, hsl: &mut [f64; 3]) -> bool {
    const N: u32 = 36;
    let (r, resp) = ui.allocate_exact_size(vec2(WIDTH, 16.0), Sense::click_and_drag());
    let mut mesh = egui::Mesh::default();
    for i in 0..=N {
        let h = f64::from(i) / f64::from(N);
        let c = screen_colour(linear_from_okhsl([h, 0.95, 0.65]));
        let x = r.min.x + r.width() * h as f32;
        mesh.colored_vertex(pos2(x, r.min.y), c);
        mesh.colored_vertex(pos2(x, r.max.y), c);
        if i > 0 {
            let k = i * 2;
            mesh.add_triangle(k - 2, k, k - 1);
            mesh.add_triangle(k, k + 1, k - 1);
        }
    }
    ui.painter().add(mesh);
    let resp = resp.accessible_name("Hue");
    let mut changed = false;
    if (resp.dragged() || resp.clicked())
        && let Some(p) = resp.interact_pointer_pos()
    {
        hsl[0] = f64::from(((p.x - r.min.x) / r.width()).clamp(0.0, 1.0));
        changed = true;
    }
    let x = r.min.x + r.width() * hsl[0] as f32;
    let mark = Rect::from_center_size(pos2(x, r.center().y), vec2(4.0, r.height()));
    ui.painter().rect(mark, 1.0, Color32::WHITE, Stroke::new(1.0, Color32::BLACK), egui::StrokeKind::Outside);
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bright_colour_is_a_screen_colour_and_stops() {
        assert_eq!(split_intensity([4.0, 2.0, 0.0]), ([1.0, 0.5, 0.0], 2.0));
        assert_eq!(split_intensity([0.5, 0.2, 0.1]).1, 0.0);
    }
}
