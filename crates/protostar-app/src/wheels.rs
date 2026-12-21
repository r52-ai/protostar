// SPDX-License-Identifier: MIT OR Apache-2.0
//! Colour wheels (ui-design.md, Properties; ADR 0064): a colour parameter's
//! red, green and blue as a point on a disc and a level.
//!
//! The level is the mean of the three. The middle of the disc is neutral,
//! where the three are equal; away from it, towards a colour, that colour
//! rises and its opposite falls, and the mean stays. A parameter that starts
//! at 0, as Lift does, moves by adding; one that starts at 1, as Gain does,
//! in proportion to its level, so a value far above 1 keeps its size. The
//! disc never limits a value: one past its edge is drawn on the edge and
//! stays as it is until it is dragged.

use std::f64::consts::TAU;

use egui::{Color32, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2, vec2};

use crate::theme::token;

/// Where red, green and blue are, in turns, anticlockwise from the right:
/// red at the top, then yellow and green clockwise.
const AT: [f64; 3] = [0.25, 0.25 - 1.0 / 3.0, 0.25 - 2.0 / 3.0];

/// How a parameter moves on its wheel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Moves {
    /// By adding: its neutral is 0.
    Adds,
    /// In proportion to its level: its neutral is 1.
    Scales,
}

impl Moves {
    /// By the parameter's default.
    #[must_use]
    pub fn of(default: &[f64]) -> Self {
        if default.iter().take(3).all(|v| *v == 0.0) { Moves::Adds } else { Moves::Scales }
    }

    /// How far a value goes from the level at the disc's edge.
    fn reach(self, level: f64) -> f64 {
        match self {
            Moves::Adds => 0.2,
            // At a level near 0 there is nothing to be in proportion to.
            Moves::Scales => 0.5 * level.abs().max(0.05),
        }
    }
}

/// The mean of red, green and blue.
#[must_use]
pub fn level(rgb: [f64; 3]) -> f64 {
    rgb.iter().sum::<f64>() / 3.0
}

/// Where `rgb` is on the disc: 0, 0 in the middle, 1 from it at the edge,
/// and y up. It may be past the edge.
#[must_use]
pub fn point(rgb: [f64; 3], moves: Moves) -> [f64; 2] {
    let m = level(rgb);
    let reach = moves.reach(m);
    let mut p = [0.0; 2];
    for (v, at) in rgb.iter().zip(AT) {
        let d = (v - m) / reach * 2.0 / 3.0;
        p[0] += d * (at * TAU).cos();
        p[1] += d * (at * TAU).sin();
    }
    p
}

/// The colour at `p` on the disc with this level.
#[must_use]
pub fn colour(p: [f64; 2], level: f64, moves: Moves) -> [f64; 3] {
    let reach = moves.reach(level);
    AT.map(|at| tidy(level + reach * (p[0] * (at * TAU).cos() + p[1] * (at * TAU).sin())))
}

/// `rgb` taken to another level, its colour kept.
#[must_use]
pub fn with_level(rgb: [f64; 3], to: f64, moves: Moves) -> [f64; 3] {
    let m = level(rgb);
    match moves {
        Moves::Scales if m.abs() > 1e-6 => rgb.map(|v| tidy(v * to / m)),
        Moves::Scales => [tidy(to); 3],
        Moves::Adds => rgb.map(|v| tidy(v + to - m)),
    }
}

fn tidy(v: f64) -> f64 {
    (v * 1e5).round() / 1e5
}

/// What was done on a wheel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Turned {
    Dragged([f64; 3]),
    /// Double-clicked: neutral, at the level it had.
    Neutral([f64; 3]),
}

/// Draws a wheel `size` points across, named `name`. Without `live`, as for
/// a value an expression gives, it only shows.
pub fn wheel(
    ui: &mut Ui,
    name: &str,
    rgb: [f64; 3],
    moves: Moves,
    size: f32,
    live: bool,
) -> (Option<Turned>, Response) {
    let sense = if live { Sense::click_and_drag() } else { Sense::hover() };
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(size), sense);
    r.widget_info(|| egui::WidgetInfo::slider(live, level(rgb), name));
    let radius = size / 2.0 - 1.0;
    // The ring takes a little of it: the disc inside is where the point goes.
    let inner = radius - (size * 0.06).clamp(4.0, 8.0);
    let now = point(rgb, moves);
    let mut out = None;

    let memory = r.id.with("from");
    if r.drag_started() {
        // From the edge, if it is past it: the pointer is there.
        ui.data_mut(|d| d.insert_temp(memory, within(now)));
    }
    if r.dragged() {
        let from = ui.data(|d| d.get_temp::<[f64; 2]>(memory)).unwrap_or(within(now));
        let slow = if ui.input(|i| i.modifiers.shift) { 0.1 } else { 1.0 };
        let d = r.drag_delta();
        if d != Vec2::ZERO {
            let by = [f64::from(d.x / inner) * slow, f64::from(-d.y / inner) * slow];
            let to = within([from[0] + by[0], from[1] + by[1]]);
            ui.data_mut(|m| m.insert_temp(memory, to));
            out = Some(Turned::Dragged(colour(to, level(rgb), moves)));
        }
    } else if r.double_clicked() {
        out = Some(Turned::Neutral([tidy(level(rgb)); 3]));
    }
    if ui.is_rect_visible(rect) {
        draw(ui, rect, radius, inner, now, live, r.hovered() || r.dragged() || r.has_focus());
    }
    (out, r)
}

fn within(p: [f64; 2]) -> [f64; 2] {
    let l = p[0].hypot(p[1]);
    if l > 1.0 { [p[0] / l, p[1] / l] } else { p }
}

/// The screen colour at `turn` round the ring.
fn hue(turn: f64, dim: f64) -> Color32 {
    let c = AT.map(|at| ((0.56 + 0.34 * ((turn - at) * TAU).cos()) * 255.0 * dim) as u8);
    Color32::from_rgb(c[0], c[1], c[2])
}

fn draw(ui: &Ui, rect: Rect, radius: f32, inner: f32, now: [f64; 2], live: bool, hot: bool) {
    const N: u32 = 72;
    let p = ui.painter();
    let c = rect.center();
    let on = |turn: f64, r: f32| -> Pos2 {
        let (s, k) = (turn * TAU).sin_cos();
        c + vec2(k as f32, -s as f32) * r
    };
    let dim = if live { 1.0 } else { 0.45 };
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(c, Color32::from_gray(0x2E));
    for i in 0..=N {
        let t = f64::from(i) / f64::from(N);
        let k = 1 + i * 3;
        mesh.colored_vertex(on(t, inner), hue(t, 0.42 * dim));
        mesh.colored_vertex(on(t, inner + 1.0), hue(t, dim));
        mesh.colored_vertex(on(t, radius), hue(t, dim));
        if i > 0 {
            mesh.add_triangle(0, k - 3, k);
            mesh.add_triangle(k - 2, k - 1, k + 1);
            mesh.add_triangle(k - 1, k + 2, k + 1);
        }
    }
    p.add(mesh);
    let line = Stroke::new(1.0, Color32::from_white_alpha(38));
    p.line_segment([c - vec2(inner, 0.0), c + vec2(inner, 0.0)], line);
    p.line_segment([c - vec2(0.0, inner), c + vec2(0.0, inner)], line);
    p.circle_stroke(c, inner / 2.0, line);
    if hot && live {
        p.circle_stroke(c, radius + 0.5, Stroke::new(1.5, token::TEXT));
    }
    let past = now[0].hypot(now[1]) > 1.0;
    let at = within(now);
    let at = c + vec2(at[0] as f32, -at[1] as f32) * inner;
    let ink = if live { Color32::WHITE } else { token::MUTED };
    p.circle_stroke(at, 4.5, Stroke::new(3.5, Color32::from_black_alpha(170)));
    if past {
        // Off the disc: a square on its edge, so it isn't told as the edge.
        let r = Rect::from_center_size(at, Vec2::splat(8.0));
        p.add(Shape::rect_stroke(r, 1.0, Stroke::new(2.0, ink), egui::StrokeKind::Middle));
    } else {
        p.circle_stroke(at, 4.5, Stroke::new(2.0, ink));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f64; 3], b: [f64; 3]) {
        assert!(a.iter().zip(b).all(|(x, y)| (x - y).abs() < 2e-4), "{a:?} {b:?}");
    }

    #[test]
    fn equal_values_are_the_middle() {
        for (v, m) in [(0.0, Moves::Adds), (1.0, Moves::Scales), (0.0, Moves::Scales), (40.0, Moves::Scales)] {
            let p = point([v; 3], m);
            assert!(p[0].abs() < 1e-9 && p[1].abs() < 1e-9, "{v}: {p:?}");
            assert_eq!(colour([0.0, 0.0], v, m), [v; 3]);
        }
    }

    #[test]
    fn a_value_reads_back_as_itself_also_past_the_edge() {
        for rgb in [[1.28, 1.0, 0.9], [12.0, 0.5, 0.1], [-0.3, 0.2, 0.05], [0.0, 0.0, 0.9]] {
            for m in [Moves::Adds, Moves::Scales] {
                close(colour(point(rgb, m), level(rgb), m), rgb);
            }
        }
    }

    #[test]
    fn towards_red_raises_red_and_keeps_the_level() {
        let c = colour([0.0, 0.5], 8.0, Moves::Scales);
        assert!(c[0] > 8.0 && c[1] < 8.0 && (c[1] - c[2]).abs() < 1e-4, "{c:?}");
        assert!((level(c) - 8.0).abs() < 1e-4, "an HDR level stays");
    }

    #[test]
    fn the_level_keeps_the_colour() {
        close(with_level([2.0, 1.0, 1.0], 8.0 / 3.0, Moves::Scales), [4.0, 2.0, 2.0]);
        close(with_level([0.1, 0.0, -0.1], 0.2, Moves::Adds), [0.3, 0.2, 0.1]);
        close(with_level([0.0; 3], 0.5, Moves::Scales), [0.5; 3]);
        assert_eq!(Moves::of(&[0.0, 0.0, 0.0, 0.0]), Moves::Adds);
        assert_eq!(Moves::of(&[1.0, 1.0, 1.0, 1.0]), Moves::Scales);
    }
}
