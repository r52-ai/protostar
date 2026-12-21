// SPDX-License-Identifier: MIT OR Apache-2.0
//! The graph view (ui-design.md, Graph view; node style guide, How a node
//! looks): one level of the comp's graph as cards, wires and backdrops.
//!
//! It draws the comp and hands back what the artist did as [`Ask`]s. Which
//! level shows, where the camera is and which cards are open are the app's
//! own; everything else is the comp's. A drag moves cards on screen only,
//! and sends one command when it ends.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use egui::text::LayoutJob;
use egui::{
    Color32, FontFamily, FontId, Galley, Key, Painter, PointerButton, Pos2, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, TextureId, Ui, Vec2, pos2, vec2,
};
use protostar_graph::{Comp, Graph, Id, Level, Node, PortType, Ports, Source};
use serde_json::{Value as Json, json};

use crate::ask::Ask;
use crate::changes::Changes;
use crate::fields::Fields;
use crate::icons::{self, Kind};
use crate::keys::Action;
use crate::labels::{self, Label, Need};
use crate::props::{self, PropScene};
use crate::roto_panel::INVERT_ALPHA;
use crate::theme::{self, token};

/// A card, in graph units: its picture, and its name under it. Recipes lay
/// nodes out 240 apart.
const CARD: f32 = 150.0;
/// As wide as a card grows for a long name.
const WIDEST: f32 = 200.0;
const PICTURE: f32 = 84.0;
const NAME: f32 = 38.0;
/// A Dot, a joint in a wire: its size.
const DOT: f32 = 14.0;
/// How near, in points, a dragged node snaps into line with one it is wired
/// to, so the wire between them runs straight up and down or across.
const SNAP: f32 = 10.0;
/// An input with nothing in it is a short arrow this long, at 100%.
const STUB: f32 = 30.0;
/// How near a wire, in points, the pointer takes hold of it.
const GRAB: f32 = 7.0;
/// A node that joins others, as Merge does: its name alone.
const PILL: f32 = 96.0;
/// A card opened to its common settings.
const OPEN_CARD: f32 = 300.0;
/// The corners of a card.
const CORNER: f32 = 11.0;
const ZOOM: std::ops::RangeInclusive<f32> = 0.1..=3.0;
/// A card in a narrow pane, or in the overview: its name over its kind.
const COMPACT: f32 = 48.0;
/// A source's small picture in the overview.
const SMALL: Vec2 = vec2(62.0, 36.0);
/// Below this width only the sources keep their pictures.
const NARROW: f32 = 700.0;
/// Below this one none does.
const NARROWER: f32 = 400.0;
/// Below this height the pane has one row of shelf, and the overview.
const SHORT: f32 = 340.0;

/// How much the cards show, for the pane's room.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Cards {
    /// Each with its picture.
    #[default]
    Full,
    /// The sources with theirs; the rest their names and kinds.
    Sources,
    /// Names and kinds alone.
    Names,
}

/// The overview: the level laid out from left to right.
#[derive(Debug, Default)]
struct Overview {
    places: crate::fold::Places,
    /// Where a new node goes: beside the comp's own nodes.
    spare: Vec2,
}

/// A recipe dragged from the browser.
#[derive(Clone, Debug)]
pub struct RecipeDrag(pub String);

/// What the graph draws.
#[derive(Clone, Copy, Debug)]
pub struct GraphScene<'a> {
    pub props: PropScene<'a>,
    pub selection: &'a [Id],
    /// A change set to draw as ghosts: its staged copy and what it changes.
    pub staged: Option<(&'a Comp, &'a Changes)>,
    /// Each card's picture, with thumbnails on.
    pub thumbs: Option<&'a BTreeMap<Id, TextureId>>,
    /// Each recipe group's badge, from its last checks: its text, how bad,
    /// and whether the group is still as it was checked.
    pub badges: &'a BTreeMap<Id, (String, u8, bool)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Camera {
    /// The graph point at the view's centre.
    centre: Vec2,
    zoom: f32,
}

/// The loose end of a wire being dragged.
#[derive(Clone, Debug, PartialEq)]
enum Wire {
    /// From this output, looking for an input. `off` is the input it was
    /// pulled off.
    From { source: Source, off: Option<(Id, String)> },
    /// From this input, looking for an output. `held` when it was wired:
    /// the wire was taken by its source end.
    To { node: Id, input: String, held: bool },
}

#[derive(Clone, Debug, PartialEq)]
enum Drag {
    Nodes {
        by: Vec2,
    },
    /// A backdrop and the nodes on it.
    Backdrop {
        id: Id,
        nodes: Vec<Id>,
        by: Vec2,
    },
    Resize {
        id: Id,
        by: Vec2,
    },
    /// Selecting by a box, from this graph point.
    Box {
        from: Vec2,
    },
    Wire(Wire),
    /// A Dot pulled out of the wire into `node`'s `input`, with Ctrl.
    NewDot {
        source: Source,
        node: Id,
        input: String,
    },
}

/// A wire as drawn, on screen: where it leaves its source and the tip of
/// its arrow.
#[derive(Clone, Debug)]
struct Line {
    node: Id,
    input: String,
    source: Source,
    a: Pos2,
    b: Pos2,
}

impl Line {
    /// How far `p` is from the wire, and how far along it the nearest point
    /// is, 0 at the source to 1 at the arrow.
    fn near(&self, p: Pos2) -> (f32, f32) {
        let d = self.b - self.a;
        let t = if d.length_sq() > 0.0 { ((p - self.a).dot(d) / d.length_sq()).clamp(0.0, 1.0) } else { 0.0 };
        ((self.a + d * t).distance(p), t)
    }
}

#[derive(Debug, Default)]
pub struct GraphView {
    /// Each level's camera, and its overview's.
    cameras: HashMap<(Level, bool), Camera>,
    cards: Cards,
    /// The overview, while it shows.
    overview: Option<Overview>,
    /// The artist chose the normal graph over the overview.
    pub unfolded: bool,
    /// The pane is one the overview helps in.
    can_fold: bool,
    /// What each camera was last set to frame, and the pane it was framed
    /// for, until the artist moves it.
    framed: HashMap<(Level, bool), (Vec<Id>, Vec2)>,
    level: Option<Level>,
    /// Cards showing their parameters.
    pub open: BTreeSet<Id>,
    /// How tall an open card's parameters came out, in graph units.
    heights: HashMap<Id, f32>,
    drag: Option<Drag>,
    /// Where the pointer was pressed for it, in points.
    drag_from: Pos2,
    /// A refusal shown where it happened, until the time.
    notice: Option<(String, Option<String>, Pos2, f64)>,
    /// Where the view last drew, in points.
    pub rect: Option<Rect>,
    /// The Pictures switch was clicked, for the app to turn them on or off.
    pub pictures_switched: bool,
    /// The wires as last drawn, to be taken hold of.
    lines: Vec<Line>,
    /// The wire under the pointer, lit.
    hover_wire: Option<(Id, String)>,
    /// The wire a dragged node would go into, lit.
    into_wire: Option<(Id, String)>,
    /// The node shelf's open tab, from [`SHELF`].
    pub shelf: usize,
    /// Learn mode is on: a card says what its kind of node does.
    pub learning: bool,
    /// A lesson is being made: the shelf has what lessons can hold.
    pub lesson: bool,
    /// The cards in view when it last drew.
    pub visible: Vec<Id>,
    /// The names of wires and ports to find places for, this frame.
    labels: Vec<Label>,
    /// What they keep clear of besides the cards.
    solid: Vec<Rect>,
    /// The names as last shown, and where.
    pub tags: Vec<(String, Rect)>,
    /// Frame these nodes on the next draw; empty is every node.
    frame_next: Option<Vec<Id>>,
    /// The wire a lesson asks for, its ports lit until it is made.
    asked: Option<(Source, Id, String)>,
    /// The view as it was before both its ends were shown.
    before: Option<Before>,
}

/// A view to go back to.
#[derive(Debug)]
struct Before {
    unfolded: bool,
    key: (Level, bool),
    camera: Option<Camera>,
    framed: Option<(Vec<Id>, Vec2)>,
}

/// A card's place and its ports, in points on screen.
struct Card {
    id: Id,
    rect: Rect,
    /// The middle of its picture and name, without open settings.
    mid: Pos2,
    dot: bool,
    /// Each input: its name, where its arrow meets the card when nothing is
    /// in it, and its type.
    inputs: Vec<(String, Pos2, PortType)>,
    /// Which way each input's arrow points, into the card.
    faces: Vec<Vec2>,
    /// Where each wired input's arrow lands, and which way it points.
    tips: Vec<Option<(Pos2, Vec2)>>,
    /// Whether each input's arrow is named: a mask, or one of two main
    /// inputs, as a Merge's A and B.
    named: Vec<bool>,
    /// Each output's handle, on the bottom edge.
    outputs: Vec<(String, Pos2, PortType)>,
}

impl Card {
    fn index(&self, name: &str) -> Option<usize> {
        self.inputs.iter().position(|(n, ..)| n == name)
    }

    fn input(&self, name: &str) -> Option<Pos2> {
        self.index(name).map(|i| self.inputs[i].1)
    }

    /// Where an input is taken hold of: on its wire by the arrow, or on its
    /// short arrow when nothing is in it.
    fn grab(&self, i: usize, zoom: f32) -> Pos2 {
        match self.tips[i] {
            Some((tip, dir)) => tip - dir * 10.0 * zoom,
            None => self.inputs[i].1 - self.faces[i] * STUB * zoom * 0.5,
        }
    }

    fn output(&self, name: &str) -> Option<Pos2> {
        self.outputs.iter().find(|(n, ..)| n == name).map(|(_, p, _)| *p)
    }

    /// Where a wire from output `port` leaves for `toward`: the main output
    /// from whichever side faces it, as in Nuke; another from its handle.
    fn leaves(&self, port: &str, toward: Pos2) -> Option<Pos2> {
        if self.outputs.first().is_some_and(|(n, ..)| n == port) {
            Some(self.edge(self.mid, toward))
        } else {
            self.output(port)
        }
    }

    /// Where a line from `inside` towards `to` crosses the card's edge.
    fn edge(&self, inside: Pos2, to: Pos2) -> Pos2 {
        if self.dot {
            let d = to - self.mid;
            return if d.length() > 0.0 { self.mid + d.normalized() * self.rect.width() / 2.0 } else { self.mid };
        }
        exit(self.rect, inside, to)
    }

    /// The point an input's wire heads for: the middle, drawn towards the
    /// input's side, so a Merge's A and B arrive apart.
    fn aim(&self, i: usize) -> Pos2 {
        if self.dot { self.mid } else { self.mid + (self.inputs[i].1 - self.mid) * 0.6 }
    }
}

/// Where a line from `inside`, a point in `r`, towards `to` leaves `r`; `to`
/// itself if that is in `r` too.
fn exit(r: Rect, inside: Pos2, to: Pos2) -> Pos2 {
    let d = to - inside;
    let mut t = 1.0f32;
    if d.x > 0.0 {
        t = t.min((r.max.x - inside.x) / d.x);
    } else if d.x < 0.0 {
        t = t.min((r.min.x - inside.x) / d.x);
    }
    if d.y > 0.0 {
        t = t.min((r.max.y - inside.y) / d.y);
    } else if d.y < 0.0 {
        t = t.min((r.min.y - inside.y) / d.y);
    }
    inside + d * t.max(0.0)
}

/// A wire's two ends: where it leaves `from`'s output `port`, and the tip of
/// its arrow on `to`'s input `i`. Straight, as Nuke's.
fn ends(from: &Card, port: &str, to: &Card, i: usize) -> Option<(Pos2, Pos2)> {
    let start = if from.outputs.first().is_some_and(|(n, ..)| n == port) { from.mid } else { from.output(port)? };
    let tip = to.edge(to.aim(i), start);
    let a = from.leaves(port, tip)?;
    ((tip - a).length() > 1.0).then_some((a, tip))
}

/// Where an input's arrow comes in, as in Nuke.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Side {
    Top,
    Left,
    Right,
    Bottom,
    Centre,
}

/// The first main input comes in from above, a second from the left (a
/// Merge's A), any more from above, and the mask from the right. A Dot's in
/// its middle.
fn sides(ports: &Ports, dot: bool) -> Vec<Side> {
    let mut main = 0;
    ports
        .inputs
        .iter()
        .map(|(name, spec)| {
            if dot {
                Side::Centre
            } else if name == "mask" && spec.ty == PortType::Mask {
                Side::Right
            } else {
                main += 1;
                if main == 2 { Side::Left } else { Side::Top }
            }
        })
        .collect()
}

/// Whether each input's arrow carries its name: a mask's does, and the main
/// ones when there are two or more to tell apart.
fn named(sides: &[Side]) -> Vec<bool> {
    let main = sides.iter().filter(|s| matches!(s, Side::Top | Side::Left)).count();
    sides.iter().map(|s| *s == Side::Right || main > 1).collect()
}

/// An input's name as its arrow shows it: A and B as Nuke's.
fn port_name(name: &str) -> String {
    if name.chars().count() == 1 { name.to_uppercase() } else { name.to_owned() }
}

const LEFT: Vec2 = vec2(-1.0, 0.0);
const RIGHT: Vec2 = vec2(1.0, 0.0);
const DOWN: Vec2 = vec2(0.0, 1.0);

/// The smallest a node's name is drawn, in points, where the card has the
/// room for it.
const READABLE: f32 = 9.0;

/// The room around a card that a moved one is shown to be in, in graph units.
const CLEAR: f32 = 16.0;

/// A name's size at `zoom`: kept readable while the card has room.
fn name_size(zoom: f32) -> f32 {
    (14.0 * zoom).max(READABLE.min(30.0 * zoom))
}

/// The zoom below which wires and inputs aren't named.
const NAMES: f32 = 0.3;

/// Whether a node makes a picture of its own, as a Read does: nothing is
/// wired into it but perhaps a mask.
fn is_source(n: &Node) -> bool {
    !n.is_group() && n.inputs.iter().all(|(i, s)| s.is_none() || i == "mask") && !is_port(n)
}

/// Whether a node is drawn as its name alone: one that joins others, whose
/// picture would be the next card's again, or a group's way in or out.
fn is_pill(n: &Node) -> bool {
    n.ty.is("protostar.merge") || n.ty.is("protostar.matte-op") || is_port(n)
}

/// A Dot: a joint in a wire, drawn as a small circle.
fn is_dot(n: &Node) -> bool {
    n.ty.is(protostar_graph::registry::DOT)
}

/// A card's width: room for its name, within reason.
fn width(n: &Node) -> f32 {
    if is_dot(n) {
        return DOT;
    }
    // The icon's side, the letters, and the arrow's or the port's.
    let name = 35.0 + 8.4 * n.name.chars().count() as f32;
    if is_pill(n) { (name + 14.0).clamp(PILL, WIDEST) } else { (name + 24.0).clamp(CARD, WIDEST) }
}

fn parse_colour(hex: &str) -> Color32 {
    Color32::from_hex(hex).unwrap_or(token::LINE)
}

/// One line of text, cut with … at `width`.
fn line(p: &Painter, text: &str, font: FontId, colour: Color32, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, colour);
    job.wrap.max_width = width.max(1.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    p.layout_job(job)
}

/// A straight wire from `a` with an arrow at `b`.
fn arrow_wire(p: &Painter, a: Pos2, b: Pos2, stroke: Stroke, zoom: f32, dashed: bool) {
    let d = b - a;
    let len = d.length();
    if len < 1.0 {
        return;
    }
    let dir = d / len;
    let size = (11.0 * zoom).clamp(6.0, 16.0).min(len);
    let neck = b - dir * size;
    if dashed {
        p.extend(Shape::dashed_line(&[a, neck], stroke, 6.0, 4.0));
    } else {
        p.line_segment([a, neck], stroke);
    }
    let side = vec2(-dir.y, dir.x) * size * 0.5;
    p.add(Shape::convex_polygon(vec![b, neck + side, neck - side], stroke.color, Stroke::NONE));
}

fn tag_font(zoom: f32) -> FontId {
    FontId::new((11.0 * zoom).max(8.5), FontFamily::Proportional)
}

/// How big a name's tag is.
fn tag_size(p: &Painter, text: &str, zoom: f32) -> Vec2 {
    let g = line(p, text, tag_font(zoom), token::TEXT, 160.0 * zoom.max(0.6));
    g.size() + vec2(8.0, 2.0) * zoom.max(0.6)
}

/// A wire's or an arrow's name, on a dark tag; amber when it is asked for.
fn name_tag(p: &Painter, r: Rect, text: &str, zoom: f32, asked: bool) {
    let ink = if asked { token::ACCENT } else { token::TEXT };
    let g = line(p, text, tag_font(zoom), ink, 160.0 * zoom.max(0.6));
    p.rect_filled(r, 3.0, token::BG.gamma_multiply(0.85));
    p.galley(r.center() - g.size() / 2.0, g, ink);
}

fn dashed_rect(r: Rect, stroke: Stroke) -> Vec<Shape> {
    let p = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    Shape::dashed_line(&p, stroke, 6.0, 4.0)
}

fn node_pos(n: &Node) -> Vec2 {
    vec2(n.pos[0] as f32, n.pos[1] as f32)
}

impl GraphView {
    /// The level shown.
    #[must_use]
    pub fn level(&self) -> Level {
        self.level.unwrap_or(Level::Root)
    }

    /// The open groups in display order, shared by the header and graph panel.
    pub(crate) fn group_path<'a>(&self, comp: &'a Comp) -> Vec<(Id, &'a str)> {
        let mut path = Vec::new();
        let mut at = self.level();
        while let Level::In(id) = at {
            let Some(parent) = comp.level_of(id) else { break };
            let Some(node) = comp.graph_at(parent).ok().and_then(|graph| graph.nodes.get(&id)) else { break };
            path.push((id, node.name.as_str()));
            at = parent;
        }
        path.reverse();
        path
    }

    /// Shows `level`: framed the first time, then where it was left.
    pub fn show_level(&mut self, level: Level) {
        self.level = Some(level);
        self.drag = None;
    }

    /// Another comp opened.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Frames `nodes`, or every node when it is empty.
    pub fn frame(&mut self, nodes: Vec<Id>) {
        self.frame_next = Some(nodes);
        (self.asked, self.before) = (None, None);
    }

    /// Brings both ends of a wire that is to be made into view, with their
    /// ports lit. [`GraphView::back`] puts the view back.
    pub fn show_both(&mut self, from: Source, node: Id, input: &str) {
        let key = self.camera_key();
        let (camera, framed) = (self.cameras.get(&key).copied(), self.framed.get(&key).cloned());
        self.before.get_or_insert(Before { unfolded: self.unfolded, key, camera, framed });
        self.unfolded = true;
        self.frame_next = Some(vec![from.node, node]);
        self.asked = Some((from, node, input.to_owned()));
    }

    /// Whether [`GraphView::show_both`] moved the view.
    #[must_use]
    pub fn moved(&self) -> bool {
        self.before.is_some()
    }

    /// The view as it was before both ends were shown.
    pub fn back(&mut self) {
        self.asked = None;
        let Some(b) = self.before.take() else { return };
        self.unfolded = b.unfolded;
        match b.camera {
            Some(c) => drop(self.cameras.insert(b.key, c)),
            None => drop(self.cameras.remove(&b.key)),
        }
        match b.framed {
            Some(f) => drop(self.framed.insert(b.key, f)),
            None => drop(self.framed.remove(&b.key)),
        }
    }

    /// The wire into `node`'s `input` as last drawn, on screen: where it
    /// leaves its source and the tip of its arrow.
    #[must_use]
    pub fn wire(&self, node: Id, input: &str) -> Option<[Pos2; 2]> {
        self.lines.iter().find(|l| l.node == node && l.input == input).map(|l| [l.a, l.b])
    }

    /// Shows a refusal at `at` for a few seconds.
    pub fn refuse(&mut self, text: String, hint: Option<String>, at: Pos2, now: f64) {
        self.notice = Some((text, hint, at, now + 6.0));
    }

    /// Whether something is being dragged.
    #[must_use]
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Cancels a drag in progress; whether there was one.
    pub fn cancel(&mut self) -> bool {
        self.drag.take().is_some()
    }

    /// Points on screen to one graph unit.
    #[must_use]
    pub fn zoom(&self) -> f32 {
        self.camera().zoom
    }

    /// The same middle at another zoom.
    pub fn zoom_to(&mut self, zoom: f32) {
        let mut c = self.camera();
        c.zoom = zoom.clamp(*ZOOM.start(), *ZOOM.end());
        self.set_camera(c);
    }

    /// Whether the overview shows.
    #[must_use]
    pub fn folded(&self) -> bool {
        self.overview.is_some()
    }

    fn camera_key(&self) -> (Level, bool) {
        (self.level(), self.folded())
    }

    fn camera(&self) -> Camera {
        self.cameras.get(&self.camera_key()).copied().unwrap_or(Camera { centre: Vec2::ZERO, zoom: 1.0 })
    }

    /// The artist moves the camera: it stays there when the pane changes.
    fn set_camera(&mut self, c: Camera) {
        if c != self.camera() {
            self.framed.remove(&self.camera_key());
        }
        self.cameras.insert(self.camera_key(), c);
    }

    /// Whether a card has its picture over its name.
    fn pictured(&self, scene: &GraphScene<'_>, n: &Node) -> bool {
        let room = match self.cards {
            Cards::Full => true,
            Cards::Sources => is_source(n),
            Cards::Names => false,
        };
        room && scene.thumbs.is_some() && !is_dot(n) && !is_pill(n) && !self.folded()
    }

    /// Whether a card is its name over its kind, in a pane with no room for
    /// its picture.
    fn compact(&self, scene: &GraphScene<'_>, n: &Node) -> bool {
        let tight = scene.thumbs.is_some() && !self.pictured(scene, n);
        !is_dot(n) && !is_pill(n) && (self.folded() || tight)
    }

    /// Whether the overview gives a card a small picture.
    fn small_picture(&self, scene: &GraphScene<'_>, n: &Node) -> bool {
        self.folded() && scene.thumbs.is_some() && self.compact(scene, n) && is_source(n)
    }

    /// The top left of a card, in the graph units drawn in: the node's own
    /// place, with a compact card in the middle of the room its picture
    /// would take, so its wires stay straight; or its place in the overview.
    fn corner(&self, scene: &GraphScene<'_>, id: Id, n: &Node) -> Vec2 {
        if let Some(o) = &self.overview {
            let half = vec2(self.wide(scene, n), self.body(scene, n)) / 2.0;
            return o.places.get(&id).copied().unwrap_or_default().to_vec2() - half;
        }
        let lift = if self.compact(scene, n) { (NAME + PICTURE - COMPACT) / 2.0 } else { 0.0 };
        node_pos(n) + vec2(0.0, lift)
    }

    /// A card's width.
    fn wide(&self, scene: &GraphScene<'_>, n: &Node) -> f32 {
        width(n) + if self.small_picture(scene, n) { SMALL.x - 12.0 } else { 0.0 }
    }

    /// Chooses what the cards show for the pane's room, and whether it is
    /// the overview: in a short pane, where that shows the whole level a
    /// good deal larger.
    fn arrange(&mut self, scene: &GraphScene<'_>, graph: &Graph, view: Rect) {
        if self.drag.is_some() {
            return;
        }
        self.cards = match view.width() {
            w if w < NARROWER => Cards::Names,
            w if w < NARROW => Cards::Sources,
            _ => Cards::Full,
        };
        let was = self.overview.take();
        self.can_fold = false;
        if view.height() < SHORT - SHELF_ROW && graph.nodes.len() > 2 {
            // With a change set, what it adds as well as what it removes.
            let mut all = graph.clone();
            if let Some(g) = scene.staged.and_then(|(s, _)| s.graph_at(self.level()).ok()) {
                all.nodes.extend(g.nodes.iter().map(|(i, n)| (*i, n.clone())));
            }
            let down = fit(self.bounds(scene, graph, &[]), view);
            // Its cards are measured as the overview draws them.
            self.overview = Some(Overview::default());
            let size = |_: Id, n: &Node| vec2(self.wide(scene, n), self.body(scene, n));
            let places = crate::fold::fold(&all, &size, &|b| fit(b, view));
            let across = fit(crate::fold::bounds(&places, &all, &size), view);
            self.can_fold = across >= down * 1.25;
            self.overview = (self.can_fold && !self.unfolded).then(|| {
                let mut own = Rect::NOTHING;
                for n in graph.nodes.values() {
                    own = own.union(Rect::from_min_size(node_pos(n).to_pos2(), vec2(width(n), NAME + PICTURE)));
                }
                Overview { places, spare: own.right_top().to_vec2() + vec2(50.0, 0.0) }
            });
            if self.folded() && was.as_ref().map(|w| &w.places) != self.overview.as_ref().map(|o| &o.places) {
                self.cameras.remove(&self.camera_key());
            }
        }
    }

    fn to_screen(&self, p: Vec2) -> Pos2 {
        let (c, r) = (self.camera(), self.rect.unwrap_or(Rect::ZERO));
        r.center() + (p - c.centre) * c.zoom
    }

    fn to_graph(&self, p: Pos2) -> Vec2 {
        let (c, r) = (self.camera(), self.rect.unwrap_or(Rect::ZERO));
        c.centre + (p - r.center()) / c.zoom
    }

    /// Where a node added now goes: under the pointer when it is over the
    /// graph, or in the middle of the view.
    #[must_use]
    pub fn place(&self, pointer: Option<Pos2>) -> [f64; 2] {
        if let Some(o) = &self.overview {
            // The overview's places aren't the comp's.
            return [f64::from(o.spare.x.round()), f64::from(o.spare.y.round())];
        }
        let r = self.rect.unwrap_or(Rect::ZERO);
        let at = pointer.filter(|p| r.contains(*p)).unwrap_or(r.center());
        let g = self.to_graph(at) - vec2(CARD, PICTURE + NAME) / 2.0;
        [f64::from(g.x.round()), f64::from(g.y.round())]
    }

    /// A card's picture and name, without its open settings, in graph
    /// units.
    fn body(&self, scene: &GraphScene<'_>, node: &Node) -> f32 {
        if is_dot(node) {
            DOT
        } else if self.compact(scene, node) {
            COMPACT
        } else if self.pictured(scene, node) {
            NAME + PICTURE
        } else {
            NAME
        }
    }

    /// A card's size in graph units.
    fn size(&self, scene: &GraphScene<'_>, id: Id, node: &Node) -> Vec2 {
        let mut s = vec2(self.wide(scene, node), self.body(scene, node));
        if self.open.contains(&id) && scene.props.comp.node(id).is_some() {
            s = vec2(OPEN_CARD, s.y + self.heights.get(&id).copied().unwrap_or(120.0));
        }
        s
    }

    fn card(&self, scene: &GraphScene<'_>, comp: &Comp, id: Id, node: &Node) -> Card {
        let zoom = self.camera().zoom;
        let ports = comp.ports(scene.props.registry, id).unwrap_or(Ports { inputs: Vec::new(), outputs: Vec::new() });
        let mut pos = self.corner(scene, id, node);
        match &self.drag {
            Some(Drag::Nodes { by }) if scene.selection.contains(&id) => pos += *by,
            Some(Drag::Backdrop { nodes, by, .. }) if nodes.contains(&id) => pos += *by,
            _ => {}
        }
        let rect = Rect::from_min_size(self.to_screen(pos), self.size(scene, id, node) * zoom);
        let dot = is_dot(node);
        // An open card's side inputs stay beside its picture and name.
        let mid = pos2(rect.center().x, rect.min.y + self.body(scene, node) * zoom / 2.0);
        let mut sides = sides(&ports, dot);
        let named = named(&sides);
        if let Some(o) = self.overview.as_ref().filter(|_| !dot) {
            // From the left or above, whichever its source is; one with
            // nothing in it where it's out of the way.
            let above = |s: &Source| o.places.get(&s.node).zip(o.places.get(&id)).is_some_and(|(a, b)| a.y < b.y - 1.0);
            let wired = |name: &str| node.inputs.get(name).and_then(Option::as_ref);
            let left = ports.inputs.iter().any(|(n, _)| wired(n).is_some_and(|s| !above(s)));
            for ((name, _), side) in ports.inputs.iter().zip(&mut sides) {
                *side = match (wired(name), *side) {
                    (Some(s), _) if above(s) => Side::Top,
                    (Some(_), _) => Side::Left,
                    (None, Side::Right) => Side::Bottom,
                    (None, _) if left => Side::Top,
                    (None, _) => Side::Left,
                };
            }
        }
        let tops = sides.iter().filter(|s| **s == Side::Top).count() as f32;
        let mut k = 0.0;
        let mut inputs = Vec::new();
        let mut faces = Vec::new();
        for ((name, spec), side) in ports.inputs.iter().zip(&sides) {
            let (at, face) = match side {
                Side::Top => {
                    k += 1.0;
                    (pos2(rect.min.x + rect.width() * k / (tops + 1.0), rect.min.y), DOWN)
                }
                Side::Left => (pos2(rect.min.x, mid.y), RIGHT),
                Side::Right => (pos2(rect.max.x, mid.y), LEFT),
                Side::Bottom => (pos2(mid.x, rect.max.y), -DOWN),
                Side::Centre => (mid, Vec2::ZERO),
            };
            inputs.push((name.clone(), at, spec.ty));
            faces.push(face);
        }
        let m = ports.outputs.len() as f32;
        let outputs = ports
            .outputs
            .iter()
            .enumerate()
            .map(|(j, (name, t))| {
                let part = (j as f32 + 1.0) / (m + 1.0);
                let at = if dot {
                    mid
                } else if self.folded() {
                    pos2(rect.max.x, rect.min.y + 2.0 * (mid.y - rect.min.y) * part)
                } else {
                    pos2(rect.min.x + rect.width() * part, rect.max.y)
                };
                (name.clone(), at, *t)
            })
            .collect();
        Card { id, rect, mid, dot, tips: vec![None; inputs.len()], named, inputs, faces, outputs }
    }

    /// Where each wired input's arrow lands: on the card's edge, on the
    /// straight line from its source.
    fn aim_inputs(graph: &Graph, cards: &mut [Card]) {
        let mut tips = Vec::new();
        for (ci, c) in cards.iter().enumerate() {
            let Some(n) = graph.nodes.get(&c.id) else { continue };
            for (i, (name, ..)) in c.inputs.iter().enumerate() {
                let Some(src) = n.inputs.get(name).and_then(Option::as_ref) else { continue };
                let Some(from) = cards.iter().find(|f| f.id == src.node) else { continue };
                if let Some((a, tip)) = ends(from, &src.port, c, i) {
                    tips.push((ci, i, tip, (tip - a).normalized()));
                }
            }
        }
        for (ci, i, tip, dir) in tips {
            cards[ci].tips[i] = Some((tip, dir));
        }
    }

    /// The wire held by a drag, not drawn where it was.
    fn held_wire(&self) -> Option<(Id, &str)> {
        match &self.drag {
            Some(Drag::Wire(Wire::From { off: Some((id, input)), .. })) => Some((*id, input.as_str())),
            Some(Drag::Wire(Wire::To { node, input, held: true })) => Some((*node, input.as_str())),
            Some(Drag::NewDot { node, input, .. }) => Some((*node, input.as_str())),
            _ => None,
        }
    }

    /// Where a dragged node goes so a wire to one it is wired to runs
    /// straight up and down or across, when it is near: the move `by`, put
    /// right.
    fn snapped(&self, scene: &GraphScene<'_>, graph: &Graph, by: Vec2) -> Vec2 {
        let reach = SNAP / self.camera().zoom;
        let moving: BTreeSet<Id> = scene.selection.iter().copied().collect();
        let middle =
            |id: Id, n: &Node| self.corner(scene, id, n) + vec2(self.size(scene, id, n).x, self.body(scene, n)) / 2.0;
        let (mut x, mut y): (Option<f32>, Option<f32>) = (None, None);
        for (&id, n) in graph.nodes.iter().filter(|(id, _)| moving.contains(id)) {
            let at = middle(id, n) + by;
            let sources = n.inputs.values().flatten().map(|s| s.node);
            let fed = graph.nodes.iter().filter(|(_, m)| m.inputs.values().flatten().any(|s| s.node == id));
            for other in sources.chain(fed.map(|(i, _)| *i)).filter(|o| !moving.contains(o)) {
                let Some(m) = graph.nodes.get(&other) else { continue };
                let d = middle(other, m) - at;
                if d.x.abs() < reach && x.is_none_or(|b| d.x.abs() < b.abs()) {
                    x = Some(d.x);
                }
                if d.y.abs() < reach && y.is_none_or(|b| d.y.abs() < b.abs()) {
                    y = Some(d.y);
                }
            }
        }
        by + vec2(x.unwrap_or(0.0), y.unwrap_or(0.0))
    }

    /// The wire under a dragged node, when it is one node with no wires of
    /// its own: letting go there puts it into that wire.
    fn wire_under(&self, scene: &GraphScene<'_>, graph: &Graph, cards: &[Card]) -> Option<(Id, String)> {
        let [id] = scene.selection else { return None };
        let n = graph.nodes.get(id)?;
        let wired = n.inputs.values().any(Option::is_some)
            || graph.nodes.values().any(|m| m.inputs.values().flatten().any(|s| s.node == *id));
        if wired || !matches!(self.drag, Some(Drag::Nodes { .. })) {
            return None;
        }
        let at = cards.iter().find(|c| c.id == *id)?.mid;
        let reach = (16.0 * self.camera().zoom).max(8.0);
        self.lines
            .iter()
            .filter(|l| l.node != *id && l.source.node != *id)
            .map(|l| (l, l.near(at).0))
            .filter(|(_, d)| *d < reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(l, _)| (l.node, l.input.clone()))
    }

    /// Draws the level and returns what was asked for.
    #[allow(clippy::too_many_lines)]
    pub fn ui(&mut self, ui: &mut Ui, scene: &GraphScene<'_>, fields: &mut Fields) -> Vec<Ask> {
        let mut asks = Vec::new();
        let comp = scene.props.comp;
        if comp.graph_at(self.level()).is_err() {
            // The group shown is gone, undone or removed.
            self.show_level(Level::Root);
        }
        let Ok(graph) = comp.graph_at(self.level()) else { return asks };
        // One whose settings went, such as a group's last knob, is shut, so
        // nothing below asks again.
        let registry = scene.props.registry;
        self.open.retain(|id| comp.node(*id).is_none_or(|n| props::opens(comp, registry, n)));
        let whole = ui.available_rect_before_wrap();
        let path = self.group_path(comp);
        let trail = if path.is_empty() { 0.0 } else { 32.0_f32.min(whole.height().max(0.0)) };
        let short = whole.height() - trail < SHORT || self.lesson;
        let tall = if short { SHELF_ROW } else { SHELF_HEIGHT };
        let (shelf, rest) = whole.split_top_bottom_at_y(whole.top() + tall.min((whole.height() - trail) / 2.0));
        let (nav, view) = rest.split_top_bottom_at_y(rest.top() + trail);
        group_navigation(ui, nav, &path, &mut asks);
        self.rect = Some(view);
        ui.set_clip_rect(view.intersect(ui.clip_rect()));
        self.arrange(scene, graph, view);
        if !self.cameras.contains_key(&self.camera_key()) {
            self.frame_next.get_or_insert_with(Vec::new);
        }
        // A pane that changed size shows the same nodes, while the artist
        // hasn't moved the camera; once the pointer lets go of its edge.
        if let Some((which, size)) = self.framed.get(&self.camera_key())
            && self.drag.is_none()
            && !ui.input(|i| i.pointer.any_down())
            && (view.width() / size.x - 1.0).abs().max((view.height() / size.y - 1.0).abs()) > 0.15
        {
            self.frame_next.get_or_insert_with(|| which.clone());
        }
        if let Some(which) = self.frame_next.take() {
            self.frame_nodes(scene, graph, &which);
        }

        let back = ui.interact(view, ui.scope_id().with("graph"), Sense::click_and_drag());
        self.navigate(ui, &back);
        let painter = ui.painter().clone();
        painter.rect_filled(view, 0.0, token::BG);

        if !self.folded() {
            self.stages(&painter, scene, graph);
            self.backdrops(ui, graph, &mut asks);
        }

        // The open cards and the selection go on top.
        let mut order: Vec<(&Id, &Node)> = graph.nodes.iter().collect();
        order.sort_by_key(|(id, _)| (self.open.contains(id), scene.selection.contains(id)));
        let mut cards: Vec<Card> = order.iter().map(|(id, n)| self.card(scene, comp, **id, n)).collect();
        Self::aim_inputs(graph, &mut cards);
        // Only a card that shows a picture has one rendered.
        let drawn = cards.iter().zip(&order).filter(|(c, (_, n))| {
            let picture = self.pictured(scene, n) || self.small_picture(scene, n);
            c.rect.intersects(view) && (picture || scene.thumbs.is_none())
        });
        self.visible = drawn.map(|(c, _)| c.id).collect();
        self.into_wire = self.wire_under(scene, graph, &cards);
        self.labels.clear();
        self.solid.clear();
        // Made, or an end of it gone: nothing to point at.
        let made = |(s, n, i): &(Source, Id, String)| {
            !graph.nodes.contains_key(&s.node)
                || graph.nodes.get(n).is_none_or(|n| n.inputs.get(i).is_some_and(|i| i.as_ref() == Some(s)))
        };
        if self.asked.as_ref().is_some_and(made) {
            self.asked = None;
        }
        self.lines = self.wires(&painter, scene, graph, &cards);
        let target = self.wire_target(ui, scene, &cards);
        for (card, (_, node)) in cards.iter().zip(&order) {
            self.draw_card(ui, scene, card, node, target.as_ref(), fields, &mut asks);
        }
        if let Some((staged, changes)) = scene.staged {
            self.ghosts(&painter, scene, staged, changes, &cards);
        }
        self.name_wires(&painter, view, &cards);
        self.clearance(&painter, scene, graph, &cards);
        self.loose_wire(ui, &painter, &cards, target.as_ref());
        self.wire_hand(ui, scene, &back, &painter, &mut asks);
        self.background(ui, &back, &painter, &cards, &mut asks);
        self.finish(ui, scene, graph, target, &mut asks);

        if let Some(d) = back.dnd_release_payload::<RecipeDrag>() {
            let at = ui.input(|i| i.pointer.interact_pos());
            asks.push(Ask::Recipe { id: d.0.clone(), pos: Some(self.place(at)) });
        }
        if graph.nodes.is_empty() {
            let text = if self.lesson {
                "Build the comp the learner starts with: add a node from the shelf above."
            } else {
                "Start with Read above, or drop footage or a recipe here. Tab finds any node."
            };
            let font = FontId::proportional(theme::UI_SIZE);
            painter.text(view.center(), egui::Align2::CENTER_CENTER, text, font, token::MUTED);
        }
        self.shelf(ui, shelf, short, scene, &mut asks);
        self.show_notice(ui);
        asks
    }

    /// The room `which` take, or everything when it is empty.
    fn bounds(&self, scene: &GraphScene<'_>, graph: &Graph, which: &[Id]) -> Rect {
        let mut bounds = Rect::NOTHING;
        for (id, n) in graph.nodes.iter().filter(|(id, _)| which.is_empty() || which.contains(id)) {
            bounds = bounds.union(Rect::from_min_size(self.corner(scene, *id, n).to_pos2(), self.size(scene, *id, n)));
        }
        if which.is_empty() {
            if let Some((staged, changes)) = scene.staged
                && let Ok(g) = staged.graph_at(self.level())
            {
                for (id, n) in g.nodes.iter().filter(|(id, _)| changes.added.contains(id)) {
                    let at = self.corner(scene, *id, n).to_pos2();
                    bounds = bounds.union(Rect::from_min_size(at, self.size(scene, *id, n)));
                }
            }
            for b in graph.backdrops.values().filter(|_| !self.folded()) {
                let [x, y, w, h] = b.rect.map(|v| v as f32);
                bounds = bounds.union(Rect::from_min_size(pos2(x, y), vec2(w, h)));
            }
        }
        bounds
    }

    fn frame_nodes(&mut self, scene: &GraphScene<'_>, graph: &Graph, which: &[Id]) {
        let view = self.rect.unwrap_or(Rect::ZERO);
        // In the overview, all of it: that is what it's for.
        let bounds = self.bounds(scene, graph, if self.folded() { &[] } else { which });
        let camera = if bounds.is_positive() {
            let zoom = fit(bounds, view);
            Camera { centre: bounds.center().to_vec2() + vec2(0.0, edge(view) * 0.2 / zoom), zoom }
        } else {
            Camera { centre: Vec2::ZERO, zoom: 1.0 }
        };
        self.cameras.insert(self.camera_key(), camera);
        self.framed.insert(self.camera_key(), (which.to_vec(), view.size()));
    }

    /// The wheel zooms about the pointer; the middle button, or Alt and the
    /// left, pans.
    fn navigate(&mut self, ui: &Ui, back: &Response) {
        let (pointer, scroll, pinch, middle, delta) = ui.input(|i| {
            (
                i.pointer.interact_pos(),
                i.smooth_scroll_delta.y,
                i.zoom_delta(),
                i.pointer.middle_down(),
                i.pointer.delta(),
            )
        });
        let over = back.contains_pointer() || ui.rect_contains_pointer(back.rect);
        let mut c = self.camera();
        if over
            && (scroll != 0.0 || pinch != 1.0)
            && fields_idle(ui)
            && let Some(p) = pointer
        {
            let at = self.to_graph(p);
            c.zoom = (c.zoom * (scroll / 400.0).exp() * pinch).clamp(*ZOOM.start(), *ZOOM.end());
            c.centre = at - (p - back.rect.center()) / c.zoom;
        }
        let alt = ui.input(|i| i.modifiers.alt) && back.dragged_by(PointerButton::Primary);
        if (middle && over) || alt {
            c.centre -= delta / c.zoom;
        }
        self.set_camera(c);
    }

    /// Inside a recipe's group, its stages: each an outline round its nodes
    /// with its label.
    fn stages(&self, p: &Painter, scene: &GraphScene<'_>, graph: &Graph) {
        let Level::In(g) = self.level() else { return };
        let Some(r) = scene.props.comp.node(g).and_then(|n| n.recipe.as_ref()) else { return };
        let Ok((recipe, _)) = scene.props.recipes.get(&r.id) else { return };
        let zoom = self.camera().zoom;
        for s in &recipe.stages {
            let mut bounds = Rect::NOTHING;
            for (id, n) in &graph.nodes {
                if n.recipe_key.as_ref().is_some_and(|k| s.nodes.contains(k)) && !is_port(n) {
                    bounds = bounds.union(self.card(scene, scene.props.comp, *id, n).rect);
                }
            }
            if !bounds.is_positive() {
                continue;
            }
            let pad = 5.0 * zoom;
            // The title keeps a readable size zoomed out, so its room does too.
            let size = (12.0 * zoom).max(9.0);
            let r = Rect::from_min_max(bounds.min - vec2(pad, size * 1.5 + pad), bounds.max + vec2(pad, pad));
            p.rect(r, 6.0, token::SURFACE_1.gamma_multiply(0.6), Stroke::new(1.0, token::LINE), StrokeKind::Inside);
            let font = FontId::new(size, theme::semibold());
            let g = line(p, &s.label, font, token::MUTED, r.width() - 12.0 * zoom);
            p.galley(r.min + vec2(8.0 * zoom, 3.0), g, token::MUTED);
        }
    }

    fn backdrops(&mut self, ui: &mut Ui, graph: &Graph, asks: &mut Vec<Ask>) {
        let zoom = self.camera().zoom;
        let painter = ui.painter().clone();
        for (id, b) in &graph.backdrops {
            let [x, y, w, h] = b.rect.map(|v| v as f32);
            let (mut pos, mut size) = (vec2(x, y), vec2(w, h));
            match &self.drag {
                Some(Drag::Backdrop { id: d, by, .. }) if d == id => pos += *by,
                Some(Drag::Resize { id: d, by }) if d == id => size = (size + *by).max(vec2(80.0, 60.0)),
                _ => {}
            }
            let r = Rect::from_min_size(self.to_screen(pos), size * zoom);
            let colour = parse_colour(&b.colour);
            painter.rect(r, 6.0, colour.gamma_multiply(0.25), Stroke::new(1.0, colour), StrokeKind::Inside);
            let title = Rect::from_min_size(r.min, vec2(r.width(), 26.0 * zoom));
            let font = FontId::new((14.0 * zoom).max(9.0), theme::semibold());
            let g = line(&painter, &b.label, font, token::TEXT, r.width() - 16.0 * zoom);
            painter.galley(title.min + vec2(8.0, 5.0) * zoom, g, token::TEXT);

            let grab = ui
                .interact(title, ui.scope_id().with(("backdrop", id)), Sense::click_and_drag())
                .accessible_name(format!("Backdrop {}", b.label))
                .on_hover_text("Drag to move with the nodes. Right-click to edit the label and colour.");
            if grab.drag_started_by(PointerButton::Primary) {
                // The nodes whose corner is on it move with it.
                let area = Rect::from_min_size(pos2(x, y), vec2(w, h));
                let on = graph.nodes.iter().filter(|(_, n)| area.contains(node_pos(n).to_pos2())).map(|(i, _)| *i);
                self.drag = Some(Drag::Backdrop { id: *id, nodes: on.collect(), by: Vec2::ZERO });
            }
            // A normal context menu closes as soon as the artist clicks in the text field.
            egui::Popup::context_menu(&grab)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| backdrop_menu(ui, *id, b, grab.secondary_clicked(), asks));
            let corner = Rect::from_min_max(r.max - Vec2::splat(14.0), r.max);
            let size_grab = ui
                .interact(corner, ui.scope_id().with(("resize", id)), Sense::drag())
                .on_hover_cursor(egui::CursorIcon::ResizeNwSe);
            painter.line_segment(
                [corner.left_bottom() + vec2(2.0, -3.0), corner.right_top() + vec2(-3.0, 2.0)],
                Stroke::new(1.5, colour),
            );
            if size_grab.drag_started() {
                self.drag = Some(Drag::Resize { id: *id, by: Vec2::ZERO });
            }
        }
    }

    /// The wires, straight as Nuke's, each with its arrow and, where a node
    /// has several inputs, its name. Returns them as drawn, to be grabbed.
    fn wires(&mut self, p: &Painter, scene: &GraphScene<'_>, graph: &Graph, cards: &[Card]) -> Vec<Line> {
        let zoom = self.camera().zoom;
        let held = self.held_wire().map(|(id, i)| (id, i.to_owned()));
        let mut lines = Vec::new();
        for card in cards {
            let Some(n) = graph.nodes.get(&card.id) else { continue };
            for (i, (input, ..)) in card.inputs.iter().enumerate() {
                let Some(src) = n.inputs.get(input).and_then(Option::as_ref) else { continue };
                if held.as_ref().is_some_and(|(id, h)| *id == card.id && h == input) {
                    continue;
                }
                let Some(from) = cards.iter().find(|c| c.id == src.node) else { continue };
                let Some((a, b)) = ends(from, &src.port, card, i) else { continue };
                let here = Some((card.id, input.clone()));
                let hot = self.hover_wire == here || self.into_wire == here;
                let lit = hot || scene.selection.contains(&card.id) || scene.selection.contains(&src.node);
                let colour = if lit { token::ACCENT } else { WIRE };
                let w = if hot { 3.4 } else { 2.2 };
                arrow_wire(p, a, b, Stroke::new((w * zoom).clamp(1.2, 4.0), colour), zoom, false);
                if hot {
                    // Both its ends, so it can be followed across the graph.
                    for c in [from, card] {
                        let ring = Stroke::new(1.5, token::ACCENT);
                        p.rect_stroke(c.rect, CORNER * zoom, ring, StrokeKind::Outside);
                    }
                    p.circle_filled(a, (4.5 * zoom).clamp(3.0, 7.0), token::ACCENT);
                }
                let dir = (b - a).normalized();
                let head = (11.0 * zoom).clamp(6.0, 16.0);
                self.solid.push(Rect::from_center_size(b - dir * head / 2.0, Vec2::splat(head)));
                if zoom > NAMES {
                    let layer = layer_of(n, input);
                    let text = match (&layer, card.named[i]) {
                        (Some(l), true) => Some(format!("{}: {l}", port_name(input))),
                        (Some(l), false) => Some(l.clone()),
                        (None, true) => Some(port_name(input)),
                        (None, false) => None,
                    };
                    // `in` says nothing by itself: only beside another, or
                    // when its wire is asked about.
                    let main = |k: &str| k != "mask" && n.inputs.get(k).is_some_and(Option::is_some);
                    let lone = layer.is_none() && input == "in" && n.inputs.keys().filter(|k| main(k)).count() < 2;
                    let need = match () {
                        () if hot => Need::Asked,
                        () if input.len() == 1 => Need::Main,
                        () => Need::Wired,
                    };
                    let text = text.or_else(|| hot.then(|| port_name(input))).filter(|_| hot || !lone);
                    if let Some(text) = text {
                        let size = tag_size(p, &text, zoom);
                        self.labels.push(Label { text, need, places: labels::along([a, b], size, head) });
                    }
                    // An output other than the main one says which.
                    if from.outputs.first().is_some_and(|(o, ..)| *o != src.port) {
                        let size = tag_size(p, &src.port, zoom);
                        let places = labels::along([b, a], size, 8.0 * zoom);
                        self.labels.push(Label { text: src.port.clone(), need, places });
                    }
                }
                lines.push(Line { node: card.id, input: input.clone(), source: src.clone(), a, b });
            }
        }
        lines
    }

    /// Puts the names of the wires and ports where they cover nothing.
    fn name_wires(&mut self, p: &Painter, view: Rect, cards: &[Card]) {
        let zoom = self.camera().zoom;
        let solid: Vec<Rect> = cards.iter().map(|c| c.rect.expand(1.0)).chain(self.solid.iter().copied()).collect();
        let wires: Vec<labels::Segment> = self.lines.iter().map(|l| [l.a, l.b]).collect();
        let places = labels::place(&self.labels, view, &solid, &wires);
        self.tags.clear();
        for (l, at) in self.labels.iter().zip(places) {
            if let Some(r) = at {
                name_tag(p, r, &l.text, zoom, l.need == Need::Asked);
                self.tags.push((l.text.clone(), r));
            }
        }
    }

    /// While cards are moved: a line through the middles of two that a wire
    /// now joins straight, and the room around a card one is too close to.
    fn clearance(&self, p: &Painter, scene: &GraphScene<'_>, graph: &Graph, cards: &[Card]) {
        if !matches!(self.drag, Some(Drag::Nodes { .. })) || self.folded() {
            return;
        }
        let zoom = self.camera().zoom;
        let (moved, still): (Vec<&Card>, Vec<&Card>) = cards.iter().partition(|c| scene.selection.contains(&c.id));
        for c in &still {
            let near = c.rect.expand(CLEAR * zoom);
            if moved.iter().any(|m| m.rect.intersects(near)) {
                p.extend(dashed_rect(near, Stroke::new(1.0, token::WARN)));
            }
        }
        let feeds = |a: &Card, b: &Card| {
            graph.nodes.get(&b.id).is_some_and(|n| n.inputs.values().flatten().any(|s| s.node == a.id))
        };
        let guide = Stroke::new(1.0, token::ACCENT.gamma_multiply(0.45));
        let view = self.rect.unwrap_or(p.clip_rect());
        for m in &moved {
            for c in still.iter().filter(|c| feeds(m, c) || feeds(c, m)) {
                if (m.mid.x - c.mid.x).abs() < 0.5 {
                    p.vline(m.mid.x, view.y_range(), guide);
                }
                if (m.mid.y - c.mid.y).abs() < 0.5 {
                    p.hline(view.x_range(), m.mid.y, guide);
                }
            }
        }
    }

    /// The port a dragged wire would connect to now: the nearest input's
    /// arrow, or an output's handle, or else the card under the pointer.
    fn wire_target(&self, ui: &Ui, scene: &GraphScene<'_>, cards: &[Card]) -> Option<(Id, String, bool)> {
        let Some(Drag::Wire(w)) = &self.drag else { return None };
        let at = ui.input(|i| i.pointer.interact_pos())?;
        let comp = scene.props.comp;
        let zoom = self.camera().zoom;
        let reach = (16.0 * zoom).max(10.0);
        // The topmost card first.
        let mut under = cards.iter().rev().filter(|c| c.rect.expand(12.0).contains(at));
        match w {
            Wire::From { source, .. } => {
                let ty = comp.ports(scene.props.registry, source.node).ok()?.output(&source.port)?;
                let near = cards
                    .iter()
                    .filter(|c| c.id != source.node)
                    .flat_map(|c| (0..c.inputs.len()).map(move |i| (c, i)))
                    .map(|(c, i)| (c, i, c.grab(i, zoom).distance(at)))
                    .filter(|x| x.2 < reach)
                    .min_by(|a, b| a.2.total_cmp(&b.2));
                if let Some((c, i, _)) = near {
                    return Some((c.id, c.inputs[i].0.clone(), c.inputs[i].2.accepts(ty)));
                }
                // Over the card: the first input that fits, a free one first.
                let card = under.find(|c| c.id != source.node)?;
                let node = comp.node(card.id)?;
                let free = |n: &str| node.inputs.get(n).is_none_or(Option::is_none);
                let fits = || card.inputs.iter().filter(|(_, _, t)| t.accepts(ty));
                let pick = fits().find(|(n, ..)| free(n)).or_else(|| fits().next()).or_else(|| card.inputs.first())?;
                Some((card.id, pick.0.clone(), pick.2.accepts(ty)))
            }
            Wire::To { node, input, .. } => {
                let want = comp.ports(scene.props.registry, *node).ok()?.input(input)?.ty;
                let want = if comp.node(*node).is_some_and(is_dot) { None } else { Some(want) };
                let takes = |t: PortType| want.is_none_or(|w| w.accepts(t));
                let near = cards
                    .iter()
                    .filter(|c| c.id != *node && !c.dot)
                    .flat_map(|c| c.outputs.iter().map(move |o| (c, o)))
                    .map(|(c, o)| (c, o, o.1.distance(at)))
                    .filter(|x| x.2 < reach)
                    .min_by(|a, b| a.2.total_cmp(&b.2));
                if let Some((c, o, _)) = near {
                    return Some((c.id, o.0.clone(), takes(o.2)));
                }
                let card = under.find(|c| c.id != *node)?;
                let pick = card.outputs.iter().find(|(_, _, t)| takes(*t)).or_else(|| card.outputs.first())?;
                Some((card.id, pick.0.clone(), takes(pick.2)))
            }
        }
    }

    /// The wire being dragged, from its fixed end to the pointer or to the
    /// port it would connect to.
    fn loose_wire(&self, ui: &Ui, p: &Painter, cards: &[Card], target: Option<&(Id, String, bool)>) {
        let Some(at) = ui.input(|i| i.pointer.interact_pos()) else { return };
        let zoom = self.camera().zoom;
        let find = |id: Id| cards.iter().find(|c| c.id == id);
        let colour = if target.is_some_and(|(_, _, ok)| !ok) { token::ERROR } else { token::ACCENT };
        let stroke = Stroke::new((2.4 * zoom).clamp(1.5, 3.5), colour);
        match &self.drag {
            Some(Drag::Wire(Wire::From { source, .. })) => {
                let to = target.and_then(|(id, port, _)| {
                    let c = find(*id)?;
                    let i = c.index(port)?;
                    Some(c.edge(c.aim(i), find(source.node)?.mid))
                });
                let b = to.unwrap_or(at);
                if let Some(a) = find(source.node).and_then(|c| c.leaves(&source.port, b)) {
                    arrow_wire(p, a, b, stroke, zoom, false);
                }
            }
            Some(Drag::Wire(Wire::To { node, input, .. })) => {
                let Some(c) = find(*node) else { return };
                let Some(i) = c.index(input) else { return };
                let a = target.and_then(|(id, port, _)| find(*id)?.leaves(port, c.mid)).unwrap_or(at);
                arrow_wire(p, a, c.edge(c.aim(i), a), stroke, zoom, false);
            }
            Some(Drag::NewDot { source, node, input }) => {
                let (Some(from), Some(c)) = (find(source.node), find(*node)) else { return };
                let Some(i) = c.index(input) else { return };
                if let Some(a) = from.leaves(&source.port, at) {
                    arrow_wire(p, a, at, stroke, zoom, false);
                }
                arrow_wire(p, at, c.edge(c.aim(i), at), stroke, zoom, false);
                p.circle(at, DOT * zoom / 2.0, token::ACCENT, Stroke::new(1.5, token::BG));
            }
            _ => {}
        }
    }

    /// Taking hold of a wire anywhere along it: near its arrow moves the
    /// input end, near its source the source end. With Ctrl, a diamond on
    /// each wire's middle shows where a Dot can go: a click puts one there,
    /// a drag pulls one out.
    fn wire_hand(&mut self, ui: &Ui, scene: &GraphScene<'_>, back: &Response, p: &Painter, asks: &mut Vec<Ask>) {
        let zoom = self.camera().zoom;
        let reach = GRAB.max(5.0 * zoom);
        let (pointer, ctrl, alt, origin) =
            ui.input(|i| (i.pointer.hover_pos(), i.modifiers.command, i.modifiers.alt, i.pointer.press_origin()));
        let near = |at: Pos2| {
            self.lines
                .iter()
                .map(|l| (l, l.near(at)))
                .filter(|(_, (d, _))| *d < reach)
                .min_by(|a, b| a.1.0.total_cmp(&b.1.0))
                .map(|(l, (_, t))| (l.clone(), t))
        };
        let over = pointer.filter(|_| back.hovered() && self.drag.is_none()).and_then(near);
        let hover = over.as_ref().map(|(l, _)| (l.node, l.input.clone()));
        if hover != self.hover_wire {
            self.hover_wire = hover;
            ui.ctx().request_repaint();
        }
        if over.is_some() {
            ui.ctx().set_cursor_icon(if ctrl { egui::CursorIcon::Copy } else { egui::CursorIcon::Grab });
        }
        if ctrl && self.drag.is_none() && zoom > 0.3 {
            for l in &self.lines {
                let m = l.a + (l.b - l.a) / 2.0;
                let s = 6.0 * zoom.max(0.6);
                let pts = vec![m + vec2(0.0, -s), m + vec2(s, 0.0), m + vec2(0.0, s), m + vec2(-s, 0.0)];
                p.add(Shape::convex_polygon(pts, token::ACCENT, Stroke::new(1.5, token::BG)));
            }
        }
        if back.clicked()
            && ctrl
            && let Some(at) = pointer
            && let Some((l, _)) = near(at)
        {
            // On the diamond, the Dot goes on the middle.
            let m = l.a + (l.b - l.a) / 2.0;
            let at = if m.distance(at) < 10.0 { m } else { at };
            asks.push(self.dot_ask(scene, &l, at));
        }
        if back.drag_started_by(PointerButton::Primary)
            && !alt
            && let Some((l, t)) = origin.and_then(near)
        {
            self.drag = Some(if ctrl {
                Drag::NewDot { source: l.source.clone(), node: l.node, input: l.input.clone() }
            } else if t > 0.5 {
                Drag::Wire(Wire::From { source: l.source.clone(), off: Some((l.node, l.input.clone())) })
            } else {
                Drag::Wire(Wire::To { node: l.node, input: l.input.clone(), held: true })
            });
        }
    }

    /// A Dot put into the wire `l` at `at`, a point on screen.
    fn dot_ask(&self, scene: &GraphScene<'_>, l: &Line, at: Pos2) -> Ask {
        let ty = scene.props.registry.latest(protostar_graph::registry::DOT).map(|m| m.type_ref().to_string());
        let mut g = self.to_graph(at) - Vec2::splat(DOT / 2.0);
        if self.folded() {
            // Halfway between the two nodes' own places.
            let place = |id: Id| scene.props.comp.node(id).map_or(Vec2::ZERO, |n| node_pos(n) + vec2(CARD / 2.0, 30.0));
            g = (place(l.source.node) + place(l.node)) / 2.0;
        }
        let mut request = json!({
            "cmd": "node.add",
            "type": ty.unwrap_or_else(|| "protostar.dot@1".into()),
            "pos": [g.x.round(), g.y.round()],
            "inputs": { "in": { "node": l.source.node, "port": l.source.port } },
            "feeds": [{ "node": l.node, "input": l.input }],
        });
        if let Level::In(group) = self.level() {
            request["graph"] = json!(group);
        }
        Ask::Send { request, at: Some(at) }
    }

    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn draw_card(
        &mut self,
        ui: &mut Ui,
        scene: &GraphScene<'_>,
        card: &Card,
        node: &Node,
        target: Option<&(Id, String, bool)>,
        fields: &mut Fields,
        asks: &mut Vec<Ask>,
    ) {
        let (comp, registry) = (scene.props.comp, scene.props.registry);
        let zoom = self.camera().zoom;
        let id = card.id;
        let selected = scene.selection.contains(&id);
        let opens = props::opens(comp, registry, node);
        let open = opens && self.open.contains(&id);
        let shown = card.rect.intersects(ui.clip_rect());
        let hit = if is_dot(node) { card.rect.expand(5.0) } else { card.rect };
        let resp = ui.interact(hit, ui.scope_id().with(("card", id)), Sense::click_and_drag());
        let manifest = registry.get(&node.ty);
        let what = manifest.map_or(node.ty.id.as_str(), |m| props::type_name(m));
        // A name of the artist's own leaves what the node does unsaid.
        let renamed = manifest.is_some_and(|m| !node.name.starts_with(&m.label) && !node.name.starts_with(what));
        let off = if node.disabled { ", off" } else { "" };
        let timing = crate::footage::Timing::of(&scene.props, id, node);
        let badge = timing.and_then(crate::footage::Timing::badge);
        resp.widget_info(|| {
            // What turns a matte inside out is always told.
            let does = if renamed && node.ty.is(INVERT_ALPHA) { format!(", {what}") } else { String::new() };
            let name = format!("{}{does}{off}", node.name);
            let mut info = egui::WidgetInfo::selected(egui::Role::Button, true, selected, name);
            info.current_text_value = Some(badge.as_ref().map_or_else(|| what.to_owned(), |b| format!("{what} · {b}")));
            info
        });
        self.card_input(ui, scene, card, node, &resp, asks);
        resp.context_menu(|ui| card_menu(ui, scene, id, node, asks));
        if !shown {
            return;
        }
        if is_dot(node) {
            let fill = if selected {
                token::ACCENT
            } else if resp.hovered() {
                token::TEXT
            } else {
                PORT
            };
            ui.painter().circle(card.mid, card.rect.width() / 2.0, fill, Stroke::new(1.5, token::BG));
            self.ports(ui, scene, card, node, target, resp.hovered() || selected);
            return;
        }

        let p = ui.painter().clone();
        let r = card.rect;
        let dim = if node.disabled { 0.45 } else { 1.0 };
        let hovered = ui.rect_contains_pointer(r);
        let round = CORNER * zoom;
        p.rect_filled(r.translate(vec2(0.0, 2.0 * zoom)).expand(zoom), round, Color32::from_black_alpha(70));
        p.rect_filled(r, round, if hovered { token::SURFACE_2 } else { token::SURFACE_1 });
        let kind = Kind::of(&node.ty.id, manifest.map_or("", |m| m.category.as_str()));

        // The picture.
        let pill = is_pill(node);
        let compact = self.compact(scene, node);
        let tall = if self.pictured(scene, node) { PICTURE * zoom } else { 0.0 };
        let top = Rect::from_min_size(r.min, vec2(r.width(), tall));
        if tall > 0.0 {
            self.picture(ui, scene, top, id, kind, dim, round);
        }
        if !selected {
            p.rect_stroke(r, round, Stroke::new(1.0, token::LINE), StrokeKind::Inside);
        }

        // The icon and the name.
        // A pill's name is in its middle; a card's under its picture.
        let y = if pill && !open { r.center().y - NAME * zoom / 2.0 } else { top.max.y };
        let row = Rect::from_min_size(pos2(r.min.x, y), vec2(r.width(), if compact { COMPACT } else { NAME } * zoom));
        let icon = Rect::from_center_size(pos2(row.min.x + 19.0 * zoom, row.center().y), Vec2::splat(16.0 * zoom));
        if zoom > 0.16 {
            let mut x = icon.max.x + 8.0 * zoom;
            if self.small_picture(scene, node) {
                let at = pos2(row.min.x + 6.0 * zoom, row.center().y - SMALL.y * zoom / 2.0);
                self.picture(ui, scene, Rect::from_min_size(at, SMALL * zoom), id, kind, dim, 0.0);
                x = at.x + (SMALL.x + 9.0) * zoom;
            }
            let font = FontId::new(name_size(zoom), theme::semibold());
            let seen = scene.props.comp.viewer.slots.values().any(|n| *n == id);
            let after = if pill && !open || !compact && !opens {
                10.0
            } else if !compact {
                24.0
            } else {
                // The eye's room, and the arrow's under the pointer.
                let arrow = opens && (hovered || open);
                6.0 + if seen || hovered { 26.0 } else { 0.0 } + if arrow { 20.0 } else { 0.0 }
            };
            let mut room = row.max.x - x - after * zoom;
            let mut name = line(&p, &node.name, font.clone(), token::TEXT.gamma_multiply(dim), room);
            if name.elided && zoom < 0.65 && !self.small_picture(scene, node) {
                // Small, the name is worth more than the icon.
                x = row.min.x + 6.0 * zoom;
                room = row.max.x - x - (after - 6.0).max(4.0) * zoom;
                name = line(&p, &node.name, font, token::TEXT.gamma_multiply(dim), room);
            } else if !self.small_picture(scene, node) {
                kind.draw(&p, icon, kind.colour().gamma_multiply(dim));
            }
            let size = name.size();
            // Over its kind, where there's room for both to be read.
            let both = (compact || renamed && !pill) && zoom > 0.6;
            let apart = if compact { (8.0, 9.0) } else { (6.5, 8.5) };
            let y = row.center().y - if both { apart.0 * zoom } else { 0.0 };
            p.galley(pos2(x, y - size.y / 2.0), name, token::TEXT);
            if node.disabled {
                p.line_segment([pos2(x, y), pos2(x + size.x, y)], Stroke::new(1.0, token::TEXT));
            }
            if both {
                let what = if node.disabled { format!("{what} · off") } else { what.to_owned() };
                let font = FontId::new((11.0 * zoom).max(8.5), FontFamily::Proportional);
                let g = line(&p, &what, font, token::MUTED, room);
                p.galley(pos2(x, row.center().y + apart.1 * zoom - g.size().y / 2.0), g, token::MUTED);
            }
        }
        if selected {
            p.rect_stroke(r, round, Stroke::new((2.5 * zoom).clamp(1.5, 3.0), token::ACCENT), StrokeKind::Outside);
        }
        if zoom > 0.16 {
            self.badges(ui, scene, card, node, hovered, badge.as_deref(), asks);
        }
        // A compact card's arrow is before its eye.
        let end = if compact { row.with_max_x(row.max.x - 27.0 * zoom) } else { row };
        if opens {
            self.toggle(ui, end, id, node, open, hovered && !pill || open);
        }
        if open {
            self.parameters(ui, scene, card, row.max.y, node, fields, asks);
        }
        self.ports(ui, scene, card, node, target, hovered || selected);
        if hovered && !open && self.drag.is_none() {
            let s = props::summary(comp, registry, scene.props.recipes, id, scene.props.frame);
            let mut tip = if s == what { what.to_owned() } else { format!("{what} · {s}") };
            if zoom < 0.65 || node.name.chars().count() > 12 {
                // Its name may be small, or cut short.
                tip = format!("{}\n{tip}", node.name);
            }
            if let Some(about) = manifest.and_then(|m| m.summary.as_deref()).filter(|_| self.learning) {
                tip = format!("{tip}\n{about}");
            }
            if let Some(timing) = timing {
                tip = format!("{tip}\n{}", timing.detail(node, scene.props.frame));
            }
            if node.ty.is(INVERT_ALPHA)
                && let Some(s) = crate::roto_panel::unwired(comp, id)
            {
                tip = format!("{tip}\n{s}");
            }
            resp.on_hover_text(tip);
        }
    }

    /// A card's picture: the node's result over checks, or the kind's icon
    /// until there is one.
    #[allow(clippy::too_many_arguments)]
    fn picture(&self, ui: &Ui, scene: &GraphScene<'_>, r: Rect, id: Id, kind: Kind, dim: f32, radius: f32) {
        let zoom = self.camera().zoom;
        let p = ui.painter();
        let round = radius.min(255.0) as u8;
        let corner = egui::CornerRadius { nw: round, ne: round, sw: 0, se: 0 };
        let Some(t) = scene.thumbs.and_then(|t| t.get(&id)) else {
            p.rect_filled(r, corner, token::FIELD);
            let icon = Rect::from_center_size(r.center(), Vec2::splat(26.0 * zoom));
            kind.draw(p, icon, token::MUTED.gamma_multiply(0.35));
            return;
        };
        icons::checks(p, r, 7.0 * zoom);
        // An open card's wider picture shows its middle.
        let ratio = (r.width() / r.height()) / (crate::thumbs::SIZE[0] as f32 / crate::thumbs::SIZE[1] as f32);
        let h = if ratio > 1.0 { 1.0 / ratio } else { 1.0 };
        let uv = Rect::from_min_max(pos2(0.0, 0.5 - h / 2.0), pos2(1.0, 0.5 + h / 2.0));
        if radius > 0.0 {
            corners(p, r, radius, token::BG);
        }
        p.add(egui::epaint::RectShape::filled(r, corner, Color32::WHITE.gamma_multiply(dim)).with_texture(*t, uv));
    }

    /// Over the card's top right: an eye when the viewer shows it, or to
    /// show it. Timing and other status badges sit on the left.
    #[allow(clippy::too_many_arguments)]
    fn badges(
        &mut self,
        ui: &Ui,
        scene: &GraphScene<'_>,
        card: &Card,
        node: &Node,
        hovered: bool,
        timing: Option<&str>,
        asks: &mut Vec<Ask>,
    ) {
        let zoom = self.camera().zoom;
        let (id, r, p) = (card.id, card.rect, ui.painter());
        // On a pill they sit on its top edge, clear of the name.
        let y = if self.pictured(scene, node) { r.min.y + 17.0 * zoom } else { r.min.y };
        let compact = self.compact(scene, node);
        let slots: Vec<&str> =
            scene.props.comp.viewer.slots.iter().filter(|(_, n)| **n == id).map(|(s, _)| s.as_str()).collect();
        let font = FontId::new(11.0 * zoom, theme::semibold());
        let seen = !slots.is_empty();
        if seen || hovered && zoom > 0.4 && !is_port(node) {
            // The slots' numbers, once there is more than the one.
            let text = if seen && slots != ["1"] { slots.join(" ") } else { String::new() };
            let ink = if seen { token::ACCENT_INK } else { token::TEXT };
            let g = line(p, &text, font.clone(), ink, 60.0 * zoom);
            let w = 22.0 * zoom + if text.is_empty() { 0.0 } else { g.size().x + 5.0 * zoom };
            // In a compact card, at the end of its name.
            let y = if compact { card.mid.y } else { y };
            let at = Rect::from_min_size(pos2(r.max.x - w - 7.0 * zoom, y - 11.0 * zoom), vec2(w, 22.0 * zoom));
            let fill = if seen { token::ACCENT } else { Color32::from_black_alpha(170) };
            p.rect_filled(at, 6.0 * zoom, fill);
            let eye = Rect::from_center_size(pos2(at.min.x + 11.0 * zoom, at.center().y), Vec2::splat(15.0 * zoom));
            icons::eye(p, eye, ink);
            p.galley(pos2(at.min.x + 21.0 * zoom, at.center().y - g.size().y / 2.0), g, ink);
            let view = ui
                .interact(at, ui.scope_id().with(("view", id)), Sense::click())
                .accessible_name(format!("View {}", node.name))
                .on_hover_text("Show it in the viewer (1)");
            if view.clicked() {
                asks.push(Ask::View(id));
            }
        }
        let solid = &mut self.solid;
        let mut x = r.min.x + 8.0 * zoom;
        let mut chip = |text: &str, colour: Color32| {
            let g = line(p, text, font.clone(), colour, 90.0 * zoom);
            let at = Rect::from_min_size(pos2(x, y - 9.0 * zoom), vec2(g.size().x + 10.0 * zoom, 18.0 * zoom));
            p.rect_filled(at, 5.0 * zoom, Color32::from_black_alpha(190));
            solid.push(at);
            p.galley(at.min + vec2(5.0 * zoom, (at.height() - g.size().y) / 2.0), g, colour);
            x = at.max.x + 4.0 * zoom;
        };
        if let Some(text) = timing {
            chip(text, if node.disabled { token::MUTED } else { token::STAGED });
        }
        if let Some((text, bad, fresh)) = scene.badges.get(&id) {
            let colour = [token::OK, token::WARN, token::ERROR][usize::from((*bad).min(2))];
            chip(text, if *fresh { colour } else { token::MUTED });
        }
        if node.params.values().any(|v| !v.keys().is_empty()) {
            chip("◆", token::ACCENT);
        }
        if node.params.values().any(|v| v.has_expr()) {
            chip("=", token::ACCENT);
        }
    }

    /// The arrow that opens the card to its common settings.
    fn toggle(&mut self, ui: &Ui, row: Rect, id: Id, node: &Node, open: bool, shown: bool) {
        let zoom = self.camera().zoom;
        if zoom < 0.4 {
            return;
        }
        let r = Rect::from_center_size(row.right_center() - vec2(15.0, 0.0) * zoom, vec2(22.0, 24.0) * zoom);
        let verb = if open { "Close" } else { "Open" };
        let resp = ui
            .interact(r, ui.scope_id().with(("toggle", id)), Sense::click())
            .accessible_name(format!("{verb} {}'s card", node.name));
        if shown {
            let (c, s) = (r.center(), 3.6 * zoom);
            let up = if open { -1.0 } else { 1.0 };
            let pts = vec![c + vec2(-s, -s * 0.5 * up), c + vec2(0.0, s * 0.55 * up), c + vec2(s, -s * 0.5 * up)];
            let colour = if resp.hovered() { token::TEXT } else { token::MUTED };
            ui.painter().add(Shape::line(pts, Stroke::new((1.6 * zoom).max(1.0), colour)));
        }
        if resp.clicked() {
            self.flip(id);
        }
    }

    /// Opens a card to its common settings, or closes it.
    fn flip(&mut self, id: Id) {
        if !self.open.remove(&id) {
            self.open.insert(id);
        }
    }

    /// A card's inputs and outputs: each input taken hold of by its arrow,
    /// or, with nothing in it, a short arrow to drag; each output a handle on
    /// the bottom edge.
    #[allow(clippy::too_many_lines)]
    fn ports(
        &mut self,
        ui: &mut Ui,
        scene: &GraphScene<'_>,
        card: &Card,
        node: &Node,
        target: Option<&(Id, String, bool)>,
        near: bool,
    ) {
        let zoom = self.camera().zoom;
        let comp = scene.props.comp;
        let known = comp.ports(scene.props.registry, card.id).ok();
        // While a wire is dragged, the ports that would take it light up.
        let looking = match &self.drag {
            Some(Drag::Wire(Wire::From { source, .. })) if source.node != card.id => comp
                .ports(scene.props.registry, source.node)
                .ok()
                .and_then(|p| p.output(&source.port))
                .map(|t| (true, t)),
            Some(Drag::Wire(Wire::To { node, input, .. })) if *node != card.id => comp
                .ports(scene.props.registry, *node)
                .ok()
                .and_then(|p| p.input(input).map(|s| s.ty))
                .map(|t| (false, t)),
            _ => None,
        };
        // Never too small to take hold of, while there's room for it.
        let size = (16.0 * zoom).clamp(if zoom > 0.4 { 14.0 } else { 10.0 }, 22.0);
        for (i, (name, anchor, ty)) in card.inputs.iter().enumerate() {
            let connected = node.inputs.get(name).is_some_and(Option::is_some);
            if card.dot && !connected {
                // A Dot is wired by dropping a wire on it.
                continue;
            }
            let face = card.faces[i];
            let stub = *anchor - face * STUB * zoom;
            let grab = if connected {
                Rect::from_center_size(card.grab(i, zoom), Vec2::splat(size))
            } else {
                Rect::from_two_pos(stub, *anchor).expand((size * 0.35).max(6.0))
            };
            let resp = ui
                .interact(grab, ui.scope_id().with(("input", card.id, name)), Sense::drag())
                .on_hover_cursor(egui::CursorIcon::Grab)
                .accessible_name(format!("{}.{name}", node.name));
            let fits = looking.is_some_and(|(to_input, t)| to_input && ty.accepts(t));
            let hit = target.is_some_and(|(id, n, _)| *id == card.id && n == name)
                && looking.is_some_and(|(to_input, _)| to_input);
            let asked = self.asked.as_ref().is_some_and(|(_, id, i)| *id == card.id && i == name);
            let lit = fits || hit || asked || resp.hovered();
            if asked {
                let at = stub + (*anchor - stub) * 0.5;
                ui.painter().circle_stroke(at, size * 0.9, Stroke::new(1.5, token::ACCENT));
            }
            // One that may be left alone shows only when it's wanted.
            let spare = !connected && known.as_ref().and_then(|k| k.input(name)).is_some_and(|s| s.optional);
            if !connected && !(spare && !lit && !near) {
                let colour = if lit {
                    token::ACCENT
                } else if spare {
                    PORT.gamma_multiply(0.55)
                } else {
                    PORT
                };
                let w = if hit { 2.6 } else { 1.8 };
                arrow_wire(ui.painter(), stub, *anchor, Stroke::new((w * zoom).clamp(1.0, 3.0), colour), zoom, false);
                if (card.named[i] || lit) && zoom > NAMES {
                    let text = port_name(name);
                    let size = tag_size(ui.painter(), &text, zoom);
                    // At the arrow's tail, or beside it.
                    let off = |v: Vec2| v * (size.x * v.x.abs() + size.y * v.y.abs()) / 2.0;
                    let side = vec2(-face.y, face.x);
                    let middle = stub + face * 8.0 * zoom;
                    let beside = off(side) * 1.2 + side * 5.0 * zoom;
                    let places = [stub - off(face) - face * 2.0, middle + beside, middle - beside]
                        .map(|c| Rect::from_center_size(c, size));
                    let need = if lit { Need::Asked } else { Need::Spare };
                    self.labels.push(Label { text, need, places: places.to_vec() });
                    self.solid.push(Rect::from_two_pos(stub, *anchor).expand(3.0 * zoom));
                }
            } else if connected && (lit || hit) {
                ui.painter().circle_stroke(card.grab(i, zoom), size * 0.45, Stroke::new(1.5, token::ACCENT));
            }
            if resp.drag_started_by(PointerButton::Primary) {
                let source = node.inputs.get(name).cloned().flatten();
                self.drag = Some(Drag::Wire(match source {
                    Some(source) => Wire::From { source, off: Some((card.id, name.clone())) },
                    None => Wire::To { node: card.id, input: name.clone(), held: false },
                }));
            }
            resp.on_hover_text(format!("{} · {ty}", port_name(name)));
        }
        if card.dot {
            // A Dot branches by Shift and a drag; it has no handle of its own.
            return;
        }
        let radius = (4.5 * zoom).clamp(2.0, 8.0);
        for (name, at, ty) in &card.outputs {
            let grab = Rect::from_center_size(*at, Vec2::splat(size));
            let resp = ui
                .interact(grab, ui.scope_id().with(("output", card.id, name)), Sense::drag())
                .on_hover_cursor(egui::CursorIcon::Crosshair)
                .accessible_name(format!("{}.{name}", node.name));
            let fits = looking.is_some_and(|(to_input, t)| !to_input && t.accepts(*ty));
            let hit = target.is_some_and(|(id, n, _)| *id == card.id && n == name)
                && looking.is_some_and(|(to_input, _)| !to_input);
            let asked = self.asked.as_ref().is_some_and(|(s, ..)| s.node == card.id && s.port == *name);
            let lit = fits || hit || asked || resp.hovered();
            if asked {
                ui.painter().circle_stroke(*at, size * 0.9, Stroke::new(1.5, token::ACCENT));
            }
            let ring = if lit { token::ACCENT } else { PORT };
            self.solid.push(Rect::from_center_size(*at, Vec2::splat(radius * 2.0 + 2.0)));
            let grow = if hit { 1.5 } else { 1.0 };
            // A matte or mask is a square, so it isn't told by colour.
            if matches!(ty, PortType::Matte | PortType::Mask) {
                let s = Rect::from_center_size(*at, Vec2::splat(radius * 1.8 * grow));
                ui.painter().rect(s, 1.0, ring, Stroke::new(1.5, token::BG), StrokeKind::Middle);
            } else {
                ui.painter().circle(*at, radius * grow, ring, Stroke::new(1.5, token::BG));
            }
            if card.outputs.len() > 1 && (near || lit) && zoom > 0.45 {
                let size = tag_size(ui.painter(), name, zoom);
                let below = Rect::from_center_size(*at + vec2(0.0, 8.0 * zoom + size.y / 2.0), size);
                let aside = vec2(size.x * 0.75, 0.0);
                let places = vec![below, below.translate(aside), below.translate(-aside)];
                let need = if lit { Need::Asked } else { Need::Spare };
                self.labels.push(Label { text: name.clone(), need, places });
            }
            if resp.drag_started_by(PointerButton::Primary) {
                self.drag =
                    Some(Drag::Wire(Wire::From { source: Source { node: card.id, port: name.clone() }, off: None }));
            }
            resp.on_hover_text(format!("{name} · {ty}"));
        }
    }

    /// An open card's common settings, the manifest's `quick`. Every one is
    /// in Properties.
    #[allow(clippy::too_many_arguments)]
    fn parameters(
        &mut self,
        ui: &mut Ui,
        scene: &GraphScene<'_>,
        card: &Card,
        top: f32,
        node: &Node,
        fields: &mut Fields,
        asks: &mut Vec<Ask>,
    ) {
        let zoom = self.camera().zoom;
        if zoom < 0.45 {
            return;
        }
        let area = Rect::from_min_max(
            pos2(card.rect.min.x + 8.0 * zoom, top + 2.0 * zoom),
            pos2(card.rect.max.x - 8.0 * zoom, top + 4000.0),
        );
        let mut style = (**ui.style()).clone();
        for f in style.text_styles.values_mut() {
            f.size *= zoom;
        }
        style.spacing.item_spacing *= zoom;
        style.spacing.button_padding *= zoom;
        style.spacing.interact_size *= zoom;
        style.spacing.icon_width *= zoom;
        style.spacing.icon_width_inner *= zoom;
        style.spacing.icon_spacing *= zoom;
        style.spacing.slider_rail_height *= zoom;
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(area).style(style).id_salt(("params", card.id)));
        for r in props::quick(&scene.props, card.id) {
            props::row(&mut inner, props::CARD, &scene.props, &r, fields, asks);
        }
        let all = egui::RichText::new("All settings").small().color(token::MUTED);
        let all = inner.add(egui::Button::new(all).frame(false));
        if all.accessible_name(format!("All of {}'s settings", node.name)).clicked() {
            asks.push(Ask::Select(vec![card.id]));
            asks.push(Ask::Act(Action::ShowProperties));
        }
        let h = (inner.min_rect().height() / zoom + 14.0).round();
        if self.heights.insert(card.id, h) != Some(h) {
            ui.ctx().request_repaint();
        }
    }

    fn card_input(
        &mut self,
        ui: &Ui,
        scene: &GraphScene<'_>,
        card: &Card,
        node: &Node,
        resp: &Response,
        asks: &mut Vec<Ask>,
    ) {
        let id = card.id;
        let selected = scene.selection.contains(&id);
        let add = ui.input(|i| i.modifiers.shift || i.modifiers.command);
        if resp.double_clicked() {
            if node.is_group() {
                asks.push(Ask::Level(Level::In(id)));
            } else if props::opens(scene.props.comp, scene.props.registry, node) {
                self.flip(id);
            } else {
                // Nothing to open to: it is there to be edited in the viewer
                // or Properties.
                asks.push(Ask::Select(vec![id]));
            }
        } else if resp.clicked() {
            let mut s = scene.selection.to_vec();
            if add {
                s.retain(|x| *x != id);
                if !selected {
                    s.push(id);
                }
            } else {
                s = vec![id];
            }
            asks.push(Ask::Select(s));
        } else if resp.secondary_clicked() && !selected {
            asks.push(Ask::Select(vec![id]));
        }
        if resp.drag_started_by(PointerButton::Primary) && is_dot(node) && ui.input(|i| i.modifiers.shift) {
            self.drag = Some(Drag::Wire(Wire::From { source: Source { node: id, port: "out".into() }, off: None }));
            return;
        }
        if resp.drag_started_by(PointerButton::Primary) && !ui.input(|i| i.modifiers.alt) {
            if !selected {
                asks.push(Ask::Select(vec![id]));
            }
            if self.folded() {
                // Its places aren't the comp's, so there's nothing to move.
                let (text, hint) = ("The overview lays the nodes out itself.", "Turn Overview off to move them.");
                let at = ui.input(|i| i.pointer.interact_pos()).unwrap_or(resp.rect.center());
                self.refuse(text.into(), Some(hint.into()), at, ui.input(|i| i.time));
                return;
            }
            self.drag = Some(Drag::Nodes { by: Vec2::ZERO });
        }
    }

    /// The staged copy over the comp: added nodes and changed wires dashed
    /// in cyan, removed nodes struck through, edited ones outlined.
    fn ghosts(&self, p: &Painter, scene: &GraphScene<'_>, staged: &Comp, changes: &Changes, cards: &[Card]) {
        let Ok(graph) = staged.graph_at(self.level()) else { return };
        let zoom = self.camera().zoom;
        let edge = Stroke::new(1.5, token::STAGED);
        for c in cards {
            if changes.removed.contains(&c.id) {
                p.extend(dashed_rect(c.rect, edge));
                p.line_segment([c.rect.left_center(), c.rect.right_center()], edge);
            } else if changes.edited.contains(&c.id) {
                p.extend(dashed_rect(c.rect.expand(3.0), edge));
            }
        }
        let mut ghosts = Vec::new();
        for (id, n) in graph.nodes.iter().filter(|(id, _)| changes.added.contains(id)) {
            let c = self.card(scene, staged, *id, n);
            p.rect_filled(c.rect, CORNER * zoom, token::SURFACE_1.gamma_multiply(0.6));
            p.extend(dashed_rect(c.rect, edge));
            let font = FontId::new(13.0 * zoom, theme::semibold());
            let colour = token::STAGED.gamma_multiply(0.9);
            let g = line(p, &n.name, font, colour, c.rect.width() - 16.0 * zoom);
            p.galley(c.rect.min + vec2(10.0, 8.0) * zoom, g, colour);
            let s = props::summary(staged, scene.props.registry, scene.props.recipes, *id, scene.props.frame);
            let font = FontId::new(11.0 * zoom, FontFamily::Proportional);
            let g = line(p, &s, font, token::MUTED.gamma_multiply(0.6), c.rect.width() - 16.0 * zoom);
            p.galley(c.rect.min + vec2(10.0, 24.0) * zoom, g, token::MUTED);
            ghosts.push(c);
        }
        let find = |id: Id| ghosts.iter().chain(cards).find(|c| c.id == id);
        for (id, input, src) in &changes.wires {
            let Some(b) = find(*id).and_then(|c| c.input(input)) else { continue };
            match src {
                Some(s) => {
                    if let Some(a) = find(s.node).and_then(|c| c.leaves(&s.port, b)) {
                        arrow_wire(p, a, b, edge, zoom, true);
                    }
                }
                // Disconnected: a cross on the input.
                None => {
                    for d in [vec2(5.0, 5.0), vec2(5.0, -5.0)] {
                        p.line_segment([b - d, b + d], edge);
                    }
                }
            }
        }
    }

    /// The empty graph: a click deselects, a drag selects by a box.
    fn background(&mut self, ui: &Ui, back: &Response, p: &Painter, cards: &[Card], asks: &mut Vec<Ask>) {
        let add = ui.input(|i| i.modifiers.shift || i.modifiers.command);
        if back.clicked() && !add {
            asks.push(Ask::Select(Vec::new()));
        }
        if back.drag_started_by(PointerButton::Primary)
            && self.drag.is_none()
            && !ui.input(|i| i.modifiers.alt)
            && let Some(at) = ui.input(|i| i.pointer.press_origin())
        {
            self.drag = Some(Drag::Box { from: self.to_graph(at) });
        }
        if let (Some(Drag::Box { from }), Some(at)) = (&self.drag, ui.input(|i| i.pointer.interact_pos())) {
            let r = Rect::from_two_pos(self.to_screen(*from), at);
            p.rect(r, 0.0, token::ACCENT.gamma_multiply(0.1), Stroke::new(1.0, token::ACCENT), StrokeKind::Inside);
            if !ui.input(|i| i.pointer.any_down()) {
                let inside = cards.iter().filter(|c| c.rect.intersects(r)).map(|c| c.id);
                asks.push(Ask::Select(inside.collect()));
                self.drag = None;
            }
        }
    }

    /// Moves what is dragged with the pointer; on release, the command.
    fn finish(
        &mut self,
        ui: &Ui,
        scene: &GraphScene<'_>,
        graph: &Graph,
        target: Option<(Id, String, bool)>,
        asks: &mut Vec<Ask>,
    ) {
        // The last place the pointer was, kept when it is let go outside.
        let (pressed, down, at) = ui.input(|i| {
            (i.pointer.press_origin(), i.pointer.any_down(), i.pointer.interact_pos().unwrap_or(self.drag_from))
        });
        if let Some(p) = pressed {
            self.drag_from = p;
        }
        let moved = (at - self.drag_from) / self.camera().zoom;
        let snapped = self.snapped(scene, graph, moved);
        match &mut self.drag {
            Some(Drag::Nodes { by }) => *by = snapped,
            Some(Drag::Backdrop { by, .. } | Drag::Resize { by, .. }) => *by = moved,
            None => return,
            _ => {}
        }
        if down {
            return;
        }
        let whole = |v: Vec2| [f64::from(v.x.round()), f64::from(v.y.round())];
        match self.drag.take() {
            Some(Drag::Nodes { by }) if whole(by) != [0.0, 0.0] => {
                let shift = json!({"cmd": "node.move", "nodes": scene.selection, "delta": whole(by)});
                let into =
                    self.into_wire.take().and_then(|(n, i)| self.lines.iter().find(|l| l.node == n && l.input == i));
                match (into, scene.selection) {
                    (Some(l), [id]) => asks.push(into_wire(scene, *id, l, shift, at)),
                    _ => asks.push(Ask::send(shift)),
                }
            }
            Some(Drag::NewDot { source, node, input }) => {
                let l = Line { node, input, source, a: at, b: at };
                asks.push(self.dot_ask(scene, &l, at));
            }
            Some(Drag::Backdrop { id, nodes, by }) if whole(by) != [0.0, 0.0] => {
                let Some(b) = graph.backdrops.get(&id) else { return };
                let d = whole(by);
                let rect = [b.rect[0] + d[0], b.rect[1] + d[1], b.rect[2], b.rect[3]];
                let mut requests = vec![json!({"cmd": "backdrop.set", "backdrop": id, "rect": rect})];
                if !nodes.is_empty() {
                    requests.push(json!({"cmd": "node.move", "nodes": nodes, "delta": d}));
                }
                asks.push(Ask::Together { label: format!("Move {}", b.label), requests, at: None });
            }
            Some(Drag::Resize { id, by }) => {
                let Some(b) = graph.backdrops.get(&id) else { return };
                let d = whole(by);
                let rect = [b.rect[0], b.rect[1], (b.rect[2] + d[0]).max(80.0), (b.rect[3] + d[1]).max(60.0)];
                asks.push(Ask::send(json!({"cmd": "backdrop.set", "backdrop": id, "rect": rect})));
            }
            Some(Drag::Wire(w)) => asks.extend(drop_wire(scene.props.comp, w, target, at)),
            _ => {}
        }
    }

    /// The zoom, Frame all and what the cards show, at the shelf's right end
    /// so they cover no node. Where they don't all fit they are in a menu.
    /// Returns the width taken.
    fn controls(&mut self, ui: &mut Ui, row: Rect, pictures: bool) -> f32 {
        let layout = egui::Layout::right_to_left(egui::Align::Center);
        let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(layout).id_salt("graph controls"));
        bar.spacing_mut().item_spacing.x = 2.0;
        bar.spacing_mut().button_padding = vec2(7.0, 2.0);
        bar.spacing_mut().interact_size.y = 24.0;
        let quiet = |t: egui::RichText| egui::Button::new(t).frame_when_inactive(false);
        let wide = row.width() > 880.0;
        let mut c = self.camera();
        let step = |z: f32, by: f32| (z * by).clamp(*ZOOM.start(), *ZOOM.end());
        let display = menu_button(&mut bar, "Display").on_hover_text("What the graph shows, and its zoom");
        egui::Popup::menu(&display).show(|ui| {
            ui.set_min_width(170.0);
            if ui.button("Frame all nodes").clicked() {
                self.frame(Vec::new());
            }
            if ui.button("Closer").clicked() {
                c.zoom = step(c.zoom, 1.25);
            }
            if ui.button("Farther").clicked() {
                c.zoom = step(c.zoom, 0.8);
            }
            if ui.button("Zoom to 100%").clicked() {
                c.zoom = 1.0;
            }
            if !wide {
                ui.separator();
                self.shows(ui, pictures);
            }
        });
        if wide {
            self.shows(&mut bar, pictures);
            bar.add_space(6.0);
        }
        if row.width() > 330.0 {
            if bar.add(quiet("Frame all".into())).on_hover_text("Every node in view").clicked() {
                self.frame(Vec::new());
                ui.ctx().request_repaint();
            }
            if bar.add(quiet("+".into())).accessible_name("Zoom in").clicked() {
                c.zoom = step(c.zoom, 1.25);
            }
            let text = egui::RichText::new(format!("{:.0}%", c.zoom * 100.0)).font(theme::mono());
            if bar.add(quiet(text).min_size(vec2(46.0, 0.0))).on_hover_text("Back to 100%").clicked() {
                c.zoom = 1.0;
            }
            if bar.add(quiet("−".into())).accessible_name("Zoom out").clicked() {
                c.zoom = step(c.zoom, 0.8);
            }
        }
        if (c.zoom - self.camera().zoom).abs() > 1e-4 {
            self.set_camera(c);
        }
        bar.min_rect().width()
    }

    /// What the cards show: pictures, and the overview in a short pane.
    fn shows(&mut self, ui: &mut Ui, pictures: bool) {
        let tip = "Pictures on the nodes. Off, nodes are smaller and nothing is rendered for them: \
                   lighter on a big graph.";
        if ui.selectable_label(pictures, "Pictures").on_hover_text(tip).clicked() {
            self.pictures_switched = true;
        }
        let tip = "The same nodes and wires laid out from left to right, to see them all in a short pane. \
                   Where you put them in the graph stays as it is.";
        if self.can_fold && ui.selectable_label(self.folded(), "Overview").on_hover_text(tip).clicked() {
            self.unfolded = self.folded();
        }
    }

    fn show_notice(&mut self, ui: &Ui) {
        let now = ui.input(|i| i.time);
        let Some((text, hint, at, until)) = &self.notice else { return };
        if now > *until || ui.input(|i| i.pointer.any_pressed()) {
            self.notice = None;
            return;
        }
        egui::Area::new(egui::Id::unique("graph notice"))
            .fixed_pos(*at + vec2(12.0, 8.0))
            .order(egui::Order::Tooltip)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(320.0);
                    ui.colored_label(token::ERROR, text);
                    if let Some(h) = hint {
                        ui.colored_label(token::MUTED, h);
                    }
                });
            });
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
    }
}

/// How tall the node shelf is: its tabs, and a row of nodes.
pub const SHELF_HEIGHT: f32 = 64.0;
/// In a short pane: one row, the kinds in a menu.
const SHELF_ROW: f32 = 38.0;

/// The room kept over and under what is framed, less in a short pane.
fn edge(view: Rect) -> f32 {
    (view.height() * 0.4).min(64.0)
}

/// The zoom that fits `bounds` in `view`, with room for the controls
/// floating over it.
fn fit(bounds: Rect, view: Rect) -> f32 {
    if !bounds.is_positive() {
        return 1.0;
    }
    let room = (view.size() - vec2(64.0, edge(view))).max(vec2(50.0, 50.0));
    (room.x / bounds.width()).min(room.y / bounds.height()).clamp(0.2, 1.0)
}

/// The shelf's tabs, and the categories each holds. The first holds the
/// nodes used most; the last, the recipes.
pub const SHELF: [(&str, &[&str]); 11] = [
    ("Common", &[]),
    ("Read and write", &["input-output"]),
    ("Merge", &["composite"]),
    ("Colour", &["colour"]),
    ("Filter", &["filter"]),
    ("Matte", &["matte"]),
    ("Transform", &["spatial", "transform"]),
    ("Draw and make", &["generate"]),
    ("Channels", &["channels"]),
    ("Time", &["time"]),
    ("Recipes", &[]),
];

/// The nodes used most, on the shelf's first tab.
const COMMON: [&str; 10] = ["read", "write", "merge", "grade", "roto", "blur", "glow", "transform", "shape", "text"];

/// The node types a shelf tab holds, in order.
pub fn shelf_nodes(registry: &protostar_graph::Registry, tab: usize) -> Vec<std::sync::Arc<protostar_graph::Manifest>> {
    match SHELF.get(tab) {
        Some((_, [])) if tab == 0 => {
            COMMON.iter().filter_map(|n| registry.latest(&format!("protostar.{n}")).cloned()).collect()
        }
        Some((_, cats)) => {
            let mut all: Vec<_> = registry
                .latest_all()
                .filter(|m| cats.contains(&m.category.as_str()))
                .filter(|m| m.id != protostar_graph::registry::INPUT && m.id != protostar_graph::registry::OUTPUT)
                .cloned()
                .collect();
            all.sort_by(|a, b| a.label.cmp(&b.label));
            all
        }
        None => Vec::new(),
    }
}

/// What a node is for, and what else it is called: a shelf button's tip.
pub fn node_tip(m: &protostar_graph::Manifest) -> String {
    let about = protostar_commands::brief(m)["about"].as_str().unwrap_or_default().to_owned();
    let also: Vec<&str> =
        m.aka.iter().map(String::as_str).filter(|a| *a != m.label && *a != props::type_name(m)).take(4).collect();
    let mut tip = format!("Add {} after the selected node.", props::type_name(m));
    if m.id == INVERT_ALPHA {
        tip = "Add Invert Alpha on a new branch after the selected node.".into();
    }
    if !about.is_empty() {
        tip = format!("{about}\n{tip}");
    }
    if !also.is_empty() {
        tip = format!("{tip} Also called {}.", also.join(", "));
    }
    tip
}

/// Keep the way out of a group beside the nodes, even in a narrow graph.
fn group_navigation(ui: &mut Ui, rect: Rect, path: &[(Id, &str)], asks: &mut Vec<Ask>) {
    let Some((&(_, current), parents)) = path.split_last() else { return };
    let (up, name) = parents.last().map_or((Level::Root, "Main graph"), |&(id, name)| (Level::In(id), name));
    let row = rect.shrink2(vec2(8.0, 0.0));
    let along = egui::Layout::left_to_right(egui::Align::Center);
    let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("group path").max_rect(row).layout(along));
    ui.set_clip_rect(rect.intersect(ui.clip_rect()));
    ui.painter().rect_filled(rect, 0.0, token::WINDOW);
    ui.spacing_mut().item_spacing.x = 4.0;
    ui.spacing_mut().button_padding = vec2(6.0, 3.0);

    let mut button = egui::Button::new("↑  Up");
    if row.width() >= 300.0 {
        button = button.shortcut_text("Esc");
    }
    if ui.add(button).accessible_name("Up one level").on_hover_text(format!("Up to {name} (Esc)")).clicked() {
        asks.push(Ask::Level(up));
    }

    let separator = |ui: &mut Ui| {
        ui.label(egui::RichText::new("›").color(token::MUTED));
    };
    let link = |ui: &mut Ui, name: &str| {
        ui.add(egui::Button::new(name).frame_when_inactive(false))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(format!("Go to {name}"))
            .clicked()
    };
    // Reserve room for the current name. In a very narrow pane the root
    // moves into the same menu as the intermediate groups.
    let compact = ui.available_width() < 170.0;
    if !compact {
        if link(&mut ui, "Main graph") {
            asks.push(Ask::Level(Level::Root));
        }
        separator(&mut ui);
    }
    let width = |s: &str| ui.painter().layout_no_wrap(s.to_owned(), theme::body(), token::TEXT).size().x;
    let step = width("›") + 2.0 * (ui.spacing().button_padding.x + ui.spacing().item_spacing.x);
    let needed: f32 = parents.iter().map(|(_, name)| width(name) + step).sum();
    if compact || (!parents.is_empty() && needed + width(current).clamp(64.0, 140.0) > ui.available_width()) {
        let more = ui.button("…").accessible_name("Graph levels").on_hover_text("Go to a parent graph");
        egui::Popup::menu(&more).show(|ui| {
            if compact && ui.button("Main graph").clicked() {
                asks.push(Ask::Level(Level::Root));
            }
            for &(id, name) in parents {
                if ui.button(name).clicked() {
                    asks.push(Ask::Level(Level::In(id)));
                }
            }
        });
        separator(&mut ui);
    } else {
        for &(id, name) in parents {
            if link(&mut ui, name) {
                asks.push(Ask::Level(Level::In(id)));
            }
            separator(&mut ui);
        }
    }
    ui.add_space(ui.spacing().button_padding.x);
    let here = egui::RichText::new(current).family(theme::semibold()).color(token::ACCENT);
    ui.add(egui::Label::new(here).truncate()).on_hover_text(format!("Current group · {current}"));
}

/// A quiet button that opens a menu, with a caret at its end.
fn menu_button(ui: &mut Ui, text: &str) -> Response {
    let font = FontId::proportional(theme::UI_SIZE);
    let g = ui.painter().layout_no_wrap(text.to_owned(), font, token::TEXT);
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 30.0, 24.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
    face(ui, r, &resp);
    let at = r.left_center() + vec2(8.0, -g.size().y / 2.0);
    ui.painter().galley(at, g, token::TEXT);
    crate::controls::caret(ui.painter(), r.right_center() - vec2(12.0, 0.0), token::MUTED);
    resp
}

/// The ground of a button that has one only under the pointer, and its edge
/// when the keyboard is on it.
fn face(ui: &Ui, r: Rect, resp: &Response) {
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, 4.0, token::SURFACE_2);
    }
    if resp.has_focus() {
        ui.painter().rect_stroke(r, 4.0, Stroke::new(1.0, token::ACCENT), StrokeKind::Inside);
    }
}

/// A shelf button's width: its icon, its name and the space around them.
fn shelf_width(ui: &Ui, label: &str) -> f32 {
    ui.painter().layout_no_wrap(label.to_owned(), FontId::proportional(theme::UI_SIZE), token::TEXT).size().x + 34.0
}

/// A node or a recipe on the shelf.
struct Item {
    kind: Kind,
    label: String,
    name: String,
    tip: String,
    ask: Ask,
}

impl Item {
    /// Its button: the kind's icon and the name.
    fn button(&self, ui: &mut Ui) -> bool {
        let font = FontId::proportional(theme::UI_SIZE);
        let text = ui.painter().layout_no_wrap(self.label.clone(), font, token::TEXT);
        let (b, resp) = ui.allocate_exact_size(vec2(text.size().x + 34.0, 24.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &self.name));
        let resp = resp.on_hover_text(&self.tip);
        face(ui, b, &resp);
        let icon = Rect::from_center_size(b.left_center() + vec2(14.0, 0.0), Vec2::splat(14.0));
        self.kind.draw(ui.painter(), icon, self.kind.colour());
        ui.painter().galley(b.left_center() + vec2(26.0, -text.size().y / 2.0), text, token::TEXT);
        resp.clicked()
    }
}

/// How many of `widths` fit in `room`, keeping `more` of it for a menu when
/// they don't all.
#[must_use]
pub fn fitting(widths: &[f32], room: f32, more: f32) -> usize {
    if widths.iter().sum::<f32>() <= room {
        return widths.len();
    }
    let mut used = more;
    let fits = |w: &&f32| {
        used += **w;
        used <= room
    };
    widths.iter().take_while(fits).count()
}

impl GraphView {
    /// The node shelf across the top: the kinds of node, the graph's own
    /// controls, and a button for each node of the open kind, which adds one
    /// after the selection. In a short pane it is all on one row. Nothing is
    /// cut off: what doesn't fit is in the menu at the end.
    fn shelf(&mut self, ui: &mut Ui, rect: Rect, short: bool, scene: &GraphScene<'_>, asks: &mut Vec<Ask>) {
        if rect.height() < 20.0 {
            return;
        }
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt("node shelf"));
        ui.set_clip_rect(rect);
        ui.painter().rect_filled(rect, 0.0, token::SURFACE_1);
        let pictures = scene.thumbs.is_some();
        if short {
            let inner = rect.shrink2(vec2(8.0, 5.0));
            let taken = self.controls(&mut ui, inner, pictures);
            let mut row = inner.with_max_x(inner.max.x - taken - 8.0);
            if !self.lesson {
                row.min.x = self.kinds(&mut ui, row, false) + 8.0;
            }
            self.shelf_row(&mut ui, row, scene, asks);
            return;
        }
        let (top, low) = rect.split_top_bottom_at_fraction(0.5);
        let inner = top.shrink2(vec2(8.0, 3.0));
        let taken = self.controls(&mut ui, inner, pictures);
        self.kinds(&mut ui, inner.with_max_x(inner.max.x - taken - 8.0), true);
        self.shelf_row(&mut ui, low.shrink2(vec2(8.0, 3.0)), scene, asks);
    }

    /// The kinds of node: as tabs where every one fits, or else as a list to
    /// pick from. Returns where they end.
    fn kinds(&mut self, ui: &mut Ui, row: Rect, tabs: bool) -> f32 {
        let along = egui::Layout::left_to_right(egui::Align::Center);
        let mut head = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(along).id_salt("shelf kinds"));
        let font = FontId::new(theme::UI_SIZE, theme::semibold());
        let wide = |t: &str| head.painter().layout_no_wrap(t.to_owned(), font.clone(), token::TEXT).size().x + 18.0;
        if tabs && SHELF.iter().map(|(n, _)| wide(n)).sum::<f32>() <= row.width() {
            head.spacing_mut().item_spacing.x = 2.0;
            head.spacing_mut().button_padding = vec2(7.0, 2.0);
            for (i, (name, _)) in SHELF.iter().enumerate() {
                let on = self.shelf == i;
                let text = egui::RichText::new(*name).color(if on { token::TEXT } else { token::MUTED });
                let text = if on { text.family(theme::semibold()) } else { text };
                if head.add(egui::Button::selectable(on, text).frame_when_inactive(false)).clicked() {
                    self.shelf = i;
                }
            }
            return head.min_rect().max.x;
        }
        let on = SHELF[self.shelf.min(SHELF.len() - 1)].0;
        let w = 124.0f32.min(row.width()).max(60.0);
        let r = crate::controls::select(&mut head, "shelf kinds", "Kinds of node", on, w, |ui| {
            for (i, (name, _)) in SHELF.iter().enumerate() {
                if ui.selectable_label(self.shelf == i, *name).clicked() {
                    self.shelf = i;
                }
            }
        });
        r.on_hover_text("The kinds of node on the shelf").rect.max.x
    }

    /// What the open kind holds.
    fn items(&self, scene: &GraphScene<'_>) -> Vec<Item> {
        if self.shelf == SHELF.len() - 1 && !self.lesson {
            let mut out = Vec::new();
            for r in scene.props.recipes.usable() {
                out.push(Item {
                    kind: Kind::Group,
                    label: r.label.clone(),
                    name: format!("Add the recipe {}", r.label),
                    tip: format!("{}\nAdd the recipe: a group of nodes that does a whole job.", r.summary),
                    ask: Ask::Recipe { id: r.id.clone(), pos: None },
                });
            }
            return out;
        }
        let nodes = if self.lesson {
            let ids = protostar_commands::library::package::NODES.iter().filter_map(|n| n.ty.split('@').next());
            ids.filter_map(|id| scene.props.registry.latest(id).cloned()).collect()
        } else {
            shelf_nodes(scene.props.registry, self.shelf)
        };
        let item = |m: std::sync::Arc<protostar_graph::Manifest>| Item {
            kind: Kind::of(&m.id, &m.category),
            label: props::type_name(&m).to_owned(),
            name: format!("Add {}", props::type_name(&m)),
            tip: node_tip(&m),
            ask: if m.id == "protostar.read" { Ask::NewRead } else { Ask::Add(m.type_ref().to_string()) },
        };
        nodes.into_iter().map(item).collect()
    }

    /// The open kind's nodes, each a button that adds one, and a menu of
    /// them all where the row is too short.
    fn shelf_row(&mut self, ui: &mut Ui, row: Rect, scene: &GraphScene<'_>, asks: &mut Vec<Ask>) {
        let along = egui::Layout::left_to_right(egui::Align::Center);
        let mut low = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(along).id_salt("shelf row"));
        let ui = &mut low;
        ui.spacing_mut().item_spacing.x = 2.0;
        let mut items = self.items(scene);
        let widths: Vec<f32> = items.iter().map(|i| shelf_width(ui, &i.label) + 2.0).collect();
        let fits = fitting(&widths, row.width(), 88.0);
        let mut picked = (0..fits).filter(|i| items[*i].button(ui)).last();
        if fits < items.len() {
            let more = menu_button(ui, "All nodes").on_hover_text("Every node of this kind");
            egui::Popup::menu(&more).show(|ui| {
                ui.set_min_width(180.0);
                for (i, item) in items.iter().enumerate() {
                    let r = ui.add(egui::Button::new(format!("       {}", item.label)));
                    let at = Rect::from_center_size(r.rect.left_center() + vec2(16.0, 0.0), Vec2::splat(14.0));
                    item.kind.draw(ui.painter(), at, item.kind.colour());
                    if r.accessible_name(&item.name).on_hover_text(&item.tip).clicked() {
                        picked = Some(i);
                    }
                }
            });
        }
        if let Some(i) = picked {
            asks.push(items.swap_remove(i).ask);
        }
    }
}

fn fields_idle(ui: &Ui) -> bool {
    !egui::Popup::is_any_open(ui.ctx())
}

const WIRE: Color32 = Color32::from_rgb(0x77, 0x76, 0x7A);
const PORT: Color32 = Color32::from_rgb(0xA5, 0xA4, 0xA6);

/// Covers what is outside the round top corners of `r` with `colour`.
fn corners(p: &Painter, r: Rect, radius: f32, colour: Color32) {
    for (corner, way) in [(r.left_top(), 1.0), (r.right_top(), -1.0)] {
        let centre = corner + vec2(way, 1.0) * radius;
        let arc: Vec<Pos2> = (0..=6)
            .map(|i| {
                let a = std::f32::consts::FRAC_PI_2 * i as f32 / 6.0;
                centre - vec2(way * a.cos(), a.sin()) * radius
            })
            .collect();
        for pair in arc.windows(2) {
            p.add(Shape::convex_polygon(vec![corner, pair[0], pair[1]], colour, Stroke::NONE));
        }
    }
}

fn is_port(n: &Node) -> bool {
    n.ty.id == "protostar.input" || n.ty.id == "protostar.output"
}

/// The layer a node reads from an input, when its parameters name one other
/// than `rgba`: the shared `layer` for `in`, or the input's own, as Merge's
/// `a_layer`.
fn layer_of(node: &Node, input: &str) -> Option<String> {
    let own = format!("{input}_layer");
    let name = if input == "in" { "layer" } else { own.as_str() };
    let v = node.params.get(name)?.at(0.0)?;
    v.as_str().filter(|s| !s.is_empty() && *s != "rgba").map(str::to_owned)
}

/// What letting go of a wire does.
fn drop_wire(comp: &Comp, w: Wire, target: Option<(Id, String, bool)>, at: Pos2) -> Option<Ask> {
    let connect = |node: Id, input: &str, s: &Source| -> Json {
        json!({"cmd": "node.connect", "node": node, "input": input, "source": s.node, "port": s.port})
    };
    let at = Some(at);
    match (w, target) {
        (Wire::From { source, off: None }, Some((node, input, _))) => {
            Some(Ask::Send { request: connect(node, &input, &source), at })
        }
        (Wire::From { off: None, .. }, None) | (Wire::To { held: false, .. }, None) => None,
        (Wire::To { node, input, held: true }, None) => {
            Some(Ask::send(json!({"cmd": "node.disconnect", "node": node, "input": input})))
        }
        (Wire::From { source, off: Some((from, old)) }, Some((node, input, _))) => {
            if from == node && old == input {
                return None;
            }
            let requests =
                vec![json!({"cmd": "node.disconnect", "node": from, "input": old}), connect(node, &input, &source)];
            let label = format!("Move {}.{old} to {}.{input}", comp.label(from), comp.label(node));
            Some(Ask::Together { label, requests, at })
        }
        (Wire::From { off: Some((node, input)), .. }, None) => {
            Some(Ask::send(json!({"cmd": "node.disconnect", "node": node, "input": input})))
        }
        (Wire::To { node, input, held }, Some((source, port, _))) => {
            let src = Source { node: source, port };
            let same = comp.node(node).and_then(|n| n.inputs.get(&input).cloned().flatten()).as_ref() == Some(&src);
            if held && same {
                return None;
            }
            Some(Ask::Send { request: connect(node, &input, &src), at })
        }
    }
}

/// A node with no wires, let go on the wire `l`: moved there and put into
/// it, as one step.
fn into_wire(scene: &GraphScene<'_>, id: Id, l: &Line, shift: Json, at: Pos2) -> Ask {
    let comp = scene.props.comp;
    let ports = comp.ports(scene.props.registry, id).ok();
    let first = ports.as_ref().and_then(|p| p.inputs.iter().find(|(n, _)| n != "mask").map(|(n, _)| n.clone()));
    let out = ports.as_ref().and_then(|p| p.outputs.first().map(|(n, _)| n.clone()));
    let (Some(first), Some(out)) = (first, out) else { return Ask::send(shift) };
    let requests = vec![
        shift,
        json!({"cmd": "node.connect", "node": id, "input": first, "source": l.source.node, "port": l.source.port}),
        json!({"cmd": "node.connect", "node": l.node, "input": l.input, "source": id, "port": out}),
    ];
    Ask::Together { label: format!("Put {} into the wire", comp.label(id)), requests, at: Some(at) }
}

fn card_menu(ui: &mut Ui, scene: &GraphScene<'_>, id: Id, node: &Node, asks: &mut Vec<Ask>) {
    if node.is_group() && ui.button("Open the group").clicked() {
        asks.push(Ask::Level(Level::In(id)));
    }
    for a in [Action::ShowProperties, Action::Disable, Action::Duplicate, Action::Group, Action::AddBackdrop] {
        if ui.button(a.label()).clicked() {
            asks.push(Ask::Act(a));
        }
    }
    if node.recipe.is_some() && ui.button("Run the checks").clicked() {
        asks.push(Ask::Checks(id));
    }
    if node.is_group() && ui.button("Ungroup").clicked() {
        asks.push(Ask::send(json!({"cmd": "group.ungroup", "group": id})));
    }
    let nodes = if scene.selection.contains(&id) { scene.selection.to_vec() } else { vec![id] };
    ui.separator();
    if ui.button("Delete, and join the wires").clicked() {
        asks.push(Ask::send(json!({"cmd": "node.remove", "nodes": nodes, "bridge": true})));
    }
    if ui.button("Delete").clicked() {
        asks.push(Ask::send(json!({"cmd": "node.remove", "nodes": nodes})));
    }
}

/// The colours a backdrop is offered: the node categories', so a label and
/// its nodes can match.
const BACKDROPS: [(&str, &str); 6] = [
    ("Grey", "#5a5f68"),
    ("Blue", "#3f6494"),
    ("Green", "#3b7a61"),
    ("Orange", "#8a5540"),
    ("Yellow", "#857038"),
    ("Purple", "#665791"),
];

fn backdrop_menu(ui: &mut Ui, id: Id, b: &protostar_graph::Backdrop, opening: bool, asks: &mut Vec<Ask>) {
    // Start from the document on each open, including after undo or a cancelled edit.
    let memory = ui.scope_id().with(("label", id));
    let mut text = ui.data(|d| d.get_temp::<String>(memory)).filter(|_| !opening).unwrap_or_else(|| b.label.clone());
    ui.set_width(234.0);
    ui.label("Label");
    let r = ui.text_edit_singleline(&mut text).accessible_name("Backdrop label");
    ui.label("Colour");
    let mut colour = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for (name, hex) in BACKDROPS {
            let active = b.colour.eq_ignore_ascii_case(hex);
            let edge = if active { Stroke::new(2.0, token::TEXT) } else { Stroke::NONE };
            let swatch = egui::Button::new("").fill(parse_colour(hex)).stroke(edge).selected(active);
            if ui.add_sized([34.0, 24.0], swatch).accessible_name(name).on_hover_text(name).clicked() && !active {
                colour = Some(hex);
            }
        }
    });
    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    let cancelled = ui.input(|i| i.key_pressed(Key::Escape));
    let rename = !cancelled && (r.lost_focus() || colour.is_some()) && text != b.label;
    if rename || colour.is_some() {
        asks.push(Ask::send(json!({"cmd": "backdrop.set", "backdrop": id,
                                   "label": rename.then_some(&text), "colour": colour})));
    }
    if enter {
        ui.close();
    }
    ui.data_mut(|d| d.insert_temp(memory, text));
    ui.separator();
    if ui.button("Remove the backdrop").clicked() {
        asks.push(Ask::send(json!({"cmd": "backdrop.remove", "backdrop": id})));
        ui.close();
    }
}

/// The rectangle a backdrop behind `nodes` takes, or a plain one at `at`.
#[must_use]
pub fn backdrop_rect(comp: &Comp, nodes: &[Id], at: [f64; 2]) -> [f64; 4] {
    let mut b = Rect::NOTHING;
    for id in nodes {
        let Some(n) = comp.node(*id) else { continue };
        b = b.union(Rect::from_min_size(node_pos(n).to_pos2(), vec2(width(n), NAME + PICTURE)));
    }
    if !b.is_positive() {
        return [at[0], at[1], 400.0, 240.0];
    }
    let b = Rect::from_min_max(b.min - vec2(24.0, 48.0), b.max + vec2(24.0, 24.0));
    [b.min.x, b.min.y, b.width(), b.height()].map(|v| f64::from(v.round()))
}

/// The room left between a node and one added below it, in graph units.
const GAP: f64 = 68.0;

/// A node's height in graph units, without open settings.
#[must_use]
pub fn tall(n: &Node, pictures: bool) -> f64 {
    f64::from(if is_dot(n) {
        DOT
    } else if is_pill(n) || !pictures {
        NAME
    } else {
        NAME + PICTURE
    })
}

/// Where `new` goes under `n`: centred on it, so the wire between them runs
/// straight down.
#[must_use]
pub fn below(n: &Node, new: &Node, pictures: bool) -> [f64; 2] {
    let x = n.pos[0] + f64::from((width(n) - width(new)) / 2.0);
    [x.round(), (n.pos[1] + tall(n, pictures) + GAP).round()]
}

/// `from` and every node fed by them, however far down.
#[must_use]
pub fn downstream(graph: &Graph, from: &[Id]) -> Vec<Id> {
    let mut found: BTreeSet<Id> = from.iter().copied().collect();
    loop {
        let more: Vec<Id> = graph
            .nodes
            .iter()
            .filter(|(id, n)| !found.contains(id) && n.inputs.values().flatten().any(|s| found.contains(&s.node)))
            .map(|(id, _)| *id)
            .collect();
        if more.is_empty() {
            return found.into_iter().collect();
        }
        found.extend(more);
    }
}

/// Where a new node goes so it covers no other: `at`, or beside it.
#[must_use]
pub fn free_spot(graph: &Graph, mut at: [f64; 2]) -> [f64; 2] {
    let hits = |at: [f64; 2]| {
        graph
            .nodes
            .values()
            .any(|n| (n.pos[0] - at[0]).abs() < f64::from(CARD) && (n.pos[1] - at[1]).abs() < f64::from(NAME + PICTURE))
    };
    while hits(at) {
        at[0] += 200.0;
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_buttons_fit() {
        assert_eq!(fitting(&[50.0, 50.0], 100.0, 40.0), 2);
        assert_eq!(fitting(&[50.0, 50.0, 50.0], 149.0, 40.0), 2);
        assert_eq!(fitting(&[50.0, 50.0, 50.0], 80.0, 40.0), 0);
    }

    #[test]
    fn a_new_node_goes_beside_one_in_its_way() {
        let mut g = Graph::default();
        let id = |s: &str| s.parse::<Id>().unwrap();
        g.nodes.insert(id("n_000001"), Node::new("A", "protostar.grade@1".parse().unwrap()));
        assert_eq!(free_spot(&g, [400.0, 0.0]), [400.0, 0.0]);
        assert_eq!(free_spot(&g, [20.0, 10.0]), [220.0, 10.0]);
    }

    #[test]
    fn letting_go_of_a_wire() {
        let comp = Comp::new();
        let id = |s: &str| s.parse::<Id>().unwrap();
        let (a, b) = (id("n_000001"), id("n_000002"));
        let pulled = || Wire::From { source: Source::out(a), off: Some((b, "in".into())) };
        assert_eq!(drop_wire(&comp, pulled(), Some((b, "in".into(), true)), Pos2::ZERO), None, "put back");
        let Some(Ask::Send { request, .. }) = drop_wire(&comp, pulled(), None, Pos2::ZERO) else { panic!() };
        assert_eq!(request["cmd"], "node.disconnect");
        let Some(Ask::Together { requests, .. }) =
            drop_wire(&comp, pulled(), Some((b, "mask".into(), true)), Pos2::ZERO)
        else {
            panic!()
        };
        assert_eq!(
            (requests[0]["cmd"].as_str(), requests[1]["input"].as_str()),
            (Some("node.disconnect"), Some("mask"))
        );
        let loose = Wire::From { source: Source::out(a), off: None };
        assert_eq!(drop_wire(&comp, loose, None, Pos2::ZERO), None);
    }
}
