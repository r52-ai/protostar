// SPDX-License-Identifier: MIT OR Apache-2.0
//! The Transform box (r52 ADR 0031): handles in the viewer for the selected
//! Transform, ported from r52Protostar's `handles.rs`.
//!
//! The box is the input's frame, moved as the Transform moves it. Dragging:
//!
//! - inside the box, or its centre: moves it. Shift locks to across or up.
//! - a corner: scales about the centre. Shift keeps the proportions.
//! - an edge: scales one way. Shift scales both ways together. Ctrl skews
//!   along the edge instead.
//! - the round handle above the top edge, or just outside a corner:
//!   rotates. Shift snaps to 15°.
//! - the centre with Ctrl: moves the centre, and leaves the image where it
//!   is.
//!
//! The maths is r52Protostar's, with y up from the bottom of the frame as
//! Nuke's; [`Settings::read`] and [`Settings::changes`] turn the node's
//! values over, as its own matrix does.

use egui::{Color32, CursorIcon, Pos2, Sense, Stroke, Ui, Vec2, vec2};
use protostar_graph::{Id, Node, ParamValue, Plain};
use protostar_nodes::resample::Affine;
use serde_json::{Value as Json, json};

use crate::ask::Ask;
use crate::overlay::{P, PICK, View, add, readout, sub};
use crate::theme::token;

/// The part of the box being dragged.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Move,
    /// A corner, as -1 or 1 across and up from the middle of the frame.
    Corner(i8, i8),
    /// The middle of an edge: (±1, 0) left and right, (0, ±1) bottom and top.
    Edge(i8, i8),
    Rotate,
    /// Ctrl on the centre: moves it without moving the image.
    Pivot,
}

#[derive(Clone, Copy, Debug, Default)]
struct Mods {
    /// Constrain: one axis, the same scale both ways, or 15° steps.
    shift: bool,
    /// Skew from an edge, or move the centre.
    ctrl: bool,
}

/// A Transform's settings, y up from the bottom of a frame `size` wide and
/// high.
#[derive(Clone, Debug, PartialEq)]
struct Settings {
    translate: P,
    rotate: f64,
    scale: P,
    skew_x: f64,
    skew_y: f64,
    /// Where it turns and scales about.
    pivot: P,
}

impl Settings {
    /// The node's values at `frame`; `None` when one is an expression, which
    /// a drag would overwrite.
    fn read(node: &Node, frame: f64, size: P) -> Option<Self> {
        let numbers = |name: &str| node.params.get(name).and_then(|v: &ParamValue| v.at(frame))?.numbers();
        let one = |name: &str| numbers(name)?.first().copied();
        let two = |name: &str| match numbers(name)?[..] {
            [v] => Some([v, v]),
            [x, y] => Some([x, y]),
            _ => None,
        };
        let ([mx, my], [cx, cy]) = (two("translate")?, two("center")?);
        Some(Self {
            translate: [mx, -my],
            rotate: one("rotate")?,
            scale: two("scale")?,
            skew_x: one("skew_x")?,
            skew_y: one("skew_y")?,
            pivot: [size[0] / 2.0 + cx, size[1] / 2.0 - cy],
        })
    }

    /// The commands that set what differs from `from`, at `frame`.
    fn changes(&self, from: &Self, node: Id, frame: f64, size: P) -> Vec<Json> {
        let mut out = Vec::new();
        let mut set = |param: &str, value: Plain| {
            out.push(json!({"cmd": "param.set", "node": node, "param": param, "value": value, "frame": frame}));
        };
        let to = |v: f64, places: i32| (v * 10f64.powi(places)).round() / 10f64.powi(places) + 0.0;
        if self.translate != from.translate {
            set("translate", Plain::floats([to(self.translate[0], 2), to(-self.translate[1], 2)]));
        }
        if self.rotate != from.rotate {
            set("rotate", Plain::Float(to(self.rotate, 2)));
        }
        if self.scale != from.scale {
            set("scale", Plain::floats(self.scale.map(|s| to(s, 4))));
        }
        if self.skew_x != from.skew_x {
            set("skew_x", Plain::Float(to(self.skew_x, 4)));
        }
        if self.skew_y != from.skew_y {
            set("skew_y", Plain::Float(to(self.skew_y, 4)));
        }
        if self.pivot != from.pivot {
            let c = [self.pivot[0] - size[0] / 2.0, size[1] / 2.0 - self.pivot[1]];
            set("center", Plain::floats(c.map(|v| to(v, 2))));
        }
        out
    }

    fn matrix(&self) -> Affine {
        let [cx, cy] = self.pivot;
        Affine::translate(cx + self.translate[0], cy + self.translate[1])
            .then_after(Affine::rotate(self.rotate))
            .then_after(Affine::skew(0.0, self.skew_y))
            .then_after(Affine::skew(self.skew_x, 0.0))
            .then_after(Affine::scale(self.scale[0], self.scale[1]))
            .then_after(Affine::translate(-cx, -cy))
    }

    /// Where the pivot lands in the output.
    fn origin(&self) -> P {
        add(self.pivot, self.translate)
    }

    /// The box's corners in the output, anticlockwise from the bottom left.
    fn corners(&self, [w, h]: P) -> [P; 4] {
        let m = self.matrix();
        [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]].map(|c| m.apply(c))
    }
}

/// The input-frame point a part sits on.
fn anchor(part: Part, [w, h]: P) -> Option<P> {
    match part {
        Part::Corner(i, j) | Part::Edge(i, j) => Some([w * (1.0 + f64::from(i)) / 2.0, h * (1.0 + f64::from(j)) / 2.0]),
        _ => None,
    }
}

/// The linear part of an affine, applied to a vector.
fn linear(m: Affine) -> Affine {
    let mut m = m;
    m.0[0][2] = 0.0;
    m.0[1][2] = 0.0;
    m
}

/// The new settings when `part` is dragged from `from` to `to`.
#[allow(clippy::too_many_lines)]
fn drag(part: Part, start: &Settings, size: P, from: P, to: P, mods: Mods) -> Settings {
    let mut p = start.clone();
    let c = start.pivot;
    let o = start.origin();
    let mut d = sub(to, from);
    // The turn, and the turn with skew, without scale.
    let r = Affine::rotate(start.rotate);
    let n = r.then_after(Affine::skew(0.0, start.skew_y)).then_after(Affine::skew(start.skew_x, 0.0));
    match part {
        Part::Move => {
            if mods.shift {
                if d[0].abs() >= d[1].abs() {
                    d[1] = 0.0;
                } else {
                    d[0] = 0.0;
                }
            }
            p.translate = add(start.translate, d);
        }
        Part::Pivot => {
            // Keep the matrix: the pivot moves through the inverse of the
            // linear part, and the move makes up the rest.
            if let Some(inv) = linear(start.matrix()).inverse() {
                p.pivot = add(c, inv.apply(d));
                p.translate = sub(add(o, d), p.pivot);
            }
        }
        Part::Rotate => {
            let angle = |v: P| v[1].atan2(v[0]).to_degrees();
            let (a, b) = (sub(from, o), sub(to, o));
            if a[0].hypot(a[1]) < 1e-9 || b[0].hypot(b[1]) < 1e-9 {
                return p;
            }
            let mut turn = start.rotate + angle(b) - angle(a);
            if mods.shift {
                turn = (turn / 15.0).round() * 15.0;
            }
            // Keep it within the card's -180..180.
            p.rotate = (turn + 180.0).rem_euclid(360.0) - 180.0;
        }
        Part::Corner(i, j) | Part::Edge(i, j) => {
            let Some(point) = anchor(part, size) else { return p };
            let u = sub(point, c);
            let s0 = start.scale;
            let su = [s0[0] * u[0], s0[1] * u[1]];
            if mods.ctrl && matches!(part, Part::Edge(..)) {
                // Skew along the edge. Undo the turn, and for a top or
                // bottom edge the y skew too; what's left of the move is
                // the skew.
                let Some(r_inv) = r.inverse() else { return p };
                let v = r_inv.apply(add(linear(n).apply(su), d));
                if j != 0 && su[1].abs() > 1e-9 {
                    p.skew_x = (v[0] - su[0]) / su[1];
                } else if i != 0 {
                    let zx = su[0] + start.skew_x * su[1];
                    if zx.abs() > 1e-9 {
                        p.skew_y = (v[1] - su[1]) / zx;
                    }
                }
                return p;
            }
            // Scale: the handle's new place, with the turn and skew undone,
            // over where the unscaled frame point sits.
            let Some(n_inv) = n.inverse() else { return p };
            let v = add(su, n_inv.apply(d));
            let mut s = s0;
            if mods.shift {
                // The same factor both ways: along the handle's direction.
                let len2 = su[0] * su[0] + su[1] * su[1];
                if len2 > 1e-9 {
                    let k = (v[0] * su[0] + v[1] * su[1]) / len2;
                    s = [s0[0] * k, s0[1] * k];
                }
            } else {
                if i != 0 && u[0].abs() > 1e-9 {
                    s[0] = v[0] / u[0];
                }
                if j != 0 && u[1].abs() > 1e-9 {
                    s[1] = v[1] / u[1];
                }
            }
            p.scale = s;
        }
    }
    p
}

/// How far above the top edge the rotate handle sits, in points.
const STALK: f32 = 32.0;

/// The handles' places on screen.
struct Layout {
    quad: [Pos2; 4],
    centre: Pos2,
    rotate: Pos2,
    top: Pos2,
}

fn layout(s: &Settings, size: P, to_screen: impl Fn(P) -> Pos2) -> Layout {
    let quad = s.corners(size).map(&to_screen);
    // Above the top edge, away from the bottom edge.
    let top = quad[2].lerp(quad[3], 0.5);
    let bottom = quad[0].lerp(quad[1], 0.5);
    let up = (top - bottom).normalized();
    let up = if up.is_finite() && up != Vec2::ZERO { up } else { vec2(0.0, -1.0) };
    Layout { quad, centre: to_screen(s.origin()), rotate: top + up * STALK, top }
}

/// The corners and edge middles, with the parts they drag.
fn handle_points(l: &Layout) -> [(Part, Pos2); 8] {
    let q = l.quad;
    let mid = |a: usize, b: usize| q[a].lerp(q[b], 0.5);
    [
        (Part::Corner(-1, -1), q[0]),
        (Part::Corner(1, -1), q[1]),
        (Part::Corner(1, 1), q[2]),
        (Part::Corner(-1, 1), q[3]),
        (Part::Edge(0, -1), mid(0, 1)),
        (Part::Edge(1, 0), mid(1, 2)),
        (Part::Edge(0, 1), mid(2, 3)),
        (Part::Edge(-1, 0), mid(3, 0)),
    ]
}

/// Whether `p` is in a convex quad, wound either way.
fn inside(quad: &[Pos2; 4], p: Pos2) -> bool {
    let mut sign = 0.0f32;
    for k in 0..4 {
        let (a, b) = (quad[k], quad[(k + 1) % 4]);
        let cross = (b - a).x * (p - a).y - (b - a).y * (p - a).x;
        if cross.abs() < 1e-6 {
            continue;
        }
        if sign == 0.0 {
            sign = cross.signum();
        } else if cross.signum() != sign {
            return false;
        }
    }
    sign != 0.0
}

/// What the pointer at `p` would drag.
fn pick(l: &Layout, p: Pos2, mods: Mods) -> Option<Part> {
    if p.distance(l.centre) <= PICK {
        return Some(if mods.ctrl { Part::Pivot } else { Part::Move });
    }
    if p.distance(l.rotate) <= PICK {
        return Some(Part::Rotate);
    }
    let near = handle_points(l).into_iter().filter(|(_, at)| p.distance(*at) <= PICK);
    if let Some((part, _)) = near.min_by(|a, b| p.distance(a.1).total_cmp(&p.distance(b.1))) {
        return Some(part);
    }
    if inside(&l.quad, p) {
        return Some(Part::Move);
    }
    // Just outside a corner turns it.
    l.quad.iter().any(|c| p.distance(*c) <= PICK * 2.5).then_some(Part::Rotate)
}

/// A resize cursor for a drag along `dir` on screen.
fn resize_cursor(dir: Vec2) -> CursorIcon {
    match dir.y.atan2(dir.x).to_degrees().rem_euclid(180.0) {
        a if !(22.5..157.5).contains(&a) => CursorIcon::ResizeHorizontal,
        a if a < 67.5 => CursorIcon::ResizeNwSe,
        a if a < 112.5 => CursorIcon::ResizeVertical,
        _ => CursorIcon::ResizeNeSw,
    }
}

fn cursor(l: &Layout, part: Part, mods: Mods, dragging: bool) -> CursorIcon {
    let at = handle_points(l).into_iter().find(|(q, _)| *q == part).map(|(_, at)| at);
    match part {
        Part::Move => CursorIcon::Move,
        Part::Pivot => CursorIcon::Crosshair,
        Part::Rotate if dragging => CursorIcon::Grabbing,
        Part::Rotate => CursorIcon::Grab,
        // Skew slides along the edge.
        Part::Edge(i, _) if mods.ctrl => {
            resize_cursor(if i == 0 { l.quad[1] - l.quad[0] } else { l.quad[2] - l.quad[1] })
        }
        Part::Corner(..) | Part::Edge(..) => at.map_or(CursorIcon::Default, |at| resize_cursor(at - l.centre)),
    }
}

/// What a drag is doing, as the node's own fields say it.
fn says(part: Part, s: &Settings, size: P, mods: Mods) -> String {
    match part {
        Part::Move => format!("move {:.1}, {:.1}", s.translate[0], -s.translate[1]),
        Part::Pivot => format!("centre {:.1}, {:.1}", s.pivot[0] - size[0] / 2.0, size[1] / 2.0 - s.pivot[1]),
        Part::Rotate => format!("rotate {:.1}°", s.rotate),
        Part::Edge(..) if mods.ctrl => format!("skew {:.3}, {:.3}", s.skew_x, s.skew_y),
        Part::Corner(..) | Part::Edge(..) => format!("scale {:.3} × {:.3}", s.scale[0], s.scale[1]),
    }
}

/// What is being dragged, and the settings when the drag began.
struct Drag {
    part: Part,
    start: Settings,
    from: P,
}

/// The selected Transform.
#[derive(Clone, Copy, Debug)]
pub struct BoxScene<'a> {
    pub id: Id,
    pub node: &'a Node,
    pub frame: f64,
    /// Its input's frame, in pixels.
    pub size: P,
    /// Off while playing.
    pub editable: bool,
}

#[derive(Default)]
pub struct TransformBox {
    drag: Option<Drag>,
}

impl std::fmt::Debug for TransformBox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TransformBox").field("dragging", &self.drag.as_ref().map(|d| d.part)).finish()
    }
}

impl TransformBox {
    /// Draws the box over the image and handles the pointer. Called after
    /// the viewer's own pointer handling, so the handles take drags before
    /// the viewer pans.
    pub fn show(&mut self, ui: &Ui, painter: &egui::Painter, view: &View, scene: &BoxScene<'_>) -> Vec<Ask> {
        let mut asks = Vec::new();
        let size = scene.size;
        let Some(now) = Settings::read(scene.node, scene.frame, size) else { return asks };
        let up = |[x, y]: P| [x, size[1] - y];
        let mods = ui.input(|i| Mods { shift: i.modifiers.shift, ctrl: i.modifiers.command });
        let l = layout(&now, size, |p| view.to_screen(up(p)));
        let pointer = ui.input(|i| i.pointer.latest_pos());
        if !scene.editable {
            self.drag = None;
        }
        // While a button is down, what was pressed: a quick drag has left the
        // handle before it counts as one.
        let held = ui.input(|i| i.pointer.press_origin()).filter(|p| view.rect.contains(*p));
        let free =
            held.or(pointer).filter(|_| scene.editable && (held.is_some() || ui.rect_contains_pointer(view.rect)));
        let hovered = match &self.drag {
            Some(d) => Some(d.part),
            None => free.and_then(|p| pick(&l, p, mods)),
        };
        // Claim the pointer over a handle, so the drag doesn't pan.
        if let Some(part) = hovered {
            let r = ui.interact(view.rect, ui.scope_id().with("transform box"), Sense::drag());
            let r = r.on_hover_cursor(cursor(&l, part, mods, self.drag.is_some()));
            if r.drag_started_by(egui::PointerButton::Primary)
                && let Some(p) = ui.input(|i| i.pointer.press_origin())
                && let Some(part) = pick(&l, p, mods)
            {
                self.drag = Some(Drag { part, start: now.clone(), from: up(view.to_image(p)) });
            }
            if let (Some(d), Some(p)) = (&self.drag, r.interact_pointer_pos())
                && r.dragged()
            {
                let next = drag(d.part, &d.start, size, d.from, up(view.to_image(p)), mods);
                asks.push(Ask::Redrag {
                    what: format!("Transform {}", scene.node.name),
                    requests: next.changes(&d.start, scene.id, scene.frame, size),
                });
                readout(painter, p, says(d.part, &next, size, mods));
            }
        }
        if self.drag.is_some() && !ui.input(|i| i.pointer.any_down()) {
            self.drag = None;
        }
        draw(painter, &l, hovered);
        if let Some(d) = &self.drag
            && d.part == Part::Move
            && mods.shift
        {
            // The axis a move is locked to.
            let from = view.to_screen(up(d.from));
            let across = (l.centre.x - from.x).abs() >= (l.centre.y - from.y).abs();
            let dir = if across { vec2(1.0, 0.0) } else { vec2(0.0, 1.0) };
            let guide = Stroke::new(1.0, token::ACCENT.gamma_multiply(0.6));
            painter.line_segment([from - dir * 4000.0, from + dir * 4000.0], guide);
        }
        asks
    }
}

fn draw(painter: &egui::Painter, l: &Layout, hovered: Option<Part>) {
    let line = Stroke::new(1.0, token::ACCENT);
    let hot = Stroke::new(1.5, Color32::WHITE);
    let shadow = Stroke::new(3.0, Color32::from_black_alpha(110));
    for k in 0..4 {
        let (a, b) = (l.quad[k], l.quad[(k + 1) % 4]);
        painter.line_segment([a, b], shadow);
        painter.line_segment([a, b], line);
    }
    let stroke_for = |part: Part| if hovered == Some(part) { hot } else { line };
    painter.line_segment([l.top, l.rotate], line);
    painter.circle(l.rotate, 5.0, token::SURFACE_1, stroke_for(Part::Rotate));
    for (part, at) in handle_points(l) {
        let r = if matches!(part, Part::Corner(..)) { 4.5 } else { 3.5 };
        let rect = egui::Rect::from_center_size(at, Vec2::splat(r * 2.0));
        painter.rect(rect, 1.0, token::SURFACE_1, stroke_for(part), egui::StrokeKind::Middle);
    }
    // The centre: a ring and a cross.
    let c = l.centre;
    let s = if matches!(hovered, Some(Part::Pivot | Part::Move)) { hot } else { line };
    painter.circle_stroke(c, 6.0, shadow);
    painter.circle_stroke(c, 6.0, s);
    painter.line_segment([c - vec2(10.0, 0.0), c + vec2(10.0, 0.0)], s);
    painter.line_segment([c - vec2(0.0, 10.0), c + vec2(0.0, 10.0)], s);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;
    use protostar_nodes::transform::TransformParams;

    const SIZE: P = [200.0, 100.0];

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn base() -> Settings {
        Settings { translate: [0.0; 2], rotate: 0.0, scale: [1.0; 2], skew_x: 0.0, skew_y: 0.0, pivot: [100.0, 50.0] }
    }

    #[test]
    fn the_box_moves_as_the_node_does() {
        let s = Settings {
            translate: [12.0, -7.0],
            rotate: 25.0,
            scale: [1.4, 0.6],
            skew_x: 0.2,
            skew_y: -0.1,
            pivot: [130.0, 20.0],
        };
        // The same settings as the node holds them, y down.
        let p = TransformParams {
            translate: [12.0, 7.0],
            rotate: 25.0,
            scale: [1.4, 0.6],
            skew_x: 0.2,
            skew_y: -0.1,
            center: [30.0, 30.0],
            ..TransformParams::default()
        };
        let m = p.matrix(SIZE[0], SIZE[1]);
        for (a, b) in s.corners(SIZE).into_iter().zip([[0.0, 100.0], [200.0, 100.0], [200.0, 0.0], [0.0, 0.0]]) {
            let b = m.apply(b);
            assert!(close(a[0], b[0]) && close(SIZE[1] - a[1], b[1]), "{a:?} {b:?}");
        }
    }

    #[test]
    fn moving_adds_the_drag() {
        let p = drag(Part::Move, &base(), SIZE, [10.0, 10.0], [25.0, 13.0], Mods::default());
        assert_eq!(p.translate, [15.0, 3.0]);
        let shift = Mods { shift: true, ctrl: false };
        let p = drag(Part::Move, &base(), SIZE, [0.0, 0.0], [20.0, 6.0], shift);
        assert_eq!(p.translate, [20.0, 0.0]);
        let p = drag(Part::Move, &base(), SIZE, [0.0, 0.0], [-3.0, 9.0], shift);
        assert_eq!(p.translate, [0.0, 9.0]);
    }

    #[test]
    fn a_corner_follows_the_pointer() {
        // Top-right corner (200, 100), pivot (100, 50): drag to (250, 125).
        let p = drag(Part::Corner(1, 1), &base(), SIZE, [200.0, 100.0], [250.0, 125.0], Mods::default());
        assert!(close(p.scale[0], 1.5) && close(p.scale[1], 1.5));
        let p = drag(Part::Corner(1, 1), &base(), SIZE, [200.0, 100.0], [300.0, 100.0], Mods::default());
        assert!(close(p.scale[0], 2.0) && close(p.scale[1], 1.0));
        let shift = Mods { shift: true, ctrl: false };
        let p = drag(Part::Corner(1, 1), &base(), SIZE, [200.0, 100.0], [300.0, 100.0], shift);
        assert!(close(p.scale[0], p.scale[1]) && p.scale[0] > 1.0);
        let p = drag(Part::Edge(0, 1), &base(), SIZE, [100.0, 100.0], [140.0, 150.0], Mods::default());
        assert!(close(p.scale[0], 1.0) && close(p.scale[1], 2.0));
    }

    #[test]
    fn a_corner_follows_the_pointer_when_turned_and_skewed() {
        let start = Settings { rotate: 30.0, skew_x: 0.2, translate: [12.0, -7.0], ..base() };
        let from = start.corners(SIZE)[2];
        let to = [from[0] + 17.0, from[1] - 9.0];
        let c = drag(Part::Corner(1, 1), &start, SIZE, from, to, Mods::default()).corners(SIZE)[2];
        assert!(close(c[0], to[0]) && close(c[1], to[1]), "{c:?} {to:?}");
    }

    #[test]
    fn rotating_turns_by_the_angle_swept() {
        // Pivot (100, 50): from straight right to straight up is 90°.
        let p = drag(Part::Rotate, &base(), SIZE, [150.0, 50.0], [100.0, 120.0], Mods::default());
        assert!(close(p.rotate, 90.0));
        let shift = Mods { shift: true, ctrl: false };
        let p = drag(Part::Rotate, &base(), SIZE, [150.0, 50.0], [150.0, 60.0], shift);
        assert!(close(p.rotate, 15.0));
    }

    #[test]
    fn ctrl_on_an_edge_skews_and_the_edge_follows() {
        let ctrl = Mods { shift: false, ctrl: true };
        let start = Settings { rotate: 20.0, scale: [1.5, 0.8], ..base() };
        let mid = |q: [P; 4], a: usize, b: usize| [(q[a][0] + q[b][0]) / 2.0, (q[a][1] + q[b][1]) / 2.0];
        let q = start.corners(SIZE);
        let from = mid(q, 2, 3);
        let along = sub(q[2], q[3]);
        let to = add(from, [along[0] * 0.1, along[1] * 0.1]);
        let p = drag(Part::Edge(0, 1), &start, SIZE, from, to, ctrl);
        assert!(p.skew_x != 0.0 && p.skew_y == 0.0 && p.scale == start.scale);
        let now = mid(p.corners(SIZE), 2, 3);
        assert!(close(now[0], to[0]) && close(now[1], to[1]), "{now:?} {to:?}");
        let from = mid(q, 1, 2);
        let p = drag(Part::Edge(1, 0), &start, SIZE, from, [from[0], from[1] + 10.0], ctrl);
        assert!(p.skew_y != 0.0 && p.skew_x == 0.0);
    }

    #[test]
    fn moving_the_centre_leaves_the_image_still() {
        let ctrl = Mods { shift: false, ctrl: true };
        let start = Settings { rotate: 35.0, scale: [1.3, 0.7], skew_x: 0.1, ..base() };
        let o = start.origin();
        let p = drag(Part::Pivot, &start, SIZE, o, add(o, [30.0, -12.0]), ctrl);
        for (a, b) in start.corners(SIZE).into_iter().zip(p.corners(SIZE)) {
            assert!(close(a[0], b[0]) && close(a[1], b[1]), "{a:?} {b:?}");
        }
        let o2 = p.origin();
        assert!(close(o2[0], o[0] + 30.0) && close(o2[1], o[1] - 12.0));
    }

    #[test]
    fn picking_finds_handles_inside_and_outside() {
        // A screen with the frame at its top left, at 100%.
        let l = layout(&base(), SIZE, |[x, y]| pos2(x as f32, (SIZE[1] - y) as f32));
        let none = Mods::default();
        assert_eq!(pick(&l, pos2(201.0, 1.0), none), Some(Part::Corner(1, 1)));
        assert_eq!(pick(&l, pos2(100.0, 50.0), none), Some(Part::Move));
        assert_eq!(pick(&l, pos2(100.0, 50.0), Mods { shift: false, ctrl: true }), Some(Part::Pivot));
        assert_eq!(pick(&l, pos2(60.0, 30.0), none), Some(Part::Move));
        assert_eq!(pick(&l, pos2(100.0, -STALK), none), Some(Part::Rotate));
        assert_eq!(pick(&l, pos2(215.0, 115.0), none), Some(Part::Rotate));
        assert_eq!(pick(&l, pos2(400.0, 300.0), none), None);
    }
}
