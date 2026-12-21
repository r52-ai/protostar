// SPDX-License-Identifier: MIT OR Apache-2.0
//! The curve editor (ui-design.md, Timeline): the Curves half of the
//! timeline. Each number of an animated value is a curve over the frames;
//! its keys drag in time and value, and an eased side has a handle for its
//! speed and influence.
//!
//! A key covers every component of its value, and shares one ease (r52
//! `ux/keyframes.md`), so dragging one component's point up moves that
//! component only, and dragging it along moves the key.

use egui::{Align2, Color32, CursorIcon, FontId, PointerButton, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use protostar_graph::value::{Ease, Interp, Key, MIN_INFLUENCE};
use protostar_graph::{Comp, Id, ParamValue, Plain};
use serde_json::json;

use crate::ask::Ask;
use crate::fields::show_number;
use crate::overlay::{PICK, readout};
use crate::theme::token;
use crate::time::{Axis, draw_key};

/// One number of an animated value.
#[derive(Clone, Debug)]
pub struct Curve<'a> {
    pub node: Id,
    pub param: &'a str,
    pub value: &'a ParamValue,
    /// The component with keys of its own, when the value is split.
    pub part: Option<usize>,
    /// Which number of each key's value.
    pub component: usize,
    pub label: String,
    /// The same, to be read: `Merge3 · Mix`.
    pub title: String,
    pub colour: Color32,
}

impl Curve<'_> {
    fn own(&self) -> &ParamValue {
        match (self.value, self.part) {
            (ParamValue::Split(parts), Some(i)) => &parts[i],
            (v, _) => v,
        }
    }

    fn keys(&self) -> &[Key] {
        match self.own() {
            ParamValue::Keys(k) => k,
            _ => &[],
        }
    }

    fn of(&self, v: &Plain) -> Option<f64> {
        v.numbers()?.get(self.component).copied()
    }

    fn at(&self, frame: f64) -> Option<f64> {
        self.of(&self.own().at(frame)?)
    }
}

const COMPONENTS: [(&str, Color32); 4] = [
    ("x", Color32::from_rgb(0xE5, 0x6B, 0x6F)),
    ("y", Color32::from_rgb(0x7F, 0xC8, 0x7A)),
    ("z", Color32::from_rgb(0x6F, 0x9B, 0xE8)),
    ("w", Color32::from_rgb(0xC9, 0xC5, 0xBC)),
];

/// The curves of `nodes`: every animated value made of numbers. Roto's
/// shapes, and values that hold, have none.
#[must_use]
pub fn curves<'a>(comp: &'a Comp, nodes: &[Id]) -> Vec<Curve<'a>> {
    let mut out = Vec::new();
    for id in nodes {
        let Some(n) = comp.node(*id) else { continue };
        for (param, value) in &n.params {
            let mut add = |part: Option<usize>, component: usize, name: Option<usize>| {
                let (suffix, colour) = name.map_or((String::new(), token::ACCENT), |i| {
                    let (s, c) = COMPONENTS[i.min(3)];
                    (format!(".{s}"), c)
                });
                let label = format!("{}.{param}{suffix}", n.name);
                let end = suffix.trim_start_matches('.').to_uppercase();
                let title = format!("{} · {} {end}", n.name, crate::props::humanize(param)).trim_end().to_owned();
                out.push(Curve { node: *id, param, value, part, component, label, title, colour });
            };
            match value {
                ParamValue::Keys(keys) => {
                    let len = keys.first().and_then(|k| k.value.numbers()).map_or(0, |v| v.len());
                    (0..len).for_each(|c| add(None, c, (len > 1).then_some(c)));
                }
                ParamValue::Split(parts) => {
                    for (i, p) in parts.iter().enumerate() {
                        if matches!(p, ParamValue::Keys(_)) {
                            add(Some(i), 0, Some(i));
                        }
                    }
                }
                ParamValue::Const(_) | ParamValue::Expr(_) => {}
            }
        }
    }
    out
}

/// `value` with each of its keys changed by `f`.
#[must_use]
pub fn edit_keys(value: &ParamValue, f: &mut dyn FnMut(&mut Key)) -> ParamValue {
    match value {
        ParamValue::Keys(keys) => {
            let mut keys = keys.clone();
            keys.iter_mut().for_each(f);
            ParamValue::Keys(keys)
        }
        ParamValue::Split(parts) => ParamValue::Split(parts.iter().map(|p| edit_keys(p, f)).collect()),
        v => v.clone(),
    }
}

/// `v` with its number `c` set to `x`.
fn with_number(v: &Plain, c: usize, x: f64) -> Plain {
    match v {
        Plain::Int(_) => Plain::Int(x.round() as i64),
        Plain::List(items) => Plain::List(
            items.iter().enumerate().map(|(i, p)| if i == c { with_number(p, 0, x) } else { p.clone() }).collect(),
        ),
        _ => Plain::Float(x),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Key(Id),
    /// The handle of a key's side: arriving or leaving.
    Arrive(Id),
    Leave(Id),
}

#[derive(Clone, Debug)]
struct Drag {
    part: Part,
    node: Id,
    param: String,
    component: usize,
    from: [f64; 2],
    /// The grabbed key as it was.
    at: [f64; 2],
    /// The frames to the keys before and after it.
    sides: [f64; 2],
    /// Every value with a picked key, as it was.
    start: Vec<(Id, String, ParamValue)>,
}

#[derive(Debug, Default)]
pub struct CurveView {
    /// The values the plot's bottom and top show; `None` fits the curves.
    pub range: Option<[f64; 2]>,
    /// Where each curve's keys last drew, by its label, and the picked
    /// keys' handles: for tests.
    pub spots: Vec<(String, Pos2)>,
    pub handles: Vec<(String, Pos2)>,
    drag: Option<Drag>,
}

/// What the plot reads.
#[derive(Clone, Copy, Debug)]
pub struct CurveScene<'a> {
    pub curves: &'a [Curve<'a>],
    pub axis: Axis,
    pub snap: bool,
    /// The value being animated: its curve stands out from the others.
    pub active: Option<(Id, &'a str)>,
}

impl CurveScene<'_> {
    /// How strongly a curve is drawn.
    fn strength(&self, c: &Curve<'_>) -> f32 {
        let of = |c: &Curve<'_>| self.active == Some((c.node, c.param));
        if of(c) || !self.curves.iter().any(of) { 1.0 } else { 0.35 }
    }
}

/// The values that fit every curve in view, with room round them.
fn fit(scene: &CurveScene<'_>) -> [f64; 2] {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    let a = scene.axis;
    for c in scene.curves {
        let samples = (0..=64).map(|i| a.from + (a.to - a.from) * f64::from(i) / 64.0);
        let values = samples.filter_map(|f| c.at(f)).chain(c.keys().iter().filter_map(|k| c.of(&k.value)));
        for v in values {
            (lo, hi) = (lo.min(v), hi.max(v));
        }
    }
    if !lo.is_finite() {
        return [0.0, 1.0];
    }
    let room = if hi - lo < 1e-6 { 0.5_f64.max(hi.abs() * 0.1) } else { (hi - lo) * 0.12 };
    [lo - room, hi + room]
}

impl CurveView {
    /// Draws the plot in `rect` and edits `picked`, the picked keys.
    #[allow(clippy::too_many_lines)]
    pub fn ui(&mut self, ui: &Ui, rect: Rect, scene: &CurveScene<'_>, picked: &mut Vec<Id>) -> Vec<Ask> {
        let mut asks = Vec::new();
        let p = ui.painter_at(rect);
        let a = scene.axis;
        if self.drag.is_none() && self.range.is_none_or(|[lo, hi]| !(lo.is_finite() && hi > lo)) {
            self.range = None;
        }
        let range = self.range.unwrap_or_else(|| fit(scene));
        let [lo, hi] = range;
        let y = |v: f64| rect.max.y - ((v - lo) / (hi - lo) * f64::from(rect.height())) as f32;
        let value = |y: f32| lo + f64::from(rect.max.y - y) / f64::from(rect.height()) * (hi - lo);

        // The values' lines.
        let step = nice((hi - lo) / f64::from((rect.height() / 36.0).max(1.0)));
        let mut v = (lo / step).ceil() * step;
        while v < hi {
            p.hline(rect.x_range(), y(v), Stroke::new(1.0, token::SURFACE_2));
            let at = pos2(rect.min.x + 4.0, y(v) - 1.0);
            p.text(at, Align2::LEFT_BOTTOM, show_number(v, 4), FontId::monospace(10.0), token::MUTED);
            v += step;
        }

        let back = ui.interact(rect, ui.scope_id().with("curves"), Sense::click_and_drag());
        let (pointer, scroll, mods, pan) = ui.input(|i| {
            let pan = if i.pointer.middle_down() { i.pointer.delta() } else { egui::Vec2::ZERO };
            (i.pointer.interact_pos(), i.smooth_scroll_delta.y, i.modifiers, pan)
        });
        let over = ui.rect_contains_pointer(rect);
        if let Some(q) = pointer.filter(|_| over)
            && scroll != 0.0
            && !mods.command
            && !mods.shift
        {
            // The wheel zooms the values about the pointer.
            let (at, k) = (value(q.y), f64::from((-scroll / 400.0).exp()));
            self.range = Some([at + (lo - at) * k, at + (hi - at) * k]);
        }
        if over && pan.y != 0.0 {
            let d = f64::from(pan.y / rect.height()) * (hi - lo);
            self.range = Some([lo + d, hi + d]);
        }

        // The handles of picked keys, then the keys: where each is.
        let mut spots: Vec<(Part, usize, Pos2)> = Vec::new();
        for (n, c) in scene.curves.iter().enumerate() {
            let keys = c.keys();
            let mut pts = Vec::new();
            let mut x = rect.min.x;
            while x <= rect.max.x + 2.0 {
                let f = a.frame(x);
                if let Some(v) = c.at(f) {
                    pts.push(pos2(x, y(v)));
                }
                x += 2.0;
            }
            let ink = c.colour.gamma_multiply(scene.strength(c));
            p.add(Shape::line(pts, Stroke::new(if scene.strength(c) < 1.0 { 1.0 } else { 2.0 }, ink)));
            for (i, k) in keys.iter().enumerate() {
                let Some(v) = c.of(&k.value) else { continue };
                let at = pos2(a.at(k.frame), y(v));
                if picked.contains(&k.id) {
                    let handle = |ease: Option<Ease>, len: f64| {
                        let e = ease.unwrap_or_default();
                        let df = e.influence.clamp(MIN_INFLUENCE, 1.0) * len;
                        pos2(a.at(k.frame + df), y(v + e.speed * df))
                    };
                    let mut side = |part: Part, end: Pos2| {
                        p.line_segment([at, end], Stroke::new(1.0, token::ACCENT));
                        p.circle(end, 3.0, token::SURFACE_1, Stroke::new(1.0, token::ACCENT));
                        spots.insert(0, (part, n, end));
                    };
                    if k.in_interp == Interp::Ease && i > 0 {
                        side(Part::Arrive(k.id), handle(k.ease_in, keys[i - 1].frame - k.frame));
                    }
                    if k.out_interp == Interp::Ease && i + 1 < keys.len() {
                        side(Part::Leave(k.id), handle(k.ease_out, keys[i + 1].frame - k.frame));
                    }
                }
                let on = picked.contains(&k.id);
                let edge = if on { Stroke::new(1.0, token::ACCENT) } else { Stroke::NONE };
                draw_key(&p, at, 5.0, k.in_interp, k.out_interp, if on { token::ACCENT } else { ink }, edge);
                if on {
                    // Its value, beside it.
                    let font = FontId::monospace(11.0);
                    // Above it, or under it at the top.
                    let (by, side) = if at.y - 22.0 < p.clip_rect().min.y {
                        (vec2(10.0, 8.0), Align2::LEFT_TOP)
                    } else {
                        (vec2(10.0, -8.0), Align2::LEFT_BOTTOM)
                    };
                    p.text(at + by, side, show_number(v, 3), font, token::TEXT);
                }
                spots.push((Part::Key(k.id), n, at));
            }
        }
        let named = |keys: bool| {
            let of = spots.iter().filter(move |(p, ..)| matches!(p, Part::Key(_)) == keys);
            of.map(|(_, n, at)| (scene.curves[*n].label.clone(), *at)).collect()
        };
        (self.spots, self.handles) = (named(true), named(false));
        let hit = |q: Pos2| {
            let near = spots.iter().filter(|(_, _, at)| at.distance(q) <= PICK);
            near.min_by(|x, y| x.2.distance(q).total_cmp(&y.2.distance(q))).copied()
        };
        if pointer.is_some_and(|q| over && hit(q).is_some()) {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }

        if back.clicked()
            && let Some(q) = pointer
        {
            match hit(q) {
                Some((Part::Key(id), ..)) if mods.shift => {
                    if let Some(i) = picked.iter().position(|k| *k == id) {
                        picked.remove(i);
                    } else {
                        picked.push(id);
                    }
                }
                Some((Part::Key(id), ..)) => *picked = vec![id],
                Some(_) => {}
                None => picked.clear(),
            }
        }
        if back.drag_started_by(PointerButton::Primary)
            && let Some(q) = ui.input(|i| i.pointer.press_origin())
            && let Some((part, n, _)) = hit(q)
        {
            let (Part::Key(id) | Part::Arrive(id) | Part::Leave(id)) = part;
            if !picked.contains(&id) {
                *picked = vec![id];
            }
            let c = &scene.curves[n];
            let i = c.keys().iter().position(|k| k.id == id).unwrap_or(0);
            let k = &c.keys()[i];
            let gap = |j: Option<usize>| j.and_then(|j| c.keys().get(j)).map_or(1.0, |o| (o.frame - k.frame).abs());
            let mut start: Vec<(Id, String, ParamValue)> = Vec::new();
            for o in scene.curves {
                let has = o.value.keys().iter().any(|k| picked.contains(&k.id));
                if has && !start.iter().any(|(n, q, _)| *n == o.node && q == o.param) {
                    start.push((o.node, o.param.to_owned(), o.value.clone()));
                }
            }
            self.range = Some(range);
            self.drag = Some(Drag {
                part,
                node: c.node,
                param: c.param.to_owned(),
                component: c.component,
                from: [a.frame(q.x), value(q.y)],
                at: [k.frame, c.of(&k.value).unwrap_or(0.0)],
                sides: [gap(i.checked_sub(1)), gap(Some(i + 1))],
                start,
            });
        }
        if let (Some(d), Some(q)) = (&self.drag, pointer)
            && back.dragged()
        {
            let to = [a.frame(q.x), value(q.y)];
            let (next, says) = dragged(d, to, picked, scene.snap, mods.shift);
            let set =
                |(n, p, v): &(Id, String, ParamValue)| json!({"cmd": "param.set", "node": n, "param": p, "value": v});
            asks.push(Ask::Redrag {
                what: match d.part {
                    Part::Key(_) => "Move keys".into(),
                    _ => "Shape an ease".into(),
                },
                requests: next.iter().zip(&d.start).filter(|(n, s)| n.2 != s.2).map(|(n, _)| set(n)).collect(),
            });
            readout(&p, q, says);
        }
        if !ui.input(|i| i.pointer.any_down()) {
            self.drag = None;
        }
        asks
    }
}

/// The values with what `d` drags taken to `to` (frame, value), and what to
/// say beside the pointer. `straight` moves along one way only.
fn dragged(
    d: &Drag,
    to: [f64; 2],
    picked: &[Id],
    snap: bool,
    straight: bool,
) -> (Vec<(Id, String, ParamValue)>, String) {
    let mut by = [to[0] - d.from[0], to[1] - d.from[1]];
    match d.part {
        Part::Key(_) => {
            if straight {
                // Along when the pointer has gone further than half a frame
                // and no value to speak of; the bigger move wins.
                if by[0].abs() >= 0.5 { by[1] = 0.0 } else { by[0] = 0.0 }
            }
            if snap {
                by[0] = (d.at[0] + by[0]).round() - d.at[0];
            }
            let next = d.start.iter().map(|(node, param, v)| {
                let this = *node == d.node && *param == d.param;
                let v = edit_keys(v, &mut |k| {
                    if !picked.contains(&k.id) {
                        return;
                    }
                    k.frame += by[0];
                    if this && let Some(x) = k.value.numbers().and_then(|n| n.get(d.component).copied()) {
                        k.value = with_number(&k.value, d.component, tidy(x + by[1]));
                    }
                });
                (*node, param.clone(), v)
            });
            let says = format!("{}  {}", show_number(d.at[0] + by[0], 2), show_number(tidy(d.at[1] + by[1]), 4));
            (next.collect(), says)
        }
        Part::Arrive(id) | Part::Leave(id) => {
            let leaving = matches!(d.part, Part::Leave(_));
            let len = d.sides[usize::from(leaving)].max(1e-6);
            // How far the handle is from its key, in frames, the key's way.
            let run = if leaving { to[0] - d.at[0] } else { d.at[0] - to[0] };
            let influence = (run / len).clamp(MIN_INFLUENCE, 1.0);
            let rise = if leaving { to[1] - d.at[1] } else { d.at[1] - to[1] };
            let speed = if straight { 0.0 } else { rise / (influence * len) };
            let ease = Ease { influence: (influence * 1e4).round() / 1e4, speed: tidy(speed) };
            let next = d.start.iter().map(|(node, param, v)| {
                let v = edit_keys(v, &mut |k| {
                    if k.id == id {
                        *(if leaving { &mut k.ease_out } else { &mut k.ease_in }) = Some(ease);
                    }
                });
                (*node, param.clone(), v)
            });
            let says = format!("{:.0}%  {} a frame", ease.influence * 100.0, show_number(ease.speed, 4));
            (next.collect(), says)
        }
    }
}

/// Four figures after the point, as the fields round.
fn tidy(v: f64) -> f64 {
    (v * 1e4).round() / 1e4 + 0.0
}

/// 1, 2 or 5 times a power of ten, at least `v`.
fn nice(v: f64) -> f64 {
    let k = 10f64.powf(v.abs().max(1e-9).log10().floor());
    [1.0, 2.0, 5.0, 10.0].map(|m| m * k).into_iter().find(|s| *s >= v).unwrap_or(10.0 * k)
}

/// The small curve of one value, over the comp's frames: its keys and the
/// frame shown, which a click or a drag moves. `curves` are that value's.
pub fn small(ui: &Ui, rect: Rect, curves: &[Curve<'_>], frames: [i64; 2], frame: f64) -> Option<Ask> {
    // Numbers that go the same way are one line, and one that stays put
    // says nothing beside one that moves.
    let samples = |c: &Curve<'_>| c.keys().iter().filter_map(|k| c.of(&k.value)).collect::<Vec<_>>();
    let moves = |c: &Curve<'_>| samples(c).windows(2).any(|w| (w[0] - w[1]).abs() > 1e-9);
    let any = curves.iter().any(moves);
    let mut shown: Vec<Curve<'_>> = Vec::new();
    for c in curves.iter().filter(|c| moves(c) || !any) {
        let twin = |o: &&mut Curve<'_>| std::ptr::eq(o.own(), c.own()) && samples(o) == samples(c);
        match shown.iter_mut().find(twin) {
            Some(o) => o.colour = token::ACCENT,
            None => shown.push(c.clone()),
        }
    }
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 4.0, token::BG);
    let axis = Axis::over(rect.shrink2(vec2(6.0, 0.0)).x_range(), frames[0], frames[1]);
    let [lo, hi] = fit(&CurveScene { curves: &shown, axis, snap: true, active: None });
    let y = |v: f64| rect.max.y - ((v - lo) / (hi - lo) * f64::from(rect.height())) as f32;
    for i in 1..4 {
        p.hline(rect.x_range(), rect.min.y + rect.height() * i as f32 / 4.0, Stroke::new(1.0, token::SURFACE_2));
    }
    for c in &shown {
        let mut pts = Vec::new();
        let mut x = axis.x.min;
        while x <= axis.x.max {
            pts.extend(c.at(axis.frame(x)).map(|v| pos2(x, y(v))));
            x += 2.0;
        }
        p.add(Shape::line(pts, Stroke::new(1.5, c.colour)));
        for k in c.keys() {
            let Some(v) = c.of(&k.value) else { continue };
            let at = pos2(axis.at(k.frame), y(v));
            draw_key(&p, at, 4.0, k.in_interp, k.out_interp, c.colour, Stroke::NONE);
        }
    }
    p.vline(axis.at(frame), rect.y_range(), Stroke::new(1.0, token::ACCENT));
    for c in &shown {
        if let Some(v) = c.at(frame) {
            p.circle(pos2(axis.at(frame), y(v)), 3.0, token::BG, Stroke::new(1.5, token::TEXT));
        }
    }
    let r = ui.interact(rect, ui.scope_id().with("small curve"), Sense::click_and_drag());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Animation curve"));
    let q = r.interact_pointer_pos().filter(|_| r.clicked() || r.dragged())?;
    // Near a key, that key.
    let keys = shown.iter().flat_map(|c| c.keys()).map(|k| k.frame);
    let near = keys.filter(|f| (axis.at(*f) - q.x).abs() < 4.0);
    let near = near.min_by(|a, b| (axis.at(*a) - q.x).abs().total_cmp(&(axis.at(*b) - q.x).abs()));
    let to = near.unwrap_or_else(|| axis.frame(q.x).round().clamp(frames[0] as f64, frames[1] as f64));
    ((to - frame).abs() > 1e-9).then_some(Ask::Frame(to))
}

/// A swatch and name for each curve, for the left column. A click gives the
/// value it is of.
pub fn names(
    ui: &Ui,
    rect: Rect,
    curves: &[Curve<'_>],
    frame: f64,
    active: Option<&(Id, String)>,
) -> Option<(Id, String)> {
    let p = ui.painter_at(rect);
    let mut at = rect.min + vec2(12.0, 8.0);
    let mut picked = None;
    for c in curves {
        let row = Rect::from_min_size(pos2(rect.min.x, at.y - 4.0), vec2(rect.width(), 22.0));
        let on = active.is_some_and(|(n, param)| *n == c.node && param == c.param);
        if on {
            p.rect_filled(row, 0.0, token::SURFACE_2);
            p.rect_filled(row.with_max_x(row.min.x + 3.0), 0.0, token::ACCENT);
        }
        let r = ui.interact(row.intersect(rect), ui.scope_id().with(("curve", &c.label)), Sense::click());
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, format!("{} curve", c.label)));
        if r.clicked() {
            picked = Some((c.node, c.param.to_owned()));
        }
        p.rect_filled(Rect::from_center_size(pos2(at.x + 5.0, row.center().y), vec2(10.0, 3.0)), 1.0, c.colour);
        let v = c.at(frame).map(|v| show_number(v, 3)).unwrap_or_default();
        let right = pos2(rect.max.x - 8.0, row.center().y);
        let end = p.text(right, Align2::RIGHT_CENTER, v, FontId::monospace(11.0), token::MUTED).min.x;
        let name = pos2(at.x + 16.0, row.center().y);
        let ink = if on || r.hovered() { token::TEXT } else { token::MUTED };
        crate::controls::label_at(&p, name, Align2::LEFT_CENTER, &c.title, 12.0, ink, end - name.x - 8.0);
        at.y += 22.0;
    }
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(s: &str) -> Id {
        serde_json::from_value(json!(s)).unwrap()
    }

    fn vec2_keys() -> ParamValue {
        let k = |i: &str, f: f64, v: [f64; 2]| Key::new(id(i), f, Plain::floats(v));
        ParamValue::Keys(vec![k("k_000001", 10.0, [0.0, 5.0]), k("k_000002", 20.0, [1.0, 7.0])])
    }

    fn drag(part: Part) -> Drag {
        Drag {
            part,
            node: id("n_000001"),
            param: "translate".into(),
            component: 1,
            from: [20.0, 7.0],
            at: [20.0, 7.0],
            sides: [10.0, 10.0],
            start: vec![(id("n_000001"), "translate".into(), vec2_keys())],
        }
    }

    #[test]
    fn a_key_drags_in_time_and_its_one_number() {
        let d = drag(Part::Key(id("k_000002")));
        let (next, _) = dragged(&d, [23.4, 9.0], &[id("k_000002")], true, false);
        let keys = next[0].2.keys().into_iter().cloned().collect::<Vec<_>>();
        assert_eq!(keys[1].frame, 23.0, "on a whole frame");
        assert_eq!(keys[1].value, Plain::floats([1.0, 9.0]), "x stays");
        assert_eq!(keys[0].frame, 10.0);
        let (next, _) = dragged(&d, [23.4, 9.0], &[id("k_000002")], false, true);
        let k = next[0].2.keys()[1].clone();
        assert!((k.frame - 23.4).abs() < 1e-9 && k.value == Plain::floats([1.0, 7.0]), "{k:?}");
    }

    #[test]
    fn a_handle_is_an_influence_and_a_speed() {
        // The arriving handle 5 frames before the key and 2 below it: half
        // the 10 frames, rising 0.4 a frame.
        let d = drag(Part::Arrive(id("k_000002")));
        let (next, _) = dragged(&d, [15.0, 5.0], &[id("k_000002")], true, false);
        assert_eq!(next[0].2.keys()[1].ease_in, Some(Ease { influence: 0.5, speed: 0.4 }));
        // Past the key it stops at the shortest handle.
        let (next, _) = dragged(&d, [30.0, 7.0], &[id("k_000002")], true, false);
        assert_eq!(next[0].2.keys()[1].ease_in.unwrap().influence, MIN_INFLUENCE);
    }

    #[test]
    fn steps_are_round_numbers() {
        assert_eq!([0.3, 1.2, 6.0, 40.0].map(nice), [0.5, 2.0, 10.0, 50.0]);
    }

    #[test]
    fn a_whole_number_stays_whole() {
        assert_eq!(with_number(&Plain::Int(3), 0, 4.6), Plain::Int(5));
    }
}
