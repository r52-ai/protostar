// SPDX-License-Identifier: MIT OR Apache-2.0
//! The Roto overlay (ui-design.md, Viewer; ADR 0047): draws the selected
//! Roto's shapes over the image and edits them.
//!
//! **Add shape** places a point with each click, curved when the click is a
//! drag, and closes the shape on its first point or with Enter; each shape
//! closed is one more on the same Roto (ADR 0067). **Edit** drags points,
//! their tangents and their feather points; dragging an outline moves its
//! whole shape.
//!
//! [`RotoTool`] holds which shape is being edited and the outline being
//! drawn, for the viewer and Properties alike. Both ask with an [`Act`], and
//! the app does it, so a shape that is refused is still there to correct.
//!
//! A new shape starts with a key at the playhead, and a move sets another
//! where the playhead is then, as in Nuke (ADR 0054). With **Auto key** off,
//! shapes with no keys stay the same at every frame. What changes a shape's
//! structure, a point or shape added or removed, changes every key alike,
//! because shapes move between two keys only when both have the same
//! points (ADR 0023).

use std::collections::{BTreeMap, BTreeSet};

use egui::{Color32, CursorIcon, Pos2, Rect, Sense, Shape as Mark, Stroke, StrokeKind, Ui, Vec2};
use protostar_graph::shape::{self, FeatherType, Point, Shape};
use protostar_graph::value::{Key, SAME_FRAME};
use protostar_graph::{Id, ParamValue, Plain};
use protostar_nodes::roto::Drawn;
use serde_json::{Value as Json, json};

use crate::ask::Ask;
use crate::controls;
use crate::keys::Action;
use crate::overlay::{P, PICK, View, add, readout, sub};
use crate::theme::{self, token};

// ---- Editing shapes -------------------------------------------------------

/// The fewest points a shape is closed with.
pub const FEWEST: usize = 3;

/// What the artist does with a Roto's shapes, in the viewer or Properties.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// Back to editing the shapes there are.
    Edit,
    /// Start drawing one more.
    Add,
    /// Close the shape being drawn.
    Finish,
    /// Drop the shape being drawn.
    Cancel,
    /// Edit this shape.
    Pick(usize),
    Rename(usize, String),
    Enable(usize, bool),
    Invert(usize, bool),
    Delete(usize),
}

/// The shapes `value` holds at `frame`.
///
/// # Errors
/// Why they can't be read, as a sentence: nothing may be written over them.
pub fn read(value: &ParamValue, frame: f64) -> Result<Vec<Shape>, String> {
    let Some(v) = value.at(frame) else { return Err("An expression gives these shapes.".into()) };
    shape::shapes_at(&v).map_err(|why| format!("These shapes can't be read: the value {why}."))
}

/// The shapes `value` holds at `frame`; none for an expression.
#[must_use]
pub fn shapes_at(value: &ParamValue, frame: f64) -> Vec<Shape> {
    read(value, frame).unwrap_or_default()
}

/// What each shape is called on screen: its name, its number when it has
/// none, and which of several when a name is there more than once.
#[must_use]
pub fn names(shapes: &[Shape]) -> Vec<String> {
    let own = |(i, s): (usize, &Shape)| match s.name.as_deref().map(str::trim) {
        None | Some("") => format!("Shape {}", i + 1),
        Some(n) => n.to_owned(),
    };
    let own: Vec<String> = shapes.iter().enumerate().map(own).collect();
    let many = |n: &String| own.iter().filter(|o| *o == n).count() > 1;
    let nth = |i: usize| own[..=i].iter().filter(|o| **o == own[i]).count();
    own.iter().enumerate().map(|(i, n)| if many(n) { format!("{n} ({})", nth(i)) } else { n.clone() }).collect()
}

/// A name for one more shape that none of these has.
#[must_use]
pub fn free_name(shapes: &[Shape]) -> String {
    let mut n = shapes.len() + 1;
    while shapes.iter().any(|s| s.name.as_deref() == Some(&format!("Shape{n}"))) {
        n += 1;
    }
    format!("Shape{n}")
}

fn plain(shapes: &[Shape]) -> Plain {
    Plain::List(shapes.iter().map(Shape::to_plain).collect())
}

/// The command that gives `node` these shapes at `frame`: with a key there
/// when `auto_key`, or when the shapes have keys already.
#[must_use]
pub fn set_at(node: Id, shapes: &[Shape], frame: f64, auto_key: bool) -> Json {
    let cmd = if auto_key { "key.set" } else { "param.set" };
    json!({"cmd": cmd, "node": node, "param": "shapes", "value": plain(shapes), "frame": frame})
}

/// The command that makes the same change to the shapes at every key.
///
/// # Errors
/// When the keys don't all hold the same shapes, each with the same number
/// of points: a shape is known by its place in the list, so the change might
/// land on another one. Nothing is changed then.
pub fn set_all(node: Id, value: &ParamValue, edit: impl Fn(&mut Vec<Shape>)) -> Result<Json, String> {
    try_set_all(node, value, |shapes| {
        edit(shapes);
        Ok(())
    })
}

/// A structural edit must succeed for every pose before emitting one command.
fn try_set_all(
    node: Id,
    value: &ParamValue,
    edit: impl Fn(&mut Vec<Shape>) -> Result<(), String>,
) -> Result<Json, String> {
    let read = |v: &Plain| shape::shapes(v).map_err(|why| format!("These shapes can't be read: the value {why}."));
    let edited = |mut s: Vec<Shape>| -> Result<Plain, String> {
        edit(&mut s)?;
        Ok(plain(&s))
    };
    let value = match value {
        ParamValue::Const(v) => ParamValue::Const(edited(read(v)?)?),
        ParamValue::Keys(keys) => {
            let all = keys.iter().map(|k| read(&k.value)).collect::<Result<Vec<_>, _>>()?;
            let counts = |s: &[Shape]| s.iter().map(|s| s.points.len()).collect::<Vec<_>>();
            if let Some(i) = all.iter().position(|s| counts(s) != counts(&all[0])) {
                return Err(format!(
                    "The keys at frames {} and {} hold different shapes or points, so this can't be done at every \
                     key. Nothing was changed. Remove one of the two keys first.",
                    keys[0].frame, keys[i].frame
                ));
            }
            let mut next = Vec::with_capacity(keys.len());
            for (key, shapes) in keys.iter().zip(all) {
                let value = edited(shapes).map_err(|why| format!("Frame {}. {why}", key.frame))?;
                next.push(Key { value, ..key.clone() });
            }
            ParamValue::Keys(next)
        }
        ParamValue::Expr(_) | ParamValue::Split(_) => return Err("An expression gives these shapes.".into()),
    };
    Ok(json!({"cmd": "param.set", "node": node, "param": "shapes", "value": value}))
}

/// A shape through `points`, with no feather.
#[must_use]
pub fn new_shape(name: String, points: Vec<Point>) -> Shape {
    let feather_points = points.iter().map(|p| Point { at: [0.0; 2], ..*p }).collect();
    Shape {
        name: Some(name),
        points,
        feather_points,
        feather: 0.0,
        feather_type: FeatherType::default(),
        falloff: 1.0,
        opacity: 1.0,
        invert: false,
        enabled: true,
    }
}

fn lerp(a: P, b: P, t: f64) -> P {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

/// Splits the curve from `a` to `b` at `t` without changing it: the new
/// point, with `a`'s and `b`'s tangents shortened to fit.
fn split(a: &mut Point, b: &mut Point, t: f64) -> Point {
    let (p0, p3) = (a.at, b.at);
    if a.tangent_out == [0.0; 2] && b.tangent_in == [0.0; 2] {
        // A straight side: the new point is a corner on it.
        let s = t * t * (3.0 - 2.0 * t);
        return Point { at: lerp(p0, p3, s), ..Point::default() };
    }
    let (p1, p2) = (add(p0, a.tangent_out), add(p3, b.tangent_in));
    let (q0, q1, q2) = (lerp(p0, p1, t), lerp(p1, p2, t), lerp(p2, p3, t));
    let (r0, r1) = (lerp(q0, q1, t), lerp(q1, q2, t));
    let at = lerp(r0, r1, t);
    a.tangent_out = sub(q0, p0);
    b.tangent_in = sub(q2, p3);
    Point { at, tangent_in: sub(r0, at), tangent_out: sub(r1, at) }
}

/// Adds a point to `s` on the side after point `i`, `t` of the way along,
/// without changing the shape or its feather curve.
pub fn insert_point(s: &mut Shape, i: usize, t: f64) {
    let n = s.points.len();
    if i >= n {
        return;
    }
    let j = (i + 1) % n;
    let (mut a, mut b) = (s.points[i], s.points[j]);
    let at = split(&mut a, &mut b, t);
    // The feather curve is a curve of its own, through the moved points.
    let moved = |p: &Point, f: &Point| Point { at: add(p.at, f.at), ..*f };
    let (mut fa, mut fb) = (moved(&s.points[i], &s.feather_points[i]), moved(&s.points[j], &s.feather_points[j]));
    let f = split(&mut fa, &mut fb, t);
    (s.points[i], s.points[j]) = (a, b);
    s.feather_points[i].tangent_out = fa.tangent_out;
    s.feather_points[j].tangent_in = fb.tangent_in;
    s.points.insert(i + 1, at);
    s.feather_points.insert(i + 1, Point { at: sub(f.at, at.at), ..f });
}

/// Removes points of shape `which`; fewer than three left is no shape, and
/// it goes too.
pub fn remove_points(shapes: &mut Vec<Shape>, which: usize, points: &BTreeSet<usize>) {
    let Some(s) = shapes.get_mut(which) else { return };
    let n = s.points.len();
    for i in points.iter().rev().copied().filter(|i| *i < n) {
        s.points.remove(i);
        s.feather_points.remove(i);
    }
    if s.points.len() < 3 {
        shapes.remove(which);
    }
}

/// Gives point `i` both tangents; its feather point's follow when they were
/// the same.
fn set_tangents(s: &mut Shape, i: usize, tangent_in: P, tangent_out: P) {
    let (p, f) = (&mut s.points[i], &mut s.feather_points[i]);
    let together = f.tangent_in == p.tangent_in && f.tangent_out == p.tangent_out;
    (p.tangent_in, p.tangent_out) = (tangent_in, tangent_out);
    if together {
        (f.tangent_in, f.tangent_out) = (tangent_in, tangent_out);
    }
}

/// Makes points smooth, their tangents along the line between their
/// neighbours, or corners.
pub fn smooth(s: &mut Shape, points: &BTreeSet<usize>, on: bool) {
    let n = s.points.len();
    for i in points.iter().copied().filter(|i| *i < n) {
        let d = sub(s.points[(i + 1) % n].at, s.points[(i + n - 1) % n].at);
        let t = if on { [d[0] / 6.0, d[1] / 6.0] } else { [0.0; 2] };
        set_tangents(s, i, [-t[0], -t[1]], t);
    }
}

/// Where the outline of `s` passes nearest to `p`: the side, how far along
/// it, and the point.
fn nearest(s: &Shape, p: P) -> (usize, f64, P) {
    const STEPS: usize = 32;
    let n = s.points.len();
    let mut best = (0, 0.0, s.points[0].at, f64::INFINITY);
    for i in 0..n {
        let (a, b) = (s.points[i], s.points[(i + 1) % n]);
        let at = |t: f64| split(&mut a.clone(), &mut b.clone(), t).at;
        let mut from = a.at;
        for k in 1..=STEPS {
            let to = at(k as f64 / STEPS as f64);
            let (d, l) = (sub(to, from), sub(p, from));
            let len2 = d[0] * d[0] + d[1] * d[1];
            let u = if len2 > 0.0 { ((l[0] * d[0] + l[1] * d[1]) / len2).clamp(0.0, 1.0) } else { 0.0 };
            let on = lerp(from, to, u);
            let far = (on[0] - p[0]).hypot(on[1] - p[1]);
            if far < best.3 {
                best = (i, (k as f64 - 1.0 + u) / STEPS as f64, on, far);
            }
            from = to;
        }
    }
    (best.0, best.1, best.2)
}

/// Replace a sharp turn between straight sides with a cubic arc. Trim a
/// quarter of the shorter side, so even adjacent selections cannot overlap.
fn arc(a: Point, b: Point, c: Point) -> Result<[Point; 2], String> {
    let controls = [a.tangent_out, b.tangent_in, b.tangent_out, c.tangent_in];
    if controls.iter().any(|v| *v != [0.0; 2]) {
        return Err("Round needs two straight sides. Adjust the curve handles instead.".into());
    }
    let (u, v) = (sub(b.at, a.at), sub(c.at, b.at));
    let (lu, lv) = (u[0].hypot(u[1]), v[0].hypot(v[1]));
    let trim = 0.25 * lu.min(lv);
    if trim < 0.01 {
        return Err("Move coincident points apart before rounding.".into());
    }
    let u = u.map(|x| x / lu);
    let v = v.map(|x| x / lv);
    let dot = u[0] * v[0] + u[1] * v[1];
    if dot.abs() >= 0.999_999 {
        return Err("Round needs a corner between two distinct directions.".into());
    }
    // The usual 4/3 * radius * tan(turn/4), expressed in terms of the trim.
    let cos_half = ((1.0 + dot) * 0.5).sqrt();
    let length = trim * (4.0 / 3.0) * cos_half / (1.0 + cos_half);
    Ok([
        Point { at: sub(b.at, u.map(|x| x * trim)), tangent_out: u.map(|x| x * length), ..Point::default() },
        Point { at: add(b.at, v.map(|x| x * trim)), tangent_in: v.map(|x| -x * length), ..Point::default() },
    ])
}

fn round_corners(sh: &mut Shape, points: &BTreeSet<usize>) -> Result<(), String> {
    let n = sh.points.len();
    let mut main = Vec::with_capacity(n + points.len());
    let mut feather = Vec::with_capacity(n + points.len());
    let edge = |i: usize| {
        let f = sh.feather_points[i];
        Point { at: add(sh.points[i].at, f.at), ..f }
    };
    for i in 0..n {
        if !points.contains(&i) {
            main.push(sh.points[i]);
            feather.push(sh.feather_points[i]);
            continue;
        }
        // Use original neighbours for all selected corners, including the seam.
        let (a, c) = ((i + n - 1) % n, (i + 1) % n);
        let curve = arc(sh.points[a], sh.points[i], sh.points[c])?;
        let band = arc(edge(a), edge(i), edge(c))?;
        for (p, f) in curve.into_iter().zip(band) {
            main.push(p);
            feather.push(Point { at: sub(f.at, p.at), ..f });
        }
    }
    (sh.points, sh.feather_points) = (main, feather);
    Ok(())
}

// ---- The overlay ----------------------------------------------------------

/// What the pointer is over, or drags.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Point(usize, usize),
    /// Alt-drag from the anchor to pull out a pair of opposite handles.
    Bend(usize, usize),
    In(usize, usize),
    Out(usize, usize),
    Feather(usize, usize),
    /// A shape's outline: its side, and how far along it.
    Outline(usize, usize, f64),
    /// Nothing, with Shift: a box to pick points by.
    Box,
}

struct Drag {
    part: Part,
    from: P,
    /// The shapes when it began.
    start: Vec<Shape>,
}

/// What the overlay reads.
#[derive(Clone, Copy, Debug)]
pub struct RotoScene<'a> {
    pub node: Id,
    pub name: &'a str,
    pub value: &'a ParamValue,
    pub frame: f64,
    /// Off while playing: the shapes draw and can't be edited.
    pub editable: bool,
}

/// The shape being edited of each Roto, and the one being drawn.
#[derive(Default)]
pub struct RotoTool {
    /// The Roto in the viewer: the selected one.
    node: Option<Id>,
    /// Auto key is off: shapes with no keys get none from an edit.
    pub no_auto_key: bool,
    /// Drawing a new shape, rather than editing.
    pub draw: bool,
    /// The new shape's points so far.
    pub draft: Vec<Point>,
    /// The frame its first point was placed at, and whether the other
    /// shapes have changed since.
    begun: Option<f64>,
    overtaken: bool,
    /// The shape that was edited before this one was begun.
    before: Option<usize>,
    /// The draft's last point is being placed: its tangents follow the
    /// pointer.
    placing: bool,
    /// The shape being edited, and its picked points.
    pub shape: Option<usize>,
    pub points: BTreeSet<usize>,
    drag: Option<Drag>,
    menu: Option<Part>,
    /// An edit was sent since the last look at the value.
    sent: bool,
    /// The value as last seen, to tell when its shapes change.
    seen: Option<ParamValue>,
    /// What to edit once a change sent has landed: a shape and its points.
    next: Option<(usize, BTreeSet<usize>)>,
    /// The shape edited in each list that a change replaced, for undo.
    memory: Vec<(ParamValue, Option<usize>)>,
    /// The shape last edited of the Rotos not in the viewer.
    others: BTreeMap<Id, usize>,
    /// What to say until the next thing is done.
    says: Option<String>,
    /// Where the tools go: a strip over the image, not on it, so every part
    /// of the picture can be drawn on.
    pub strip: Option<Rect>,
}

impl std::fmt::Debug for RotoTool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RotoTool")
            .field("draw", &self.draw)
            .field("draft", &self.draft.len())
            .field("shape", &self.shape)
            .field("points", &self.points)
            .finish_non_exhaustive()
    }
}

/// How many points each shape has: what makes two lists the same shapes.
fn structure(v: &ParamValue) -> Vec<usize> {
    let first = v.keys().first().map(|k| k.value.clone()).or_else(|| v.at(0.0));
    let points = |s: &Plain| s.get("points").and_then(Plain::as_list).map_or(0, <[Plain]>::len);
    first.as_ref().and_then(Plain::as_list).unwrap_or_default().iter().map(points).collect()
}

impl RotoTool {
    /// Looks at the Roto selected now, its shapes and the frame: the shape
    /// edited stays the same one through undo and others' edits. Called
    /// before the panels draw, so they agree.
    pub fn sync(&mut self, now: Option<(Id, &ParamValue, f64)>) {
        let sent = std::mem::take(&mut self.sent);
        let next = self.next.take();
        let Some((id, value, frame)) = now else {
            if self.node.is_some() {
                self.leave();
            }
            return;
        };
        let n = read(value, frame).map_or(0, |s| s.len());
        if self.node != Some(id) {
            self.leave();
            (self.node, self.shape) = (Some(id), self.others.get(&id).copied().or(n.checked_sub(1)));
            // An empty one is there to be drawn in.
            self.draw = n == 0 && read(value, frame).is_ok();
        } else if let Some(old) = self.seen.take_if(|old| old != value) {
            if !sent {
                // Undone, or another's edit: what was dragged is gone.
                self.drag = None;
            }
            if structure(&old) != structure(value) {
                self.drag = None;
                self.points.clear();
                let was_empty = read(&old, frame).is_ok_and(|s| s.is_empty());
                let was = self.shape.and_then(|s| shapes_at(&old, frame).into_iter().nth(s));
                let same = was.and_then(|w| shapes_at(value, frame).iter().position(|s| *s == w));
                let known = self.memory.iter().rev().find(|(v, _)| v == value).map(|(_, s)| *s);
                self.memory.retain(|(v, _)| *v != old);
                self.memory.push((old, self.shape));
                if self.memory.len() > 64 {
                    self.memory.remove(0);
                }
                if let Some((s, points)) = next {
                    (self.shape, self.points) = (Some(s), points);
                } else if let Some(s) = known.or(same.map(Some)) {
                    self.shape = s;
                }
                if !self.draft.is_empty() {
                    self.overtaken = true;
                } else if n == 0 {
                    self.draw = true;
                } else if was_empty {
                    // It was only drawing because there was nothing to edit.
                    self.draw = false;
                }
            }
        }
        if self.seen.as_ref() != Some(value) {
            self.seen = Some(value.clone());
        }
        self.shape = if n == 0 { None } else { Some(self.shape.map_or(n - 1, |s| s.min(n - 1))) };
        if let Some(s) = self.shape {
            let of = shapes_at(value, frame)[s].points.len();
            self.points.retain(|i| *i < of);
        }
    }

    /// Another node is in the viewer: nothing drawn or picked goes with it.
    fn leave(&mut self) {
        if let Some((id, s)) = self.node.zip(self.shape) {
            self.others.insert(id, s);
        }
        let others = std::mem::take(&mut self.others);
        *self = Self { others, strip: self.strip, no_auto_key: self.no_auto_key, ..Self::default() };
    }

    /// The Roto whose shapes are in the viewer.
    #[must_use]
    pub fn node(&self) -> Option<Id> {
        self.node
    }

    /// The shape being edited of `node`, which has `n`.
    #[must_use]
    pub fn active(&self, node: Id, n: usize) -> Option<usize> {
        let s = if self.node == Some(node) { self.shape } else { self.others.get(&node).copied() };
        n.checked_sub(1).map(|last| s.map_or(last, |s| s.min(last)))
    }

    /// Whether a shape is begun that leaving would lose.
    #[must_use]
    pub fn unfinished(&self) -> bool {
        !self.draft.is_empty()
    }

    /// Edits shape `which` of `node`.
    pub fn pick(&mut self, node: Id, which: usize) {
        if self.node == Some(node) {
            (self.shape, self.draw, self.drag, self.says) = (Some(which), false, None, None);
            self.points.clear();
        } else {
            self.others.insert(node, which);
        }
    }

    /// Begins one more shape; the others stay in view.
    pub fn begin(&mut self) {
        if !self.draw {
            (self.draw, self.before) = (true, self.shape);
        }
        (self.drag, self.menu, self.says) = (None, None, None);
        self.points.clear();
    }

    /// Back to editing, the shape being drawn dropped: the one edited
    /// before it is again.
    pub fn stop_drawing(&mut self) {
        if std::mem::take(&mut self.draw) && self.before.is_some() {
            self.shape = self.before;
        }
        (self.before, self.begun, self.overtaken) = (None, None, false);
        (self.placing, self.says) = (false, None);
        self.draft.clear();
    }

    /// The shape being drawn landed as number `which`.
    pub fn closed(&mut self, which: usize) {
        self.before = None;
        self.stop_drawing();
        self.next = Some((which, BTreeSet::new()));
    }

    /// The request that adds the shape being drawn to `value`, with its name
    /// and its number.
    ///
    /// # Errors
    /// Why it can't be closed yet; the points stay.
    pub fn closing(&self, node: Id, value: &ParamValue, frame: f64) -> Result<(Json, String, usize), String> {
        if self.draft.len() < FEWEST {
            return Err("Place at least three points.".into());
        }
        let frame = self.begun.unwrap_or(frame);
        let shapes = read(value, frame)?;
        let name = free_name(&shapes);
        let made = new_shape(name.clone(), self.draft.iter().map(rounded).collect());
        let request = if value.keys().is_empty() && !self.no_auto_key {
            set_at(node, &[shapes.clone(), vec![made]].concat(), frame, true)
        } else {
            set_all(node, value, |s| s.push(made.clone()))?
        };
        Ok((request, name, shapes.len()))
    }

    /// Says `what` in the strip until the next thing is done.
    pub fn say(&mut self, what: String) {
        self.says = Some(what);
    }

    /// Lets go of what Esc lets go of, the innermost first; false when
    /// there was nothing.
    pub fn cancel(&mut self) -> bool {
        if self.draw {
            self.stop_drawing();
        } else if !self.points.is_empty() {
            self.points.clear();
        } else {
            return false;
        }
        true
    }

    /// Forgets the picked points, so Delete is the graph's again.
    pub fn let_go(&mut self) {
        self.points.clear();
        self.drag = None;
    }

    /// What was being dragged has been changed by another.
    pub fn drop_drag(&mut self) {
        self.drag = None;
    }

    /// Takes the last point back; false when there is none.
    pub fn take_back(&mut self) -> bool {
        self.placing = false;
        self.says = None;
        let took = self.draft.pop().is_some();
        if self.draft.is_empty() {
            (self.begun, self.overtaken) = (None, false);
        }
        took
    }

    /// What Delete removes here: the last point of the shape being drawn, or
    /// the picked points. `None` when it isn't the overlay's; `drawing` says
    /// the keys are the viewer's, so it is while a shape is to be drawn.
    pub fn delete(&mut self, node: Id, value: &ParamValue, drawing: bool) -> Option<Vec<Ask>> {
        if self.node != Some(node) {
            return None;
        }
        if self.take_back() || self.draw && drawing {
            return Some(Vec::new());
        }
        let which = self.shape.filter(|_| !self.points.is_empty())?;
        let points = self.points.clone();
        let left = shapes_at(value, 0.0).get(which).map_or(0, |s| s.points.len().saturating_sub(points.len()));
        let label = if left < FEWEST { "Delete the shape" } else { "Delete points" };
        Some(self.every_key(label, node, value, |s| remove_points(s, which, &points)))
    }

    /// The same change at every key, or why not, said in the strip.
    fn every_key(&mut self, label: &str, node: Id, value: &ParamValue, edit: impl Fn(&mut Vec<Shape>)) -> Vec<Ask> {
        self.all_result(label, node, set_all(node, value, edit))
    }

    fn all_result(&mut self, label: &str, node: Id, result: Result<Json, String>) -> Vec<Ask> {
        match result {
            Ok(request) => {
                (self.sent, self.says) = (true, None);
                vec![Ask::Touched { node, param: "shapes".into() }, together(label, request)]
            }
            Err(why) => {
                self.says = Some(why);
                Vec::new()
            }
        }
    }

    /// How tall the tools' strip is.
    #[must_use]
    pub fn height(&self) -> f32 {
        34.0
    }

    /// What the strip says about what is to be done now.
    #[must_use]
    pub fn hint(&self, shapes: usize) -> String {
        if let Some(s) = &self.says {
            return s.clone();
        }
        match (self.draw, self.draft.len()) {
            (true, 0) => "Click to place points. Drag for a curve.".into(),
            (true, _) if self.overtaken => {
                "The other shapes changed meanwhile; this one is still yours to finish.".into()
            }
            (true, n) if n < FEWEST => format!("{} more to close it.", FEWEST - n),
            (true, _) => "Click the first point, or press Enter, to close it.".into(),
            (false, _) if shapes == 0 => "Add shape draws the first one.".into(),
            (false, _) if !self.points.is_empty() => "Ctrl-drag a point to feather. Alt-drag a handle to split.".into(),
            (false, _) => "Alt-drag a point to curve. Ctrl-drag to feather.".into(),
        }
    }

    /// Draws the shapes over the image and handles the pointer. Called after
    /// the viewer's own pointer handling, so the handles take drags before
    /// the viewer pans.
    pub fn show(&mut self, ui: &mut Ui, painter: &egui::Painter, view: &View, scene: &RotoScene<'_>) -> Vec<Ask> {
        let mut asks = Vec::new();
        if self.node != Some(scene.node) {
            return asks; // selected just now
        }
        let Ok(shapes) = read(scene.value, scene.frame) else { return asks };
        self.shape = self.active(scene.node, shapes.len());
        if let Some(s) = self.shape {
            let n = shapes[s].points.len();
            self.points.retain(|i| *i < n);
        }
        let pointer = ui.input(|i| i.pointer.latest_pos()).filter(|p| view.rect.contains(*p));
        // While a button is down, what was pressed: a quick drag has left the
        // handle before it counts as one.
        let held = ui.input(|i| i.pointer.press_origin()).filter(|p| view.rect.contains(*p));
        let free = held.or(pointer).filter(|_| held.is_some() || ui.rect_contains_pointer(view.rect));
        let mut hot = None;
        if !scene.editable {
            self.drag = None;
        } else if self.draw {
            self.drawing(ui, view, scene, &mut asks);
        } else {
            hot = self.editing(ui, painter, view, scene, &shapes, free, &mut asks);
        }
        self.paint(painter, view, &shapes, hot, pointer);
        if asks.iter().any(|a| matches!(a, Ask::Drag { .. })) {
            (self.sent, self.says) = (true, None);
            asks.insert(0, Ask::Touched { node: scene.node, param: "shapes".into() });
        }
        asks
    }

    fn drawing(&mut self, ui: &Ui, view: &View, scene: &RotoScene<'_>, asks: &mut Vec<Ask>) {
        let r = ui.interact(view.rect, ui.scope_id().with("roto draw"), Sense::click_and_drag());
        let r = r.on_hover_cursor(CursorIcon::Crosshair);
        let (pressed, down, at) =
            ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.interact_pos()));
        if pressed
            && r.is_pointer_button_down_on()
            && let Some(p) = at
        {
            let first = self.draft.first().map(|f| view.to_screen(f.at));
            if first.is_some_and(|f| f.distance(p) <= PICK) {
                // Never a second point on the first: it closes, or says why not.
                asks.push(Ask::Roto { node: scene.node, act: Act::Finish });
            } else {
                self.begun.get_or_insert(scene.frame);
                self.draft.push(Point { at: view.to_image(p), ..Point::default() });
                (self.placing, self.says) = (true, None);
            }
        }
        if self.placing {
            if let (Some(p), Some(last)) = (at, self.draft.last_mut())
                && view.to_screen(last.at).distance(p) > 4.0
            {
                let t = sub(view.to_image(p), last.at);
                (last.tangent_in, last.tangent_out) = ([-t[0], -t[1]], t);
            }
            self.placing = down;
        }
    }

    /// Pick the closest visible control before testing outlines. A short
    /// tangent or a small feather offset can fall inside its anchor's target.
    fn part(&self, view: &View, shapes: &[Shape], p: Pos2) -> Option<Part> {
        if let Some(s) = self.shape {
            let sh = &shapes[s];
            let (mut best, mut distance) = (None, PICK);
            let mut consider = |at: P, part| {
                let d = view.to_screen(at).distance(p);
                if d <= distance {
                    (best, distance) = (Some(part), d);
                }
            };
            for (i, (q, f)) in sh.points.iter().zip(&sh.feather_points).enumerate() {
                if f.at != [0.0; 2] {
                    consider(add(q.at, f.at), Part::Feather(s, i));
                }
                if self.points.contains(&i) {
                    for (t, part) in [(q.tangent_out, Part::Out(s, i)), (q.tangent_in, Part::In(s, i))] {
                        if t != [0.0; 2] {
                            consider(add(q.at, t), part);
                        }
                    }
                }
                consider(q.at, Part::Point(s, i));
            }
            if best.is_some() {
                return best;
            }
        }
        let order: Vec<usize> =
            self.shape.into_iter().chain((0..shapes.len()).filter(|s| Some(*s) != self.shape)).collect();
        for &s in &order {
            let (i, t, on) = nearest(&shapes[s], view.to_image(p));
            if view.to_screen(on).distance(p) <= PICK * 0.7 {
                return Some(Part::Outline(s, i, t));
            }
        }
        None
    }

    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn editing(
        &mut self,
        ui: &Ui,
        painter: &egui::Painter,
        view: &View,
        scene: &RotoScene<'_>,
        shapes: &[Shape],
        pointer: Option<Pos2>,
        asks: &mut Vec<Ask>,
    ) -> Option<Part> {
        let mods = ui.input(|i| i.modifiers);
        let over = pointer.and_then(|p| self.part(view, shapes, p));
        let part = match &self.drag {
            Some(d) => Some(d.part),
            None => over.or((mods.shift && pointer.is_some()).then_some(Part::Box)),
        };
        // Only over a handle, so a drag anywhere else still pans.
        if part.is_none() && self.menu.is_none() {
            return None;
        }
        let r = ui.interact(view.rect, ui.scope_id().with("roto edit"), Sense::click_and_drag());
        let r = r.on_hover_cursor(match part {
            Some(Part::Outline(..)) => CursorIcon::Move,
            Some(Part::Box) | None => CursorIcon::Default,
            Some(_) => CursorIcon::Crosshair,
        });
        let began = r.drag_started_by(egui::PointerButton::Primary);
        // What was pressed, not what a moving pointer has reached.
        let at = if r.clicked() { pointer } else { ui.input(|i| i.pointer.press_origin()) };
        if (began || r.clicked())
            && let Some(at) = at
        {
            let hit = self.part(view, shapes, at);
            match hit {
                Some(Part::Point(s, i)) => {
                    if self.shape != Some(s) {
                        self.points.clear();
                    }
                    self.shape = Some(s);
                    if mods.shift && r.clicked() {
                        if !self.points.remove(&i) {
                            self.points.insert(i);
                        }
                    } else if r.clicked() || !self.points.contains(&i) {
                        self.points = BTreeSet::from([i]);
                    }
                }
                Some(Part::Outline(s, i, t)) => {
                    self.shape = Some(s);
                    self.points.clear();
                    if r.clicked() && mods.command && mods.alt {
                        self.add_point(scene, s, i, t, asks);
                    }
                }
                _ => {}
            }
            if began {
                let part = match hit {
                    // Ctrl pulls the feather point out of its point.
                    Some(Part::Point(s, i)) if mods.command => Some(Part::Feather(s, i)),
                    Some(Part::Point(s, i)) if mods.alt => Some(Part::Bend(s, i)),
                    None if mods.shift => Some(Part::Box),
                    h => h,
                };
                self.drag = part.map(|part| Drag { part, from: view.to_image(at), start: shapes.to_vec() });
            }
        }
        if let (Some(d), Some(p)) = (&self.drag, r.interact_pointer_pos()) {
            if d.part == Part::Box {
                let b = Rect::from_two_pos(view.to_screen(d.from), p);
                let fill = token::ACCENT.gamma_multiply(0.1);
                painter.rect(b, 0.0, fill, Stroke::new(1.0, token::ACCENT), StrokeKind::Inside);
                if let Some(s) = self.shape {
                    let points = shapes[s].points.iter().enumerate();
                    self.points = points.filter(|(_, q)| b.contains(view.to_screen(q.at))).map(|(i, _)| i).collect();
                }
            } else if r.dragged() {
                let (next, says) = moved(d, &self.points, view.to_image(p), mods.alt);
                if next != shapes {
                    asks.push(Ask::Drag {
                        what: format!("Edit {}", scene.name),
                        request: set_at(scene.node, &next, scene.frame, !self.no_auto_key),
                    });
                }
                readout(painter, p, says);
            }
        }
        if r.drag_stopped() || !ui.input(|i| i.pointer.any_down()) {
            self.drag = None;
        }
        self.point_menu(&r, over, scene, asks);
        part
    }

    fn add_point(&mut self, scene: &RotoScene<'_>, s: usize, i: usize, t: f64, asks: &mut Vec<Ask>) {
        let add = |all: &mut Vec<Shape>| {
            if let Some(sh) = all.get_mut(s) {
                insert_point(sh, i, t);
            }
        };
        asks.extend(self.every_key("Add a point", scene.node, scene.value, add));
        self.next = Some((s, BTreeSet::from([i + 1])));
    }

    /// The same operations in the viewer strip and the point menu.
    fn point_buttons(&mut self, ui: &mut Ui, scene: &RotoScene<'_>, which: usize, asks: &mut Vec<Ask>) {
        let tip = "Round a sharp corner between straight sides. Replace it with two editable points at every key. \
                   Each side is trimmed by a quarter of the shorter edge.";
        if ui.button("Round").on_hover_text(tip).clicked() {
            let result = try_set_all(scene.node, scene.value, |all| {
                let shape = all.get_mut(which).ok_or("Select a shape to round its corners.")?;
                round_corners(shape, &self.points)
            });
            if result.is_ok() {
                let ends = self.points.iter().enumerate().flat_map(|(extra, i)| [i + extra, i + extra + 1]);
                self.next = Some((which, ends.collect()));
            }
            asks.extend(self.all_result("Round corners", scene.node, result));
        }
        for (label, on, tip) in [
            ("Smooth", true, "Give selected points paired curve handles at every key. Drag either circle to adjust."),
            ("Corner", false, "Remove both handles at every key. Keep the point and its feather offset."),
        ] {
            if ui.button(label).on_hover_text(tip).clicked() {
                let points = self.points.clone();
                asks.extend(self.every_key(label, scene.node, scene.value, |all| {
                    if let Some(shape) = all.get_mut(which) {
                        smooth(shape, &points, on);
                    }
                }));
            }
        }
    }

    fn point_menu(&mut self, r: &egui::Response, over: Option<Part>, scene: &RotoScene<'_>, asks: &mut Vec<Ask>) {
        if r.secondary_clicked() {
            self.menu = over;
            if let Some(Part::Point(s, i) | Part::Feather(s, i) | Part::In(s, i) | Part::Out(s, i)) = over
                && (self.shape != Some(s) || !self.points.contains(&i))
            {
                (self.shape, self.points) = (Some(s), BTreeSet::from([i]));
            }
        }
        let Some(part) = self.menu else { return };
        let open = r.context_menu(|ui| {
            if let Part::Outline(s, i, t) = part {
                if ui.button("Add a point here").clicked() {
                    self.add_point(scene, s, i, t, asks);
                }
                return;
            }
            let Some(s) = self.shape else { return };
            self.point_buttons(ui, scene, s, asks);
            let points = self.points.clone();
            let reset = ui.button("Put the feather back").on_hover_text(
                "Reset local feather on the selected points at every key. Keep the shape's overall Feather.",
            );
            if reset.clicked() {
                asks.extend(self.every_key("Put the feather back", scene.node, scene.value, |all| {
                    if let Some(sh) = all.get_mut(s) {
                        for i in points.iter().copied().filter(|i| *i < sh.points.len()) {
                            sh.feather_points[i] = Point { at: [0.0; 2], ..sh.points[i] };
                        }
                    }
                }));
            }
            let of = shapes_at(scene.value, scene.frame).get(s).map_or(0, |s| s.points.len());
            let last = of.saturating_sub(points.len()) < FEWEST;
            let delete = ui.button(if last { "Delete, and the shape with it" } else { "Delete" });
            let why = "Fewer than three points are left, which is no shape.";
            let delete = if last { delete.on_hover_text(why) } else { delete };
            if delete.clicked() {
                asks.extend(self.delete(scene.node, scene.value, false).unwrap_or_default());
            }
        });
        if open.is_none() {
            self.menu = None;
        }
    }

    fn paint(&self, p: &egui::Painter, view: &View, shapes: &[Shape], hot: Option<Part>, pointer: Option<Pos2>) {
        let shadow = Color32::from_black_alpha(150);
        let line = |pts: &[P]| -> Vec<Pos2> { pts.iter().map(|q| view.to_screen(*q)).collect() };
        let handles = |q: &Point, colour| {
            let at = view.to_screen(q.at);
            for t in [q.tangent_in, q.tangent_out].into_iter().filter(|t| *t != [0.0; 2]) {
                let end = view.to_screen(add(q.at, t));
                p.line_segment([at, end], Stroke::new(3.0, shadow));
                p.line_segment([at, end], Stroke::new(1.2, colour));
                p.circle(end, 4.0, token::SURFACE_1, Stroke::new(1.5, colour));
            }
        };
        for (s, sh) in shapes.iter().enumerate() {
            let edited = self.shape == Some(s) && !self.draw;
            let colour = if edited { token::ACCENT } else { OTHER };
            let colour = if sh.enabled { colour } else { colour.gamma_multiply(0.5) };
            let d = Drawn::new(sh);
            let mut main = line(&d.main);
            p.add(Mark::closed_line(main.clone(), Stroke::new(3.5, shadow)));
            let stroke = Stroke::new(if edited { 1.8 } else { 1.2 }, colour);
            if sh.enabled {
                p.add(Mark::closed_line(main, stroke));
            } else {
                // Off: broken, so it isn't told by colour alone.
                main.extend(main.first().copied());
                p.extend(Mark::dashed_line(&main, stroke, 6.0, 5.0));
            }
            if sh.feather != 0.0 || sh.feather_points.iter().any(|f| f.at != [0.0; 2]) {
                let mut outer = line(&d.feather);
                outer.extend(outer.first().copied());
                p.extend(Mark::dashed_line(&outer, Stroke::new(1.0, colour), 4.0, 4.0));
            }
            // Only the shape being edited has handles.
            if !edited {
                continue;
            }
            for (i, (q, f)) in sh.points.iter().zip(&sh.feather_points).enumerate() {
                let at = view.to_screen(q.at);
                let picked = self.points.contains(&i);
                if picked {
                    handles(q, colour);
                }
                if f.at != [0.0; 2] {
                    let end = view.to_screen(add(q.at, f.at));
                    p.extend(Mark::dashed_line(&[at, end], Stroke::new(1.5, token::TEXT), 3.0, 3.0));
                    let x = egui::vec2(5.0, 0.0);
                    let y = egui::vec2(0.0, 5.0);
                    p.add(Mark::convex_polygon(
                        vec![end - y, end + x, end + y, end - x],
                        token::SURFACE_1,
                        Stroke::new(1.5, token::TEXT),
                    ));
                }
                let big = matches!(hot, Some(Part::Point(hs, hi) | Part::Feather(hs, hi)) if (hs, hi) == (s, i));
                let r = Rect::from_center_size(at, Vec2::splat(if big { 9.0 } else { 6.0 }));
                let fill = if picked { token::ACCENT } else { token::SURFACE_1 };
                p.rect(r, 0.0, fill, Stroke::new(1.0, colour), StrokeKind::Middle);
            }
        }
        // The shape being drawn, on to the pointer.
        if let Some(first) = self.draft.first() {
            let mut points = self.draft.clone();
            if !self.placing
                && let Some(at) = pointer
            {
                points.push(Point { at: view.to_image(at), ..Point::default() });
            }
            let mut pts = Vec::new();
            for w in points.windows(2) {
                let curve = |k: i32| split(&mut w[0].clone(), &mut w[1].clone(), f64::from(k) / 24.0).at;
                pts.extend((0..=24).map(|k| view.to_screen(curve(k))));
            }
            p.add(Mark::line(pts.clone(), Stroke::new(3.0, shadow)));
            p.add(Mark::line(pts, Stroke::new(1.0, token::ACCENT)));
            if let Some(last) = self.draft.last() {
                handles(last, token::ACCENT);
            }
            for q in &self.draft[1..] {
                let r = Rect::from_center_size(view.to_screen(q.at), Vec2::splat(6.0));
                p.rect(r, 0.0, token::SURFACE_1, Stroke::new(1.0, token::ACCENT), StrokeKind::Middle);
            }
            // The first is round: it is where the shape closes.
            let start = view.to_screen(first.at);
            let over = pointer.is_some_and(|p| p.distance(start) <= PICK);
            let closes = self.draft.len() >= FEWEST;
            let fill = if over && closes { token::ACCENT } else { token::SURFACE_1 };
            p.circle(start, 5.0, fill, Stroke::new(1.8, token::ACCENT));
            if closes {
                p.circle_stroke(start, PICK, Stroke::new(1.0, token::ACCENT));
            }
            if over && !self.placing {
                let says = if closes { "Click to close it" } else { "Place at least three points" };
                readout(p, start, says.into());
            }
        }
    }

    /// The strip over the image: while editing, the shape and its keys; while
    /// drawing, what closes or drops the new one. `seen` says there is an
    /// image to draw on.
    pub fn tools(&mut self, ui: &mut Ui, scene: &RotoScene<'_>, seen: bool) -> Vec<Ask> {
        let mut asks = Vec::new();
        let Some(room) = self.strip.filter(|_| self.node == Some(scene.node)) else { return asks };
        ui.painter().rect_filled(room, 0.0, token::SURFACE_1);
        let inside = room.shrink2(egui::vec2(8.0, 4.0));
        let along = egui::Layout::left_to_right(egui::Align::Center);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inside).layout(along).id_salt("roto tools"));
        child.set_clip_rect(room.intersect(ui.clip_rect()));
        let ui = &mut child;
        ui.spacing_mut().item_spacing.x = 6.0;
        let shapes = match read(scene.value, scene.frame) {
            Ok(s) => s,
            Err(why) => {
                self.line(ui, &why, token::WARN);
                return asks;
            }
        };
        let act = |act: Act| Ask::Roto { node: scene.node, act };
        let edit = ui.add_enabled(scene.editable, egui::Button::selectable(!self.draw, "Edit")).on_hover_text(
            "Alt-drag a square to pull out curve handles. Alt-drag a circle to adjust one side. \
             Ctrl-drag a square to feather it. Shift selects several points. Right-click for more.",
        );
        if edit.clicked() && self.draw {
            asks.push(act(Act::Edit));
        }
        if self.draw {
            let n = self.draft.len();
            let ready = n >= FEWEST;
            let finish = if ready { theme::main_button("Finish shape") } else { egui::Button::new("Finish shape") };
            let tip = if ready { "Close it (Enter, or click its first point)" } else { "Place at least three points" };
            if ui.add_enabled(ready, finish).on_hover_text(tip).on_disabled_hover_text(tip).clicked() {
                asks.push(act(Act::Finish));
            }
            if ui.button("Cancel").on_hover_text("Drop this shape and go back to the others (Esc)").clicked() {
                asks.push(act(Act::Cancel));
            }
            let points = format!("{n} point{}", if n == 1 { "" } else { "s" });
            ui.label(egui::RichText::new(points).color(token::TEXT));
            let hint = if seen { self.hint(shapes.len()) } else { NO_IMAGE.to_owned() };
            self.line(ui, &hint, if self.says.is_some() { token::WARN } else { token::MUTED });
            return asks;
        }
        // Also while playing, which it stops.
        let tip = "Draw one more outline on this Roto. Click for corners, drag for curves, and press Enter or \
                   click the first point to close it.";
        if ui.add(theme::main_button("+ Add shape")).accessible_name("Add shape").on_hover_text(tip).clicked() {
            asks.push(act(Act::Add));
        }
        ui.add_enabled_ui(scene.editable, |ui| {
            let point_tools = !self.points.is_empty() && ui.available_width() > 355.0;
            let extra = if point_tools { 214.0 } else { 0.0 };
            let inline = ui.available_width() > 470.0 + extra;
            if let Some(which) = self.shape.filter(|s| *s < shapes.len()) {
                let names = names(&shapes);
                let tail = if inline { 320.0 } else { 70.0 };
                let wide = (ui.available_width() - tail - extra).clamp(56.0, 150.0);
                controls::select(ui, "roto shape", "Shape", &names[which], wide, |ui| {
                    for (i, name) in names.iter().enumerate() {
                        let of = format!("{} pts", shapes[i].points.len());
                        if controls::choice(ui, i == which, name, &of, None, token::TEXT).clicked() {
                            asks.push(act(Act::Pick(i)));
                        }
                    }
                })
                .on_hover_text(&names[which]);
                if point_tools {
                    self.point_buttons(ui, scene, which, &mut asks);
                }
                self.more(ui, scene, &shapes, which, &names[which], !inline, &mut asks);
            }
            if inline {
                self.keys(ui, scene, &mut asks);
            }
        });
        let hint = if seen { self.hint(shapes.len()) } else { NO_IMAGE.to_owned() };
        self.line(ui, &hint, if self.says.is_some() { token::WARN } else { token::MUTED });
        asks
    }

    /// A line of words in the room left, whole on hover.
    fn line(&self, ui: &mut Ui, text: &str, ink: Color32) {
        if ui.available_width() < 60.0 && self.says.is_none() {
            return;
        }
        let label = egui::Label::new(egui::RichText::new(text).color(ink)).truncate();
        ui.add(label).on_hover_text(text);
    }

    /// The shapes' key at this frame, and whether edits set them.
    fn keys(&mut self, ui: &mut Ui, scene: &RotoScene<'_>, asks: &mut Vec<Ask>) {
        let here = scene.value.keys().iter().any(|k| (k.frame - scene.frame).abs() < SAME_FRAME);
        let tip = "Sets or removes a key on the whole list of shapes at this frame. Shift+← and Shift+→ go from key \
                   to key.";
        let key = ui.selectable_label(here, if here { "◆ Key shapes" } else { "◇ Key shapes" }).on_hover_text(tip);
        if key.clicked() {
            asks.push(Ask::Touched { node: scene.node, param: "shapes".into() });
            asks.push(Ask::Act(Action::SetKey));
        }
        let mut auto = !self.no_auto_key;
        let tip = "Drawing or moving a shape sets a key at this frame, so it moves between the frames you set. \
                   Off, shapes with no keys stay the same at every frame.";
        if ui.checkbox(&mut auto, "Auto key").on_hover_text(tip).changed() {
            self.no_auto_key = !auto;
        }
        let n = scene.value.keys().len();
        if n > 0 {
            let text = format!("{n} key{}", if n == 1 { "" } else { "s" });
            ui.label(egui::RichText::new(text).color(token::MUTED));
        }
    }

    /// The menu of the shape's own settings, for when Properties is hidden,
    /// and with `keys` what the strip has no room for.
    #[allow(clippy::too_many_arguments)]
    fn more(
        &mut self,
        ui: &mut Ui,
        scene: &RotoScene<'_>,
        shapes: &[Shape],
        which: usize,
        name: &str,
        keys: bool,
        asks: &mut Vec<Ask>,
    ) {
        use egui::containers::menu::{MenuButton, MenuConfig};
        let keep = MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        let button = egui::Button::new("More").frame_when_inactive(false);
        let sh = &shapes[which];
        let (r, _) = MenuButton::from_button(button).config(keep).ui(ui, |ui| {
            ui.set_min_width(210.0);
            ui.label(egui::RichText::new(name).family(theme::semibold()));
            if !self.points.is_empty() {
                ui.horizontal(|ui| self.point_buttons(ui, scene, which, asks));
                ui.label("Ctrl-drag a point to feather.");
                ui.separator();
            }
            for n in NUMBERS {
                ui.horizontal(|ui| {
                    let l = theme::label_cell(ui, egui::RichText::new(n.label).color(token::MUTED), 76.0);
                    let mut v = (n.get)(sh);
                    let d = egui::DragValue::new(&mut v).speed(n.speed).range(n.range[0]..=n.range[1]).max_decimals(3);
                    let r = ui.add(d.update_while_editing(false)).labelled_by(l.id);
                    if r.on_hover_text(n.tip).changed() {
                        self.sent = true;
                        asks.push(Ask::Drag {
                            what: format!("{} of {name}", n.label),
                            request: n.request(scene, shapes, which, v, !self.no_auto_key),
                        });
                    }
                });
            }
            let (mut on, mut invert) = (sh.enabled, sh.invert);
            if ui.checkbox(&mut on, "On").on_hover_text("Off, the shape draws nothing").changed() {
                asks.push(Ask::Roto { node: scene.node, act: Act::Enable(which, on) });
            }
            if ui.checkbox(&mut invert, "Invert shape").on_hover_text(INVERT_SHAPE).changed() {
                asks.push(Ask::Roto { node: scene.node, act: Act::Invert(which, invert) });
            }
            if keys {
                ui.separator();
                self.keys(ui, scene, asks);
            }
            ui.separator();
            if ui.button("Delete shape").clicked() {
                asks.push(Ask::Roto { node: scene.node, act: Act::Delete(which) });
                ui.close();
            }
        });
        r.accessible_name("Shape settings").on_hover_text("This shape's softness, opacity and more");
    }
}

const NO_IMAGE: &str = "Show a picture to draw on: select one and press 1.";
/// What Invert shape does, and what it isn't.
pub const INVERT_SHAPE: &str = "Fills outside this outline instead of inside, before the shapes combine. \
    To turn the whole matte inside out, use Invert Alpha after the Roto.";
/// An outline that isn't the one being edited.
const OTHER: Color32 = Color32::from_rgb(0xB7, 0xED, 0xEC);

/// One of a shape's numbers: its range, and how fast it drags.
#[derive(Debug)]
pub struct ShapeNumber {
    pub label: &'static str,
    pub unit: &'static str,
    pub tip: &'static str,
    pub range: [f64; 2],
    pub speed: f64,
    pub get: fn(&Shape) -> f64,
    pub set: fn(&mut Shape, f64),
}

pub const NUMBERS: [ShapeNumber; 3] = [
    ShapeNumber {
        label: "Opacity",
        unit: "",
        tip: "How solid the shape is, 0 to 1. Key it to bring a shape in or out over time.",
        range: [0.0, 1.0],
        speed: 0.005,
        get: |s| s.opacity,
        set: |s, v| s.opacity = v,
    },
    ShapeNumber {
        label: "Feather",
        unit: "px",
        tip: "Positive values soften outward, negative inward. Ctrl-drag a point to feather just that part.",
        range: [-1000.0, 1000.0],
        speed: 0.2,
        get: |s| s.feather,
        set: |s, v| s.feather = v,
    },
    ShapeNumber {
        label: "Falloff",
        unit: "",
        tip: "Bends the soft edge's fade: above 1 fades sooner, below 1 holds on longer.",
        range: [0.0, 8.0],
        speed: 0.01,
        get: |s| s.falloff,
        set: |s, v| s.falloff = v,
    },
];

impl ShapeNumber {
    /// The request that sets it on shape `which`, at this frame.
    #[must_use]
    pub fn request(&self, scene: &RotoScene<'_>, shapes: &[Shape], which: usize, v: f64, auto: bool) -> Json {
        let mut next = shapes.to_vec();
        if let Some(s) = next.get_mut(which) {
            (self.set)(s, v.clamp(self.range[0], self.range[1]));
        }
        set_at(scene.node, &next, scene.frame, auto)
    }
}

/// What `act` sends for a Roto holding `value`, and its label. `None` for
/// what changes no shape.
///
/// # Errors
/// As [`set_all`], or when there is no such shape.
pub fn change(node: Id, value: &ParamValue, frame: f64, act: &Act) -> Result<Option<(Json, String)>, String> {
    let shapes = read(value, frame)?;
    let names = names(&shapes);
    let which = match act {
        Act::Edit | Act::Add | Act::Finish | Act::Cancel | Act::Pick(_) => return Ok(None),
        Act::Rename(i, _) | Act::Enable(i, _) | Act::Invert(i, _) | Act::Delete(i) => *i,
    };
    let Some(name) = names.get(which) else { return Err("That shape is gone.".into()) };
    let one = |f: &dyn Fn(&mut Shape)| set_all(node, value, |all| all.iter_mut().skip(which).take(1).for_each(f));
    Ok(Some(match act {
        Act::Rename(_, to) => {
            let to = to.trim();
            if to.is_empty() {
                return Err("A shape needs a name.".into());
            }
            (one(&|s| s.name = Some(to.to_owned()))?, format!("Rename {name} to {to}"))
        }
        Act::Enable(_, on) => {
            (one(&|s| s.enabled = *on)?, format!("{} {name}", if *on { "Turn on" } else { "Turn off" }))
        }
        Act::Invert(_, on) => {
            (one(&|s| s.invert = *on)?, format!("{} {name}", if *on { "Invert" } else { "Uninvert" }))
        }
        _ => (set_all(node, value, |all| drop(all.remove(which)))?, format!("Delete {name}")),
    }))
}

fn together(label: &str, request: Json) -> Ask {
    Ask::Together { label: label.to_owned(), requests: vec![request], at: None }
}

fn hundredths([x, y]: P) -> P {
    [(x * 100.0).round() / 100.0, (y * 100.0).round() / 100.0]
}

/// To a hundredth of a pixel: finer than anyone places a point, and short
/// to read in a comp.
fn rounded(p: &Point) -> Point {
    Point { at: hundredths(p.at), tangent_in: hundredths(p.tangent_in), tangent_out: hundredths(p.tangent_out) }
}

/// The shapes with what `d` drags taken to `to`, and what to say beside the
/// pointer. `broken` moves one tangent without the other.
fn moved(d: &Drag, picked: &BTreeSet<usize>, to: P, broken: bool) -> (Vec<Shape>, String) {
    let mut out = d.start.clone();
    let by = sub(to, d.from);
    let mut says = format!("{:.1}, {:.1}", by[0], by[1]);
    match d.part {
        Part::Point(s, _) => {
            let n = out[s].points.len();
            for i in picked.iter().copied().filter(|i| *i < n) {
                let p = &mut out[s].points[i];
                p.at = hundredths(add(p.at, by));
            }
        }
        Part::Outline(s, ..) => {
            for p in &mut out[s].points {
                p.at = hundredths(add(p.at, by));
            }
        }
        Part::Bend(s, i) => {
            let t = hundredths(by);
            set_tangents(&mut out[s], i, [-t[0], -t[1]], t);
            says = format!("handles {:.1} px", t[0].hypot(t[1]));
        }
        Part::In(s, i) | Part::Out(s, i) => {
            let p = out[s].points[i];
            let incoming = matches!(d.part, Part::In(..));
            let (moving, other) = if incoming { (p.tangent_in, p.tangent_out) } else { (p.tangent_out, p.tangent_in) };
            let next = hundredths(add(moving, by));
            // A smooth point stays smooth: the other side turns with it.
            let [lm, lo, ln] = [moving, other, next].map(|v| v[0].hypot(v[1]));
            let straight = moving[0] * other[0] + moving[1] * other[1] < -0.999 * lm * lo;
            let other = if straight && !broken && ln > 0.0 {
                hundredths([-next[0] / ln * lo, -next[1] / ln * lo])
            } else {
                other
            };
            let (a, b) = if incoming { (next, other) } else { (other, next) };
            set_tangents(&mut out[s], i, a, b);
        }
        Part::Feather(s, i) => {
            let f = &mut out[s].feather_points[i];
            f.at = hundredths(add(f.at, by));
            says = format!("feather {:.1}, {:.1}", f.at[0], f.at[1]);
        }
        Part::Box => {}
    }
    (out, says)
}

#[cfg(test)]
mod tests {
    use super::*;
    use protostar_graph::Comp;

    fn square() -> Shape {
        let at = |x: f64, y: f64| Point { at: [x, y], ..Point::default() };
        new_shape("S".into(), vec![at(0.0, 0.0), at(100.0, 0.0), at(100.0, 100.0), at(0.0, 100.0)])
    }

    fn round() -> Shape {
        let mut s = square();
        smooth(&mut s, &BTreeSet::from([0, 1, 2, 3]), true);
        s
    }

    #[test]
    fn rounded_corners_stay_inside_the_square_and_keep_the_soft_band() {
        use protostar_nodes::roto::matte;
        let mut sh = square();
        let selection = BTreeSet::from([0, 1, 2, 3]);
        round_corners(&mut sh, &selection).unwrap();
        assert_eq!((sh.points.len(), sh.feather_points.len()), (8, 8));
        assert_eq!(sh.points[0].at, [0.0, 25.0]);
        assert_eq!(sh.points[1].at, [25.0, 0.0]);
        assert!((sh.points[1].tangent_in[0] + 13.807).abs() < 0.001);
        let hard = [Drawn::new(&sh)];
        assert!(hard[0].main.iter().flatten().all(|v| (0.0..=100.0).contains(v)));
        assert_eq!(matte(&hard, 2, 2), 0.0);
        assert_eq!(matte(&hard, 14, 14), 1.0);
        sh.feather = 10.0;
        let out = [Drawn::new(&sh)];
        assert!((matte(&out, 50, -5) - 0.55).abs() < 0.001);
        sh.feather = -10.0;
        let inside = [Drawn::new(&sh)];
        assert!((matte(&inside, 50, 4) - 0.45).abs() < 0.001);
        assert_eq!(matte(&inside, 50, -5), 0.0);
    }

    #[test]
    fn rounding_refuses_the_whole_edit_when_one_key_has_a_curve() {
        let mut comp = Comp::new();
        let mut key = |t, s| Key::new(comp.new_id(protostar_graph::IdKind::Key), t, plain(&[s]));
        let keys = vec![key(1.0, square()), key(8.0, round())];
        let id = keys[0].id;
        let value = ParamValue::Keys(keys);
        let result = try_set_all(id, &value, |all| round_corners(&mut all[0], &BTreeSet::from([0])));
        assert!(result.unwrap_err().contains("Frame 8"));
        assert_eq!(shapes_at(&value, 1.0), [square()]);
        assert_eq!(shapes_at(&value, 8.0), [round()]);
    }

    fn dist(p: P, a: P, b: P) -> f64 {
        let (d, l) = (sub(b, a), sub(p, a));
        let t = ((l[0] * d[0] + l[1] * d[1]) / (d[0] * d[0] + d[1] * d[1]).max(1e-12)).clamp(0.0, 1.0);
        let q = sub(p, lerp(a, b, t));
        q[0].hypot(q[1])
    }

    #[test]
    fn a_point_added_leaves_the_outline_where_it_was() {
        for (mut s, f) in [(square(), 0.0), (round(), 0.0), (round(), 8.0)] {
            s.feather_points[1].at = [f, -f];
            let before = Drawn::new(&s);
            insert_point(&mut s, 0, 0.3);
            assert_eq!((s.points.len(), s.feather_points.len()), (5, 5));
            let after = Drawn::new(&s);
            // Every point of the new curves lies on the old ones.
            for (new, old) in [(&after.main, &before.main), (&after.feather, &before.feather)] {
                for p in new {
                    let d = (0..old.len()).map(|i| dist(*p, old[i], old[(i + 1) % old.len()])).fold(f64::MAX, f64::min);
                    assert!(d < 0.05, "{p:?} is {d} off");
                }
            }
        }
    }

    #[test]
    fn the_nearest_place_on_an_outline() {
        let (i, t, on) = nearest(&square(), [104.0, 50.0]);
        assert_eq!(i, 1);
        assert!((on[0] - 100.0).abs() < 1e-9 && (on[1] - 50.0).abs() < 0.01 && (t - 0.5).abs() < 0.01, "{on:?} {t}");
    }

    #[test]
    fn a_change_of_structure_is_made_at_every_key() {
        let mut comp = Comp::new();
        let mut moved = square();
        moved.points[2].at = [140.0, 140.0];
        let mut key =
            |f: f64, s: &Shape| Key::new(comp.new_id(protostar_graph::IdKind::Key), f, plain(std::slice::from_ref(s)));
        let keys = vec![key(1.0, &square()), key(11.0, &moved)];
        let ids: Vec<Id> = keys.iter().map(|k| k.id).collect();
        let cmd = set_all(ids[0], &ParamValue::Keys(keys), |s| insert_point(&mut s[0], 0, 0.5)).unwrap();
        let back: ParamValue = serde_json::from_value(cmd["value"].clone()).unwrap();
        assert_eq!(back.keys().iter().map(|k| k.id).collect::<Vec<_>>(), ids, "the keys keep their ids");
        // So the shape still moves between them.
        let mid = shapes_at(&back, 6.0);
        assert_eq!(mid[0].points.len(), 5);
        assert_eq!(mid[0].points[3].at, [120.0, 120.0]);
    }

    #[test]
    fn unlike_keys_are_refused_and_nothing_is_lost() {
        let mut comp = Comp::new();
        let mut key = |f: f64, s: &[Shape]| Key::new(comp.new_id(protostar_graph::IdKind::Key), f, plain(s));
        let mut more = square();
        insert_point(&mut more, 0, 0.5);
        for other in [vec![square(), square()], vec![more], Vec::new()] {
            let keys = vec![key(1270.0, &[square()]), key(1290.0, &other)];
            let why = set_all(keys[0].id, &ParamValue::Keys(keys.clone()), |s| s.push(square())).unwrap_err();
            assert!(why.contains("1270") && why.contains("1290"), "{why}");
        }
        // What can't be read is never taken for no shapes.
        let bad = ParamValue::Const(Plain::from("shapes"));
        assert!(read(&bad, 1.0).is_err());
        assert!(set_all(comp.new_id(protostar_graph::IdKind::Node), &bad, |s| s.push(square())).is_err());
        assert!(set_all(comp.new_id(protostar_graph::IdKind::Node), &ParamValue::Expr("a".into()), |_| ()).is_err());
    }

    #[test]
    fn shapes_are_told_apart_by_name() {
        let named = |n: Option<&str>| Shape { name: n.map(str::to_owned), ..square() };
        let all = [named(Some("Base")), named(None), named(Some("Base")), named(Some(" "))];
        assert_eq!(names(&all), ["Base (1)", "Shape 2", "Base (2)", "Shape 4"]);
        assert_eq!(free_name(&[named(Some("Shape3")), named(Some("A"))]), "Shape4");
    }

    #[test]
    fn the_shape_edited_stays_the_same_one() {
        let mut comp = Comp::new();
        let id = comp.new_id(protostar_graph::IdKind::Node);
        let of = |n: &[&str]| -> ParamValue {
            let shapes: Vec<Shape> = n
                .iter()
                .enumerate()
                .map(|(i, n)| {
                    let mut s = square();
                    s.name = Some((*n).to_owned());
                    s.points[0].at[0] = -(i as f64) - n.len() as f64 * 10.0;
                    s
                })
                .collect();
            ParamValue::Const(plain(&shapes))
        };
        let (two, three) = (of(&["a", "bb"]), of(&["a", "bb", "ccc"]));
        let mut t = RotoTool::default();
        t.sync(Some((id, &two, 1.0)));
        t.pick(id, 0);
        // One more, closed: it is the one edited.
        t.begin();
        t.draft = square().points;
        let (_, name, which) = t.closing(id, &two, 1.0).unwrap();
        assert_eq!((name.as_str(), which), ("Shape3", 2));
        t.closed(which);
        t.sync(Some((id, &three, 1.0)));
        assert_eq!((t.shape, t.draw), (Some(2), false));
        // Undone, the one before is again; redone, the new one.
        t.sync(Some((id, &two, 1.0)));
        assert_eq!(t.shape, Some(0));
        t.sync(Some((id, &three, 1.0)));
        assert_eq!(t.shape, Some(2));
        // Another's edit that takes the first away: the same shape, moved up.
        t.pick(id, 1);
        let ParamValue::Const(Plain::List(all)) = &three else { panic!() };
        t.sync(Some((id, &ParamValue::Const(Plain::List(all[1..].to_vec())), 1.0)));
        assert_eq!(t.shape, Some(0));
        // Dropped: back to the one edited before it.
        t.begin();
        t.draft = square().points;
        assert!(t.unfinished() && t.cancel());
        assert_eq!((t.shape, t.draw, t.unfinished()), (Some(0), false, false));
        // Another node: what was begun doesn't go with it.
        t.begin();
        t.draft = square().points;
        let other = comp.new_id(protostar_graph::IdKind::Node);
        t.sync(Some((other, &of(&[]), 1.0)));
        assert!(t.draw && !t.unfinished() && t.shape.is_none());
        t.sync(Some((id, &three, 1.0)));
        assert!(!t.draw && !t.unfinished());
    }

    #[test]
    fn removing_points_down_to_two_removes_the_shape() {
        let mut all = vec![square(), square()];
        remove_points(&mut all, 0, &BTreeSet::from([1]));
        assert_eq!((all.len(), all[0].points.len(), all[0].feather_points.len()), (2, 3, 3));
        remove_points(&mut all, 0, &BTreeSet::from([0]));
        assert_eq!(all.len(), 1);
    }

    #[test]
    fn a_smooth_points_tangents_turn_together_unless_broken() {
        let s = round();
        let t = s.points[0].tangent_out;
        let d = Drag { part: Part::Out(0, 0), from: add(s.points[0].at, t), start: vec![s.clone()] };
        let to = add(s.points[0].at, [0.0, 30.0]);
        let (a, _) = moved(&d, &BTreeSet::new(), to, false);
        assert_eq!(a[0].points[0].tangent_out, [0.0, 30.0]);
        let tin = a[0].points[0].tangent_in;
        assert!(tin[0].abs() < 0.01 && tin[1] < 0.0, "{tin:?}");
        assert_eq!(a[0].feather_points[0].tangent_out, [0.0, 30.0], "the feather point's follow");
        let (b, _) = moved(&d, &BTreeSet::new(), to, true);
        assert_eq!(b[0].points[0].tangent_in, s.points[0].tangent_in);
    }
}
