// SPDX-License-Identifier: MIT OR Apache-2.0
//! Handles in the viewer for the selected CornerPin and Shape (ADR 0058).
//!
//! CornerPin: drag a corner to put it where it goes; drag inside to move all
//! four. Shift locks a move to across or up.
//!
//! Shape: drag inside to move it. A corner sizes it about its middle, and
//! Shift keeps its proportions; an edge sizes it one way. The round handle
//! above its top edge turns it, and Shift snaps to 15°.
//!
//! Both nodes keep their places in pixels, y down, as the viewer does, so
//! there is nothing to turn over.

mod text;
pub(crate) use text::TextHandles;

use egui::{Color32, CursorIcon, Pos2, Sense, Stroke, Ui, Vec2};
use protostar_graph::{Id, Node, ParamValue, Plain};
use serde_json::{Value as Json, json};

use crate::ask::Ask;
use crate::overlay::{P, PICK, View, add, readout, sub};
use crate::theme::token;

/// What is held.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
    /// One of a CornerPin's corners, clockwise from the top left.
    Pin(usize),
    /// The whole thing.
    All,
    /// A Shape's corner, -1 or 1 across and down from its middle.
    Corner(i8, i8),
    /// The middle of a Shape's edge: (±1, 0) left and right, (0, ±1) top and
    /// bottom.
    Edge(i8, i8),
    Rotate,
}

const PINS: [&str; 4] = ["top_left", "top_right", "bottom_right", "bottom_left"];
const PIN_NAMES: [&str; 4] = ["top left", "top right", "bottom right", "bottom left"];

/// The node's places at a frame.
#[derive(Clone, Debug, PartialEq)]
enum Values {
    Pin([P; 4]),
    /// `at` is from the middle of a frame `frame` big.
    Shape {
        at: P,
        size: P,
        rotate: f64,
        frame: P,
    },
}

fn round(v: f64) -> f64 {
    (v * 100.0).round() / 100.0 + 0.0
}

fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn scale(a: P, k: f64) -> P {
    [a[0] * k, a[1] * k]
}

/// `d` with only its larger part, when Shift locks a move.
fn locked(d: P, shift: bool) -> P {
    match shift {
        false => d,
        true if d[0].abs() >= d[1].abs() => [d[0], 0.0],
        true => [0.0, d[1]],
    }
}

impl Values {
    /// `None` when a value is an expression, which a drag would overwrite.
    fn read(node: &Node, at: f64, frame: P) -> Option<Self> {
        let numbers = |name: &str| node.params.get(name).and_then(|v: &ParamValue| v.at(at))?.numbers();
        let two = |name: &str| match numbers(name)?[..] {
            [v] => Some([v, v]),
            [x, y] => Some([x, y]),
            _ => None,
        };
        match node.ty.id.as_str() {
            "protostar.corner-pin" => {
                let [a, b, c, d] = PINS.map(two);
                Some(Self::Pin([a?, b?, c?, d?]))
            }
            "protostar.crop" => Some(Self::Shape { at: two("position")?, size: two("size")?, rotate: 0.0, frame }),
            "protostar.shape" => Some(Self::Shape {
                at: two("position")?,
                size: two("size")?,
                rotate: numbers("rotate")?.first().copied()?,
                frame,
            }),
            _ => None,
        }
    }

    /// A Shape's middle in the image, and which way its own across and down
    /// point there.
    fn axes(&self) -> Option<(P, P, P)> {
        let Self::Shape { at, rotate, frame, .. } = self else { return None };
        let (s, c) = rotate.to_radians().sin_cos();
        // Counter-clockwise on screen, as the node turns it.
        Some((add(scale(*frame, 0.5), *at), [c, -s], [s, c]))
    }

    /// Where a Shape's point `(i, j)` halves across and down from its middle
    /// is.
    fn shape_point(&self, i: f64, j: f64) -> P {
        let (Some((centre, ux, uy)), Self::Shape { size, .. }) = (self.axes(), self) else { return [0.0; 2] };
        add(centre, add(scale(ux, i * size[0] / 2.0), scale(uy, j * size[1] / 2.0)))
    }

    /// The outline, clockwise from the top left.
    fn quad(&self) -> [P; 4] {
        match self {
            Self::Pin(p) => *p,
            Self::Shape { .. } => {
                [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(i, j)| self.shape_point(i, j))
            }
        }
    }

    /// The handles, in the image.
    fn grabs(&self) -> Vec<(Grab, P)> {
        match self {
            Self::Pin(p) => (0..4).map(|i| (Grab::Pin(i), p[i])).collect(),
            Self::Shape { .. } => {
                let mut out = Vec::new();
                for (i, j) in [(-1, -1), (1, -1), (1, 1), (-1, 1)] {
                    out.push((Grab::Corner(i, j), self.shape_point(f64::from(i), f64::from(j))));
                }
                for (i, j) in [(0, -1), (1, 0), (0, 1), (-1, 0)] {
                    out.push((Grab::Edge(i, j), self.shape_point(f64::from(i), f64::from(j))));
                }
                out
            }
        }
    }

    /// The values after dragging `grab` from `from` to `to`, both in the
    /// image.
    fn drag(&self, grab: Grab, from: P, to: P, shift: bool) -> Self {
        let d = sub(to, from);
        match (self, grab) {
            (Self::Pin(p), Grab::Pin(i)) => {
                let mut p = *p;
                p[i] = add(p[i], locked(d, shift));
                Self::Pin(p)
            }
            (Self::Pin(p), _) => Self::Pin(p.map(|c| add(c, locked(d, shift)))),
            (Self::Shape { at, size, rotate, frame }, grab) => {
                let Some((centre, ux, uy)) = self.axes() else { return self.clone() };
                let (mut at, mut size, mut rotate) = (*at, *size, *rotate);
                let q = sub(to, centre);
                let (across, down) = (2.0 * dot(q, ux).abs(), 2.0 * dot(q, uy).abs());
                // Shift sizes both ways by the same factor, the larger.
                let both = |k: f64| scale(size, k);
                match grab {
                    Grab::All | Grab::Pin(_) => at = add(at, locked(d, shift)),
                    Grab::Corner(..) if shift => {
                        let k = [across / size[0].max(1e-9), down / size[1].max(1e-9)];
                        size = both(k[0].max(k[1]));
                    }
                    Grab::Corner(..) => size = [across, down],
                    Grab::Edge(_, 0) if shift => size = both(across / size[0].max(1e-9)),
                    Grab::Edge(_, 0) => size[0] = across,
                    Grab::Edge(..) if shift => size = both(down / size[1].max(1e-9)),
                    Grab::Edge(..) => size[1] = down,
                    Grab::Rotate => {
                        // Counter-clockwise on screen, with y down.
                        let angle = |p: P| (-p[1]).atan2(p[0]).to_degrees();
                        let mut r = rotate + angle(q) - angle(sub(from, centre));
                        if shift {
                            r = (r / 15.0).round() * 15.0;
                        }
                        rotate = (r + 180.0).rem_euclid(360.0) - 180.0;
                    }
                }
                Self::Shape { at, size, rotate, frame: *frame }
            }
        }
    }

    /// The commands that set what differs from `from`, at `frame`.
    fn changes(&self, from: &Self, node: Id, frame: f64) -> Vec<Json> {
        let mut out = Vec::new();
        let mut set = |param: &str, value: Plain| {
            out.push(json!({"cmd": "param.set", "node": node, "param": param, "value": value, "frame": frame}));
        };
        match (self, from) {
            (Self::Pin(p), Self::Pin(was)) => {
                for i in 0..4 {
                    if p[i] != was[i] {
                        set(PINS[i], Plain::floats(p[i].map(round)));
                    }
                }
            }
            (Self::Shape { at, size, rotate, .. }, Self::Shape { at: a0, size: s0, rotate: r0, .. }) => {
                if at != a0 {
                    set("position", Plain::floats(at.map(round)));
                }
                if size != s0 {
                    set("size", Plain::floats(size.map(round)));
                }
                if rotate != r0 {
                    set("rotate", Plain::Float(round(*rotate)));
                }
            }
            _ => {}
        }
        out
    }

    fn says(&self, grab: Grab) -> String {
        match (self, grab) {
            (Self::Pin(p), Grab::Pin(i)) => format!("{} {:.1}, {:.1}", PIN_NAMES[i], p[i][0], p[i][1]),
            (Self::Pin(p), _) => format!("top left {:.1}, {:.1}", p[0][0], p[0][1]),
            (Self::Shape { at, .. }, Grab::All | Grab::Pin(_)) => format!("position {:.1}, {:.1}", at[0], at[1]),
            (Self::Shape { rotate, .. }, Grab::Rotate) => format!("rotate {rotate:.1}°"),
            (Self::Shape { size, .. }, _) => format!("size {:.1} × {:.1}", size[0], size[1]),
        }
    }
}

/// Where everything is on screen.
struct Layout {
    quad: [Pos2; 4],
    grabs: Vec<(Grab, Pos2)>,
    /// A Shape's middle, the top of its edge and its turning handle.
    centre: Option<Pos2>,
    rotate: Option<(Pos2, Pos2)>,
}

fn layout(v: &Values, view: &View) -> Layout {
    let at = |p: P| view.to_screen(p);
    let quad = v.quad().map(at);
    let grabs = v.grabs().into_iter().map(|(g, p)| (g, at(p))).collect();
    let (centre, rotate) = match v {
        Values::Pin(_) => (None, None),
        Values::Shape { .. } => {
            let (c, top) = (at(v.shape_point(0.0, 0.0)), at(v.shape_point(0.0, -1.0)));
            let up = (top - c).normalized();
            // A flat shape has no up: the handle goes above it.
            let up = if up.is_finite() && up != Vec2::ZERO { up } else { Vec2::new(0.0, -1.0) };
            (Some(c), Some((top, top + up * 28.0)))
        }
    };
    Layout { quad, grabs, centre, rotate }
}

/// Inside a quad that may be turned either way.
pub(crate) fn inside(quad: &[Pos2; 4], p: Pos2) -> bool {
    let side = |a: Pos2, b: Pos2| (b - a).x * (p - a).y - (b - a).y * (p - a).x;
    let s: Vec<f32> = (0..4).map(|k| side(quad[k], quad[(k + 1) % 4])).collect();
    s.iter().all(|v| *v >= 0.0) || s.iter().all(|v| *v <= 0.0)
}

fn pick(l: &Layout, p: Pos2) -> Option<Grab> {
    let near = l
        .grabs
        .iter()
        .map(|(g, at)| (*g, at.distance(p)))
        .filter(|(_, d)| *d <= PICK)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(g, _)| g);
    near.or_else(|| l.rotate.filter(|(_, r)| r.distance(p) <= PICK).map(|_| Grab::Rotate))
        .or_else(|| inside(&l.quad, p).then_some(Grab::All))
}

fn cursor(grab: Grab, dragging: bool) -> CursorIcon {
    match grab {
        Grab::All => CursorIcon::Move,
        Grab::Rotate if dragging => CursorIcon::Grabbing,
        Grab::Rotate => CursorIcon::Grab,
        Grab::Pin(_) | Grab::Corner(..) | Grab::Edge(..) => CursorIcon::Crosshair,
    }
}

/// The selected CornerPin or Shape.
#[derive(Clone, Copy, Debug)]
pub struct PinScene<'a> {
    pub id: Id,
    pub node: &'a Node,
    pub frame: f64,
    /// The comp's frame, in pixels: a Shape's place is from its middle.
    pub size: P,
    /// Off while playing.
    pub editable: bool,
}

#[derive(Clone, Debug)]
struct Drag {
    grab: Grab,
    start: Values,
    from: P,
}

#[derive(Debug, Default)]
pub struct Pins {
    drag: Option<Drag>,
}

impl Pins {
    /// Draws the handles over the image and handles the pointer, as the
    /// Transform box does.
    pub fn show(&mut self, ui: &Ui, painter: &egui::Painter, view: &View, scene: &PinScene<'_>) -> Vec<Ask> {
        let mut asks = Vec::new();
        let Some(now) = Values::read(scene.node, scene.frame, scene.size) else { return asks };
        let mut l = layout(&now, view);
        if scene.node.ty.is("protostar.crop") {
            l.rotate = None;
        }
        let shift = ui.input(|i| i.modifiers.shift);
        if !scene.editable {
            self.drag = None;
        }
        let held = ui.input(|i| i.pointer.press_origin()).filter(|p| view.rect.contains(*p));
        let pointer = ui.input(|i| i.pointer.latest_pos());
        let free =
            held.or(pointer).filter(|_| scene.editable && (held.is_some() || ui.rect_contains_pointer(view.rect)));
        let hovered = match &self.drag {
            Some(d) => Some(d.grab),
            None => free.and_then(|p| pick(&l, p)),
        };
        if let Some(grab) = hovered {
            let r = ui.interact(view.rect, ui.scope_id().with("pins"), Sense::drag());
            let r = r.on_hover_cursor(cursor(grab, self.drag.is_some()));
            if r.drag_started_by(egui::PointerButton::Primary)
                && let Some(p) = ui.input(|i| i.pointer.press_origin())
                && let Some(grab) = pick(&l, p)
            {
                self.drag = Some(Drag { grab, start: now.clone(), from: view.to_image(p) });
            }
            if let (Some(d), Some(p)) = (&self.drag, r.interact_pointer_pos())
                && r.dragged()
            {
                let next = d.start.drag(d.grab, d.from, view.to_image(p), shift);
                let kind = if matches!(now, Values::Pin(_)) { "CornerPin" } else { "Shape" };
                asks.push(Ask::Redrag {
                    what: format!("{kind} {}", scene.node.name),
                    requests: next.changes(&d.start, scene.id, scene.frame),
                });
                readout(painter, p, next.says(d.grab));
            }
        }
        if self.drag.is_some() && !ui.input(|i| i.pointer.any_down()) {
            self.drag = None;
        }
        draw(painter, &l, hovered);
        asks
    }
}

fn draw(painter: &egui::Painter, l: &Layout, hovered: Option<Grab>) {
    let line = Stroke::new(1.0, token::ACCENT);
    let hot = Stroke::new(1.5, Color32::WHITE);
    let shadow = Stroke::new(3.0, Color32::from_black_alpha(110));
    for k in 0..4 {
        let (a, b) = (l.quad[k], l.quad[(k + 1) % 4]);
        painter.line_segment([a, b], shadow);
        painter.line_segment([a, b], line);
    }
    let stroke_for = |g: Grab| if hovered == Some(g) { hot } else { line };
    if let Some((top, r)) = l.rotate {
        painter.line_segment([top, r], line);
        painter.circle(r, 5.0, token::SURFACE_1, stroke_for(Grab::Rotate));
    }
    for (g, at) in &l.grabs {
        let r = if matches!(g, Grab::Edge(..)) { 3.5 } else { 4.5 };
        let rect = egui::Rect::from_center_size(*at, Vec2::splat(r * 2.0));
        painter.rect(rect, 1.0, token::SURFACE_1, stroke_for(*g), egui::StrokeKind::Middle);
    }
    if let Some(c) = l.centre {
        let s = if hovered == Some(Grab::All) { hot } else { line };
        painter.line_segment([c - Vec2::new(8.0, 0.0), c + Vec2::new(8.0, 0.0)], s);
        painter.line_segment([c - Vec2::new(0.0, 8.0), c + Vec2::new(0.0, 8.0)], s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: P = [1000.0, 500.0];

    fn node_id(n: u32) -> Id {
        Id::new(protostar_graph::IdKind::Node, n).unwrap()
    }

    fn shape(at: P, size: P, rotate: f64) -> Values {
        Values::Shape { at, size, rotate, frame: FRAME }
    }

    fn near(a: P, b: P) -> bool {
        (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6
    }

    #[test]
    fn a_corner_pin_goes_where_it_is_dragged() {
        let v = Values::Pin([[0.0, 0.0], [100.0, 0.0], [100.0, 50.0], [0.0, 50.0]]);
        let moved = v.drag(Grab::Pin(2), [100.0, 50.0], [130.0, 45.0], false);
        assert_eq!(moved, Values::Pin([[0.0, 0.0], [100.0, 0.0], [130.0, 45.0], [0.0, 50.0]]));
        let locked = v.drag(Grab::Pin(2), [100.0, 50.0], [130.0, 45.0], true);
        assert_eq!(locked, Values::Pin([[0.0, 0.0], [100.0, 0.0], [130.0, 50.0], [0.0, 50.0]]));
        let all = v.drag(Grab::All, [10.0, 10.0], [20.0, 5.0], false);
        assert_eq!(all, Values::Pin([[10.0, -5.0], [110.0, -5.0], [110.0, 45.0], [10.0, 45.0]]));
        let asked = moved.changes(&v, node_id(7), 3.0);
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0]["param"], "bottom_right");
        assert_eq!(asked[0]["value"], json!([130.0, 45.0]));
    }

    #[test]
    fn a_shape_sits_where_the_node_draws_it() {
        let v = shape([100.0, -50.0], [200.0, 100.0], 0.0);
        assert!(near(v.shape_point(0.0, 0.0), [600.0, 200.0]));
        assert!(near(v.quad()[0], [500.0, 150.0]));
        // Turned a quarter counter-clockwise, its right edge points up.
        let turned = shape([0.0, 0.0], [200.0, 100.0], 90.0);
        assert!(near(turned.shape_point(1.0, 0.0), [500.0, 150.0]), "{:?}", turned.shape_point(1.0, 0.0));
    }

    #[test]
    fn a_shape_corner_sizes_it_about_its_middle() {
        let v = shape([0.0, 0.0], [200.0, 100.0], 0.0);
        let bigger = v.drag(Grab::Corner(1, 1), [600.0, 300.0], [650.0, 310.0], false);
        assert_eq!(bigger, shape([0.0, 0.0], [300.0, 120.0], 0.0));
        let kept = v.drag(Grab::Corner(1, 1), [600.0, 300.0], [650.0, 310.0], true);
        assert_eq!(kept, shape([0.0, 0.0], [300.0, 150.0], 0.0));
        let wide = v.drag(Grab::Edge(-1, 0), [400.0, 250.0], [350.0, 270.0], false);
        assert_eq!(wide, shape([0.0, 0.0], [300.0, 100.0], 0.0));
        // Turned, a corner still follows the pointer.
        let turned = shape([0.0, 0.0], [200.0, 100.0], 30.0);
        let to = add(turned.shape_point(1.0, 1.0), [5.0, 5.0]);
        let r = turned.drag(Grab::Corner(1, 1), turned.shape_point(1.0, 1.0), to, false);
        assert!(near(r.shape_point(1.0, 1.0), to), "{:?}", r.shape_point(1.0, 1.0));
    }

    #[test]
    fn a_shape_moves_and_turns() {
        let v = shape([0.0, 0.0], [200.0, 100.0], 0.0);
        assert_eq!(v.drag(Grab::All, [10.0, 10.0], [40.0, 20.0], false), shape([30.0, 10.0], [200.0, 100.0], 0.0));
        assert_eq!(v.drag(Grab::All, [10.0, 10.0], [40.0, 20.0], true), shape([30.0, 0.0], [200.0, 100.0], 0.0));
        // From right of the middle to above it: a quarter turn counter-clockwise.
        let Values::Shape { rotate, .. } = v.drag(Grab::Rotate, [600.0, 250.0], [500.0, 150.0], false) else {
            panic!()
        };
        assert!((rotate - 90.0).abs() < 1e-9, "{rotate}");
        let Values::Shape { rotate, .. } = v.drag(Grab::Rotate, [600.0, 250.0], [600.0, 240.0], true) else { panic!() };
        assert!(rotate.abs() < 1e-9, "a small turn snaps to 0, not {rotate}");
        let asked = shape([0.0, 0.0], [200.0, 100.0], 12.345).changes(&v, node_id(2), 1.0);
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0]["value"], json!(12.35));
    }

    #[test]
    fn picking_finds_handles_then_the_inside() {
        let v = View {
            rect: egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1000.0, 500.0)),
            ppp: 1.0,
            vp: protostar_gpu::Viewport { width: 1000, height: 500, zoom: 1.0, centre: [500.0, 250.0] },
        };
        let l = layout(&shape([0.0, 0.0], [200.0, 100.0], 0.0), &v);
        assert_eq!(pick(&l, egui::pos2(601.0, 301.0)), Some(Grab::Corner(1, 1)));
        assert_eq!(pick(&l, egui::pos2(500.0, 172.0)), Some(Grab::Rotate));
        assert_eq!(pick(&l, egui::pos2(520.0, 260.0)), Some(Grab::All));
        assert_eq!(pick(&l, egui::pos2(800.0, 260.0)), None);
    }
}
