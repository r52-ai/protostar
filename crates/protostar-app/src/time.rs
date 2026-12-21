// SPDX-License-Identifier: MIT OR Apache-2.0
//! What the viewer's ruler and the timeline share (ui-design.md, Viewer
//! and Timeline): the frames laid along a line, a key's shape, and the
//! ruler, which scrubs the one playhead and holds the play range.

use egui::{Color32, CursorIcon, Painter, Pos2, Rangef, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use protostar_graph::value::{Interp, Key, SAME_FRAME};
use protostar_graph::{Comp, Id, Node, ParamValue};

use crate::ask::Ask;
use crate::theme::{self, token};

/// Frames along a line. A frame has a width: it sits in the middle of its
/// own, so a one-frame bar can be seen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axis {
    /// The line, in points.
    pub x: Rangef,
    /// What its ends show: the first frame's start and the last's end.
    pub from: f64,
    pub to: f64,
}

impl Axis {
    /// All of `first` to `last`.
    #[must_use]
    pub fn over(x: Rangef, first: i64, last: i64) -> Self {
        Self { x, from: first as f64, to: (last.max(first) + 1) as f64 }
    }

    /// Points per frame.
    #[must_use]
    pub fn step(&self) -> f32 {
        (f64::from(self.x.span()) / (self.to - self.from).max(1e-6)) as f32
    }

    /// The middle of `frame`.
    #[must_use]
    pub fn at(&self, frame: f64) -> f32 {
        self.start(frame + 0.5)
    }

    /// Where `frame` starts.
    #[must_use]
    pub fn start(&self, frame: f64) -> f32 {
        self.x.min + ((frame - self.from) / (self.to - self.from) * f64::from(self.x.span())) as f32
    }

    /// The frame whose middle is at `x`; between two it is a fraction.
    #[must_use]
    pub fn frame(&self, x: f32) -> f64 {
        self.from + f64::from(x - self.x.min) / f64::from(self.x.span()) * (self.to - self.from) - 0.5
    }

    /// Every how many frames a number has room.
    #[must_use]
    pub fn every(&self) -> i64 {
        let room = 48.0 / f64::from(self.step());
        let mut k = 1;
        loop {
            for m in [1, 2, 5] {
                if (m * k) as f64 >= room {
                    return m * k;
                }
            }
            k *= 10;
        }
    }

    /// Which numbers show in `x`, and where their middles are: none over
    /// `tag`, over another or past an end.
    #[must_use]
    pub fn numbers(&self, x: Rangef, tag: Rangef) -> Vec<(i64, f32)> {
        /// A digit's width at the numbers' size, rounded up.
        const DIGIT: f32 = 6.1;
        let every = self.every();
        let mut f = (self.from.ceil() as i64).div_euclid(every) * every;
        let mut free = x.min;
        let mut out = Vec::new();
        while (f as f64) < self.to {
            let c = self.at(f as f64);
            let half = f.to_string().len() as f32 * DIGIT / 2.0;
            let (l, r) = (c - half, c + half);
            let clear = r + 3.0 < tag.min || l - 3.0 > tag.max;
            if f as f64 >= self.from && l >= free && r <= x.max && clear {
                out.push((f, c));
                free = r + 4.0;
            }
            f += every;
        }
        out
    }

    /// The ticks, and the numbers clear of `tag`.
    pub fn ticks(&self, p: &Painter, rect: Rect, tag: Rangef) {
        let every = self.every();
        let small = if every >= 10 { every / 5 } else { 1 };
        let mut f = (self.from.ceil() as i64).div_euclid(small) * small;
        while (f as f64) < self.to {
            let x = self.at(f as f64);
            if rect.x_range().contains(x) && f as f64 >= self.from {
                let numbered = f.rem_euclid(every) == 0;
                let h = if numbered { 8.0 } else { 4.0 };
                p.vline(x, (rect.max.y - h)..=rect.max.y, Stroke::new(1.0, token::LINE));
            }
            f += small;
        }
        for (f, x) in self.numbers(rect.x_range(), tag) {
            let at = pos2(x, rect.min.y + 1.0);
            p.text(at, egui::Align2::CENTER_TOP, f, egui::FontId::monospace(10.0), token::MUTED);
        }
    }
}

/// A key as a view draws it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub id: Id,
    pub frame: f64,
    pub incoming: Interp,
    pub outgoing: Interp,
}

impl Mark {
    #[must_use]
    pub fn of(k: &Key) -> Self {
        Self { id: k.id, frame: k.frame, incoming: k.in_interp, outgoing: k.out_interp }
    }
}

/// `node`'s own keys, or for a group those of every node in it.
#[must_use]
pub fn marks(node: &Node) -> Vec<Mark> {
    let mut out: Vec<Mark> = node.params.values().flat_map(ParamValue::keys).map(Mark::of).collect();
    if let Some(g) = &node.graph {
        out.extend(g.nodes.values().flat_map(marks));
    }
    out
}

/// The marks of several nodes.
#[must_use]
pub fn marks_of(comp: &Comp, nodes: &[Id]) -> Vec<Mark> {
    nodes.iter().filter_map(|id| comp.node(*id)).flat_map(marks).collect()
}

/// The nearest key after (`step` 1) or before (-1) `frame`.
#[must_use]
pub fn next_key(marks: &[Mark], frame: f64, step: i64) -> Option<f64> {
    let frames = marks.iter().map(|m| m.frame);
    if step > 0 {
        frames.filter(|f| *f > frame + SAME_FRAME).min_by(f64::total_cmp)
    } else {
        frames.filter(|f| *f < frame - SAME_FRAME).max_by(f64::total_cmp)
    }
}

/// A key's shape (r52 `ux/keyframes.md`): ◆ linear, ⧗ ease, ■ hold, ●
/// smooth, each side its own half.
pub fn draw_key(p: &Painter, c: Pos2, r: f32, incoming: Interp, outgoing: Interp, fill: Color32, edge: Stroke) {
    for (interp, side) in [(incoming, -1.0), (outgoing, 1.0)] {
        let at = |x: f32, y: f32| c + vec2(x * side * r, y * r);
        let halves: Vec<Vec<Pos2>> = match (interp, side < 0.0) {
            // Arriving, a hold is a line (data model).
            (Interp::Linear, _) | (Interp::Hold, true) => vec![vec![at(0.0, -1.0), at(1.0, 0.0), at(0.0, 1.0)]],
            (Interp::Hold, false) => vec![vec![at(0.0, -0.85), at(0.85, -0.85), at(0.85, 0.85), at(0.0, 0.85)]],
            (Interp::Ease, _) => {
                [-1.0, 1.0].map(|y| vec![at(0.0, y * 0.95), at(0.9, y * 0.95), at(0.2, 0.0), at(0.0, 0.0)]).to_vec()
            }
            (Interp::Smooth, _) => {
                let arc = (0..=8).map(|k| (k as f32 / 8.0 * std::f32::consts::PI).sin_cos());
                vec![arc.map(|(s, c)| at(s * 0.9, -c * 0.9)).collect()]
            }
        };
        for h in halves {
            p.add(Shape::convex_polygon(h, fill, Stroke::NONE));
        }
    }
    if edge != Stroke::NONE {
        p.circle_stroke(c, r + 2.0, edge);
    }
}

/// The frames the ruler shows and what is on them.
#[derive(Clone, Copy, Debug)]
pub struct RulerScene<'a> {
    pub axis: Axis,
    /// The comp's frames.
    pub first: i64,
    pub last: i64,
    /// The play range.
    pub range: [i64; 2],
    pub frame: f64,
    pub marks: &'a [Mark],
    /// The frames playback holds, in order.
    pub kept: &'a [i64],
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
    Head,
    In,
    Out,
}

/// A ruler: press or drag it to move the playhead; its two brackets are the
/// play range.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ruler {
    grab: Option<Grab>,
}

/// A ruler's height.
pub const RULER: f32 = 30.0;

impl Ruler {
    pub fn ui(&mut self, ui: &Ui, rect: Rect, name: &str, scene: &RulerScene<'_>) -> Vec<Ask> {
        let mut asks = Vec::new();
        let a = &scene.axis;
        let p = ui.painter_at(rect);
        let r = ui.interact(rect, ui.scope_id().with(name), Sense::click_and_drag());
        r.widget_info(|| egui::WidgetInfo::slider(true, scene.frame, name));
        p.rect_filled(rect, 0.0, token::SURFACE_1);

        // The brackets, along the lower edge.
        let [first, last] = scene.range;
        let (l, e) = (a.start(first as f64), a.start((last + 1) as f64));
        let low = rect.max.y - 10.0;
        let near = |q: Pos2| {
            if q.y < low - 2.0 {
                Grab::Head
            } else if (q.x - l).abs() <= 6.0 {
                Grab::In
            } else if (q.x - e).abs() <= 6.0 {
                Grab::Out
            } else {
                Grab::Head
            }
        };
        let (pressed, down, at) =
            ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.interact_pos()));
        if pressed
            && r.is_pointer_button_down_on()
            && let Some(q) = at
        {
            self.grab = Some(near(q));
        }
        if let (Some(g), Some(q)) = (self.grab, at) {
            let f = a.frame(q.x);
            match g {
                Grab::Head => {
                    let f = f.round().clamp(scene.first as f64, scene.last as f64);
                    if f != scene.frame {
                        asks.push(Ask::Frame(f));
                    }
                }
                Grab::In => {
                    let f = ((f + 0.5).round() as i64).clamp(scene.first, last);
                    if f != first {
                        asks.push(Ask::Range([f, last]));
                    }
                }
                Grab::Out => {
                    let f = ((f - 0.5).round() as i64).clamp(first, scene.last);
                    if f != last {
                        asks.push(Ask::Range([first, f]));
                    }
                }
            }
        }
        if !down {
            self.grab = None;
        }
        let says = match r.hover_pos().map(near) {
            Some(Grab::In) => {
                Some(format!("In: playback starts at frame {first}. Drag it, or press I at the playhead."))
            }
            Some(Grab::Out) => {
                Some(format!("Out: playback ends at frame {last}. Drag it, or press O at the playhead."))
            }
            _ => None,
        };
        if let Some(says) = says {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            r.on_hover_text(says);
        }

        // Outside the range is darker; frames held for playback have a line.
        for side in [Rect::everything_left_of(l), Rect::everything_right_of(e)] {
            p.rect_filled(side.intersect(rect), 0.0, token::BG);
        }
        // The playhead's tag first: the numbers keep clear of it.
        let x = a.at(scene.frame);
        let g = p.layout_no_wrap(format!("{}", scene.frame), theme::mono(), token::BG);
        let half = g.size().x / 2.0 + 3.0;
        let c = x.clamp(rect.min.x + half, (rect.max.x - half).max(rect.min.x + half));
        a.ticks(&p, rect, Rangef::new(c - half, c + half));
        for f in scene.kept {
            let x = Rangef::new(a.start(*f as f64), a.start((*f + 1) as f64));
            p.hline(x, rect.max.y - 1.0, Stroke::new(2.0, token::OK));
        }
        for (x, dir) in [(l, 1.0), (e, -1.0)] {
            let x = x + dir;
            let s = Stroke::new(2.0, token::MUTED);
            p.line_segment([pos2(x, low), pos2(x, rect.max.y)], s);
            p.line_segment([pos2(x, rect.max.y - 1.0), pos2(x + dir * 4.0, rect.max.y - 1.0)], s);
        }
        for m in scene.marks {
            let c = pos2(a.at(m.frame), rect.max.y - 8.0);
            draw_key(&p, c, 4.0, m.incoming, m.outgoing, token::ACCENT, Stroke::NONE);
        }
        // The playhead: a line, with its frame on it.
        p.vline(x, rect.y_range(), Stroke::new(1.0, token::ACCENT));
        let tag = Rect::from_min_max(pos2(c - half, rect.min.y), pos2(c + half, rect.min.y + g.size().y));
        p.rect_filled(tag, 2.0, token::ACCENT);
        p.galley(tag.min + vec2(3.0, 0.0), g, token::BG);
        asks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axis() -> Axis {
        Axis::over(Rangef::new(100.0, 340.0), 1001, 1024)
    }

    #[test]
    fn frames_sit_in_the_middle_of_their_own_width() {
        let a = axis();
        assert_eq!(a.step(), 10.0);
        assert_eq!((a.start(1001.0), a.at(1001.0), a.at(1024.0)), (100.0, 105.0, 335.0));
        assert!((a.frame(a.at(1012.5)) - 1012.5).abs() < 1e-4);
        assert_eq!(a.frame(101.0).round(), 1001.0, "anywhere in a frame's width is that frame");
    }

    #[test]
    fn numbers_have_room() {
        let a = axis();
        assert_eq!(a.every(), 5);
        assert_eq!(Axis::over(a.x, 1, 2400).every(), 500);
        assert_eq!(Axis::over(a.x, 1, 4).every(), 1);
    }

    #[test]
    fn numbers_keep_clear_of_the_playhead_and_the_ends() {
        // The frames of the reviewed comp, at each of their playheads.
        let a = Axis::over(Rangef::new(0.0, 630.0), 1075, 1300);
        for f in 1075..=1300 {
            let c = a.at(f64::from(f)).clamp(18.0, 612.0);
            let tag = Rangef::new(c - 18.0, c + 18.0);
            let shown = a.numbers(a.x, tag);
            assert!(shown.len() >= 8, "{f}: {shown:?}");
            let mut last = 0.0;
            for (n, x) in shown {
                let (l, r) = (x - 12.2, x + 12.2);
                assert!(l >= last && r <= 630.0, "{f}: {n}");
                assert!(r < tag.min || l > tag.max, "{f}: {n} is under the playhead");
                last = r;
            }
        }
    }

    #[test]
    fn the_next_key_either_way() {
        let id: Id = serde_json::from_value(serde_json::json!("k_000001")).unwrap();
        let m = |f| Mark { id, frame: f, incoming: Interp::Linear, outgoing: Interp::Linear };
        let all = [m(10.0), m(4.0), m(7.5)];
        assert_eq!(next_key(&all, 4.0, 1), Some(7.5));
        assert_eq!(next_key(&all, 9.0, -1), Some(7.5));
        assert_eq!(next_key(&all, 10.0, 1), None);
    }
}
