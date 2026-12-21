// SPDX-License-Identifier: MIT OR Apache-2.0
//! The app's small pictures (ui-design.md, Look; ADR 0052): one for each
//! kind of node, drawn as strokes so they stay sharp at any zoom, and the
//! colour each kind wears.

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};

/// What a node is for, as its icon and colour say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Footage,
    Output,
    Colour,
    Combine,
    Matte,
    Channels,
    Blur,
    Move,
    Make,
    Time,
    Group,
}

impl Kind {
    /// The kind of a node type, by its id and the manifest's category.
    #[must_use]
    pub fn of(id: &str, category: &str) -> Self {
        match (id, category) {
            ("protostar.write" | "protostar.output", _) => Kind::Output,
            ("protostar.read" | "protostar.input", _) | (_, "input-output") => Kind::Footage,
            (_, "colour") => Kind::Colour,
            (_, "composite") => Kind::Combine,
            (_, "matte") => Kind::Matte,
            (_, "channels") => Kind::Channels,
            (_, "filter") => Kind::Blur,
            (_, "spatial" | "transform") => Kind::Move,
            (_, "generate") => Kind::Make,
            (_, "time") => Kind::Time,
            _ => Kind::Group,
        }
    }

    /// Pale, as every one is seen beside pictures; only icons and a
    /// timeline's bars wear it.
    #[must_use]
    pub fn colour(self) -> Color32 {
        let (r, g, b) = match self {
            Kind::Footage => (0x9D, 0xB7, 0xD9),
            Kind::Output => (0xD8, 0xD6, 0xD0),
            Kind::Colour => (0xE7, 0x9A, 0x7C),
            Kind::Combine => (0xB9, 0xA5, 0xEC),
            Kind::Matte | Kind::Channels => (0xD9, 0xA6, 0xC8),
            Kind::Blur | Kind::Move | Kind::Make | Kind::Time => (0x7F, 0xCF, 0xC0),
            Kind::Group => (0xC4, 0xC2, 0xBC),
        };
        Color32::from_rgb(r, g, b)
    }

    /// Draws the icon in `r`, a square.
    pub fn draw(self, p: &Painter, r: Rect, colour: Color32) {
        let u = r.width() / 16.0;
        let at = |x: f32, y: f32| -> Pos2 { r.min + vec2(x, y) * u };
        let line = Stroke::new((1.5 * u).max(1.0), colour);
        let path = |pts: &[(f32, f32)]| Shape::line(pts.iter().map(|(x, y)| at(*x, *y)).collect(), line);
        let closed = |pts: &[(f32, f32)]| Shape::closed_line(pts.iter().map(|(x, y)| at(*x, *y)).collect(), line);
        let ring = |x: f32, y: f32, s: f32| Shape::circle_stroke(at(x, y), s * u, line);
        let dot = |x: f32, y: f32, s: f32| Shape::circle_filled(at(x, y), s * u, colour);
        let bar = |x: f32, y: f32, w: f32, h: f32| {
            Shape::rect_filled(Rect::from_min_size(at(x, y), Vec2::new(w, h) * u), u, colour)
        };
        match self {
            Kind::Footage => {
                p.add(closed(&[(2.0, 3.5), (14.0, 3.5), (14.0, 12.5), (2.0, 12.5)]));
                p.extend([path(&[(5.0, 3.5), (5.0, 12.5)]), path(&[(11.0, 3.5), (11.0, 12.5)])]);
            }
            Kind::Output => {
                p.extend([path(&[(8.0, 2.0), (8.0, 10.0)]), path(&[(4.8, 7.0), (8.0, 10.2), (11.2, 7.0)])]);
                p.add(path(&[(2.5, 10.5), (2.5, 13.5), (13.5, 13.5), (13.5, 10.5)]));
            }
            Kind::Colour => {
                p.add(ring(8.0, 8.0, 5.8));
                // The right half, filled.
                let half = (0..=12).map(|i| {
                    let a = std::f32::consts::PI * (i as f32 / 12.0 - 0.5);
                    pos2(at(8.0, 8.0).x + 5.8 * u * a.cos(), at(8.0, 8.0).y + 5.8 * u * a.sin())
                });
                p.add(Shape::convex_polygon(half.collect(), colour, Stroke::NONE));
            }
            Kind::Combine => {
                p.extend([ring(5.8, 8.0, 4.2), ring(10.2, 8.0, 4.2)]);
            }
            Kind::Matte => {
                p.add(closed(&[(2.0, 2.5), (14.0, 2.5), (14.0, 13.5), (2.0, 13.5)]));
                p.add(dot(8.0, 8.0, 3.2));
            }
            Kind::Channels => {
                p.extend([bar(2.5, 7.0, 2.6, 6.5), bar(6.7, 2.5, 2.6, 11.0), bar(10.9, 5.0, 2.6, 8.5)]);
            }
            Kind::Blur => {
                p.add(dot(8.0, 8.0, 2.2));
                for i in 0..8 {
                    let a = std::f32::consts::TAU * i as f32 / 8.0;
                    p.add(dot(8.0 + 5.4 * a.cos(), 8.0 + 5.4 * a.sin(), 0.9));
                }
            }
            Kind::Move => {
                p.extend([path(&[(8.0, 1.8), (8.0, 14.2)]), path(&[(1.8, 8.0), (14.2, 8.0)])]);
                for (a, b, c) in [
                    ((6.0, 3.8), (8.0, 1.8), (10.0, 3.8)),
                    ((6.0, 12.2), (8.0, 14.2), (10.0, 12.2)),
                    ((3.8, 6.0), (1.8, 8.0), (3.8, 10.0)),
                    ((12.2, 6.0), (14.2, 8.0), (12.2, 10.0)),
                ] {
                    p.add(path(&[a, b, c]));
                }
            }
            Kind::Make => {
                let star =
                    [(8.0, 1.8), (9.5, 6.5), (14.2, 8.0), (9.5, 9.5), (8.0, 14.2), (6.5, 9.5), (1.8, 8.0), (6.5, 6.5)];
                p.add(closed(&star));
            }
            Kind::Time => {
                p.add(ring(8.0, 8.0, 5.8));
                p.add(path(&[(8.0, 4.6), (8.0, 8.0), (10.6, 9.6)]));
            }
            Kind::Group => {
                for (x, y) in [(2.5, 2.5), (9.0, 2.5), (2.5, 9.0), (9.0, 9.0)] {
                    p.add(closed(&[(x, y), (x + 4.5, y), (x + 4.5, y + 4.5), (x, y + 4.5)]));
                }
            }
        }
    }
}

/// An eye: what the viewer shows.
pub fn eye(p: &Painter, r: Rect, colour: Color32) {
    let u = r.width() / 16.0;
    let at = |x: f32, y: f32| r.min + vec2(x, y) * u;
    let line = Stroke::new((1.6 * u).max(1.0), colour);
    let lid = |way: f32| {
        let pts = (0..=10).map(|i| {
            let t = i as f32 / 10.0;
            at(1.8 + 12.4 * t, 8.0 + way * 4.2 * (std::f32::consts::PI * t).sin())
        });
        Shape::line(pts.collect(), line)
    };
    p.extend([lid(-1.0), lid(1.0), Shape::circle_filled(at(8.0, 8.0), 2.1 * u, colour)]);
}

/// The checks that stand for nothing there, in `r`.
pub fn checks(p: &Painter, r: Rect, size: f32) {
    p.rect_filled(r, 0.0, Color32::from_rgb(0x1A, 0x1A, 0x1C));
    if size < 3.0 {
        return;
    }
    let p = p.with_clip_rect(r.intersect(p.clip_rect()));
    let mut mesh = egui::Mesh::default();
    let (nx, ny) = ((r.width() / size).ceil() as u32, (r.height() / size).ceil() as u32);
    for y in 0..ny.min(64) {
        for x in (y % 2..nx.min(128)).step_by(2) {
            let at = r.min + vec2(x as f32, y as f32) * size;
            mesh.add_colored_rect(Rect::from_min_size(at, Vec2::splat(size)), Color32::from_rgb(0x26, 0x26, 0x29));
        }
    }
    p.add(mesh);
}

/// A line drawing on a 24-unit square, as the mockups' icons are.
fn strokes(p: &Painter, r: Rect, colour: Color32, lines: &[&[(f32, f32)]]) {
    let u = r.width() / 24.0;
    let line = Stroke::new((1.9 * u).max(1.2), colour);
    for l in lines {
        p.add(Shape::line(l.iter().map(|(x, y)| r.min + vec2(*x, *y) * u).collect(), line));
    }
}

const WINDOW: &[(f32, f32)] = &[(3.0, 4.0), (21.0, 4.0), (21.0, 20.0), (3.0, 20.0), (3.0, 4.0), (4.0, 4.0)];

/// A workspace: the window, cut up as its panes are.
pub fn workspace(p: &Painter, r: Rect, name: &str, colour: Color32) {
    let cuts: &[&[(f32, f32)]] = match name {
        "Flow" => &[WINDOW, &[(10.0, 4.0), (10.0, 20.0)], &[(10.0, 14.0), (21.0, 14.0)]],
        "Focus" => &[WINDOW, &[(16.0, 4.0), (16.0, 20.0)], &[(3.0, 15.0), (16.0, 15.0)]],
        _ => &[WINDOW, &[(3.0, 14.0), (21.0, 14.0)], &[(8.5, 4.0), (8.5, 14.0)], &[(15.5, 4.0), (15.5, 14.0)]],
    };
    strokes(p, r, colour, cuts);
}

/// A pane's picture on its tab.
pub fn pane(p: &Painter, r: Rect, pane: crate::layout::Pane, colour: Color32) {
    use crate::layout::Pane;
    let lines: &[&[(f32, f32)]] = match pane {
        Pane::Viewer => &[
            &[(3.0, 4.0), (21.0, 4.0), (21.0, 17.0), (3.0, 17.0), (3.0, 4.0)],
            &[(12.0, 17.0), (12.0, 21.0)],
            &[(7.0, 21.0), (17.0, 21.0)],
        ],
        Pane::Graph => &[
            &[(3.0, 3.0), (10.0, 3.0), (10.0, 9.0), (3.0, 9.0), (3.0, 3.0)],
            &[(14.0, 15.0), (21.0, 15.0), (21.0, 21.0), (14.0, 21.0), (14.0, 15.0)],
            &[(6.5, 9.0), (6.5, 18.0), (14.0, 18.0)],
        ],
        Pane::Layers => &[
            &[(12.0, 3.0), (22.0, 8.0), (12.0, 13.0), (2.0, 8.0), (12.0, 3.0)],
            &[(2.0, 12.0), (12.0, 17.0), (22.0, 12.0)],
            &[(2.0, 16.0), (12.0, 21.0), (22.0, 16.0)],
        ],
        Pane::Properties => &[
            &[(3.0, 7.0), (7.0, 7.0)],
            &[(11.0, 7.0), (21.0, 7.0)],
            &[(9.0, 4.0), (9.0, 10.0)],
            &[(3.0, 17.0), (13.0, 17.0)],
            &[(17.0, 17.0), (21.0, 17.0)],
            &[(15.0, 14.0), (15.0, 20.0)],
        ],
        Pane::Recipes => &[
            &[(4.0, 3.0), (20.0, 3.0), (20.0, 21.0), (4.0, 21.0), (4.0, 3.0)],
            &[(8.0, 8.0), (16.0, 8.0)],
            &[(8.0, 12.0), (16.0, 12.0)],
            &[(8.0, 16.0), (13.0, 16.0)],
        ],
        Pane::Assistant => {
            &[&[(3.0, 4.0), (21.0, 4.0), (21.0, 16.0), (11.0, 16.0), (6.0, 21.0), (6.0, 16.0), (3.0, 16.0), (3.0, 4.0)]]
        }
        Pane::History => &[
            &[(3.0, 5.0), (3.0, 11.0), (9.0, 11.0)],
            &[(3.0, 11.0), (6.0, 6.0), (11.0, 4.0), (17.0, 5.5), (21.0, 11.0), (20.0, 16.0), (15.0, 20.0), (9.0, 20.0)],
            &[(12.0, 8.0), (12.0, 13.0), (15.0, 15.0)],
        ],
    };
    strokes(p, r, colour, lines);
}

/// An arrow that opens what is beside or under it: right, or down when open.
pub fn chevron(p: &Painter, c: egui::Pos2, s: f32, open: bool, colour: Color32) {
    let pts = if open {
        vec![c + vec2(-s, -s * 0.5), c + vec2(0.0, s * 0.6), c + vec2(s, -s * 0.5)]
    } else {
        vec![c + vec2(-s * 0.5, -s), c + vec2(s * 0.6, 0.0), c + vec2(-s * 0.5, s)]
    };
    p.add(Shape::line(pts, Stroke::new(1.5, colour)));
}

/// A pin: filled while it holds.
pub fn pin(p: &Painter, r: Rect, colour: Color32, held: bool) {
    let u = r.width() / 24.0;
    let at = |x: f32, y: f32| r.min + vec2(x, y) * u;
    let line = Stroke::new((1.9 * u).max(1.2), colour);
    let body = vec![at(8.0, 3.0), at(16.0, 3.0), at(15.0, 10.0), at(18.0, 14.0), at(6.0, 14.0), at(9.0, 10.0)];
    if held {
        p.add(Shape::convex_polygon(vec![body[0], body[1], body[2], body[5]], colour, line));
        p.add(Shape::convex_polygon(vec![body[5], body[2], body[3], body[4]], colour, line));
    } else {
        p.add(Shape::closed_line(body, line));
    }
    p.line_segment([at(12.0, 14.0), at(12.0, 21.0)], line);
}

/// An arrow turning back.
pub fn reset(p: &Painter, r: Rect, colour: Color32) {
    strokes(
        p,
        r,
        colour,
        &[
            &[(4.0, 4.0), (4.0, 10.0), (10.0, 10.0)],
            &[(4.0, 10.0), (7.0, 6.0), (12.0, 4.5), (17.0, 6.0), (20.0, 11.0), (19.0, 16.0), (15.0, 19.5), (9.0, 19.0)],
        ],
    );
}
