// SPDX-License-Identifier: MIT OR Apache-2.0
//! The timeline (ui-design.md, Timeline; ADRs 0047 and 0066): the nodes
//! that make the viewed picture, over time. It is a view of the same graph
//! (r52 ADR 0002), so every edit in it is a command on a node or its keys,
//! and how it is arranged edits nothing.
//!
//! [`crate::tracks`] makes its rows. Each node has a bar, its time range,
//! and a row of keys for each animated value; C turns the key rows into
//! curves.

use std::collections::BTreeSet;

use egui::{
    Align2, Color32, CursorIcon, FontId, PointerButton, Pos2, Rangef, Rect, Response, RichText, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2, pos2, vec2,
};
use protostar_graph::registry::{INPUT, OUTPUT};
use protostar_graph::value::{Interp, SAME_FRAME};
use protostar_graph::{Comp, Id, Node, Plain, Registry, TimeRange};
use serde_json::{Value as Json, json};

use crate::animate;
use crate::ask::Ask;
use crate::controls;
use crate::curves::{self, CurveScene, CurveView};
use crate::fields::show_number;
use crate::icons::{self, Kind};
use crate::keys::Action;
use crate::overlay::readout;
use crate::props::key_control;
use crate::theme::{self, token};
use crate::time::{Axis, Mark, RULER, Ruler, RulerScene, draw_key, marks};
use crate::tracks::{self, Arrange, Row, Show};

/// The line with what it shows, and the one with its tools.
const SCOPE: f32 = 32.0;
const TOOLS: f32 = 36.0;
const ROW: f32 = 24.0;
const KEY_ROW: f32 = 22.0;
/// The line under the rows that says what is picked.
const FOOT: f32 = 22.0;
/// A pane lower than this keeps the room for rows: one line of tools, and
/// nothing under them.
const LOW: f32 = 240.0;

/// Tools with this much room have how the rows are arranged beside them,
/// which leaves the line above for a row.
const ONE_LINE: f32 = 1240.0;

/// The names' column in a pane `w` wide.
fn names_width(w: f32) -> f32 {
    if w >= 760.0 { 244.0 } else { (w * 0.42).clamp(140.0, 220.0) }
}

/// What the view reads.
#[derive(Clone, Copy, Debug)]
pub struct LayersScene<'a> {
    pub comp: &'a Comp,
    pub registry: &'a Registry,
    /// The node the viewer shows, or the selected one when it shows none.
    pub top: Option<Id>,
    pub selection: &'a [Id],
    /// The value being animated ([`crate::animate`]).
    pub active: Option<&'a (Id, String)>,
    /// The node Properties shows: where a value to animate is chosen.
    pub shown: Option<Id>,
    pub frame: f64,
    /// The play range.
    pub range: [i64; 2],
    /// The frames playback holds.
    pub kept: &'a [i64],
}

impl LayersScene<'_> {
    fn is_active(&self, node: Id, param: &str) -> bool {
        self.active.is_some_and(|(n, p)| *n == node && p == param)
    }

    /// A parameter's name as Properties has it.
    fn label(&self, node: Id, param: &str) -> String {
        animate::label(self.comp, self.registry, node, param)
    }

    fn kind(&self, n: &Node) -> Kind {
        Kind::of(&n.ty.id, self.registry.get(&n.ty).map_or("", |m| m.category.as_str()))
    }
}

/// A value in a few characters: one number when its colours agree.
fn short(v: &Plain) -> String {
    let Some(n) = v.numbers() else { return String::new() };
    let n = if n.len() == 4 { &n[..3] } else { &n[..] };
    if n.windows(2).all(|w| (w[0] - w[1]).abs() < 1e-9) {
        n.first().map_or(String::new(), |x| show_number(*x, 2))
    } else {
        n.iter().map(|x| show_number(*x, 2)).collect::<Vec<_>>().join(" ")
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum BarPart {
    In,
    Out,
    Middle,
}

#[derive(Clone, Debug)]
enum Drag {
    Bar {
        node: Id,
        part: BarPart,
        from: f64,
        start: TimeRange,
        keys: Vec<Id>,
    },
    Keys {
        from: f64,
        /// The grabbed key's frame, when the drag began.
        at: f64,
        /// Scale about this frame, instead of moving.
        pivot: Option<f64>,
    },
    /// Picking keys by a box, from this point.
    Box(Pos2),
}

#[derive(Debug)]
pub struct LayersView {
    /// How its rows are arranged. Kept with the layout.
    pub arrange: Arrange,
    /// Only the nodes and values with keys.
    pub animated: bool,
    /// The nodes folded in Connections: their keys and what feeds them.
    pub folded: BTreeSet<Id>,
    /// The nodes whose keys are folded in Sources first.
    pub shut: BTreeSet<Id>,
    /// Curves in place of the key rows (C).
    pub curves: bool,
    /// The picked keys.
    pub keys: Vec<Id>,
    /// The selection they were picked with: another lets them go.
    with: Vec<Id>,
    /// Keys move to whole frames.
    pub snap: bool,
    /// The frames shown, their start and end; `None` is the whole comp.
    view: Option<[f64; 2]>,
    drag: Option<Drag>,
    ruler: Ruler,
    pub curve: CurveView,
    /// The toolbar's typed offset and scale.
    offset: f64,
    factor: f64,
    /// The names' column's width, by the pane's.
    left: f32,
    /// How far in each level of Connections is.
    step: f32,
    /// Where each key last drew, for tests and the box.
    pub spots: Vec<(Id, Pos2)>,
    /// Where each bar last drew.
    pub bars: Vec<(Id, Rect)>,
    /// The selection its rows were last scrolled for; `None` before the
    /// first, which leaves the sources at the top in view.
    seen: Option<Vec<Id>>,
    /// How wide its ruler last was.
    pub ruled: f32,
    /// Its pane is in front among the panes.
    pub shown: bool,
}

impl Default for LayersView {
    fn default() -> Self {
        Self {
            arrange: Arrange::default(),
            animated: false,
            folded: BTreeSet::new(),
            shut: BTreeSet::new(),
            curves: false,
            keys: Vec::new(),
            with: Vec::new(),
            snap: true,
            view: None,
            drag: None,
            ruler: Ruler::default(),
            curve: CurveView::default(),
            offset: 0.0,
            factor: 1.0,
            left: 244.0,
            step: 20.0,
            spots: Vec::new(),
            bars: Vec::new(),
            seen: None,
            ruled: 0.0,
            shown: false,
        }
    }
}

impl LayersView {
    #[must_use]
    pub fn arranged_by(arrange: Arrange) -> Self {
        Self { arrange, ..Self::default() }
    }

    /// Another comp opened.
    pub fn reset(&mut self) {
        *self = Self { arrange: self.arrange, curves: self.curves, snap: self.snap, ..Self::default() };
    }

    /// Lets go of keys that are gone, and of all of them once the selection
    /// isn't the one they were picked with.
    pub fn prune(&mut self, comp: &Comp, selection: &[Id]) {
        if self.with != selection {
            self.keys.clear();
        }
        self.keys.retain(|k| comp.find_key(*k).is_some());
    }

    /// Sets the picked keys' interpolation: `None` leaves a side as it is.
    #[must_use]
    pub fn interp(&self, incoming: Option<Interp>, outgoing: Option<Interp>) -> Option<Ask> {
        (!self.keys.is_empty()).then(|| Ask::send(interp(&self.keys, incoming, outgoing)))
    }

    fn pick(&mut self, keys: Vec<Id>, scene: &LayersScene<'_>, asks: &mut Vec<Ask>) {
        // A key's node is selected with it, so Properties shows it.
        let mut nodes: Vec<Id> = Vec::new();
        let mut values: Vec<(Id, String)> = Vec::new();
        for (n, param) in keys.iter().filter_map(|k| scene.comp.find_key(*k)) {
            if !nodes.contains(&n) {
                nodes.push(n);
            }
            if !values.contains(&(n, param.clone())) {
                values.push((n, param));
            }
        }
        self.keys = keys;
        if !nodes.is_empty() {
            self.with.clone_from(&nodes);
            asks.push(Ask::SelectWithKeys(nodes));
        }
        // Keys of one value make it the one being animated.
        if let [(node, param)] = &values[..] {
            asks.push(Ask::Touched { node: *node, param: param.clone() });
        }
    }

    /// The rows of what makes `top`, as they are arranged now.
    fn rows(&self, scene: &LayersScene<'_>, top: Id) -> Vec<Row> {
        let folded = if self.arrange == Arrange::Sources { &self.shut } else { &self.folded };
        let show = Show { arrange: self.arrange, animated: self.animated, folded };
        tracks::rows(scene.comp, scene.registry, top, show)
    }

    fn axis(&self, x: Rangef, scene: &LayersScene<'_>) -> Axis {
        let f = scene.comp.settings.frames;
        let whole = Axis::over(x, f.first, f.last);
        self.view.map_or(whole, |[from, to]| Axis { from, to, ..whole })
    }

    pub fn ui(&mut self, ui: &mut Ui, scene: &LayersScene<'_>) -> Vec<Ask> {
        let mut asks = Vec::new();
        let area = ui.available_rect_before_wrap();
        ui.set_clip_rect(area.intersect(ui.clip_rect()));
        ui.painter().rect_filled(area, 0.0, token::BG);
        self.left = names_width(area.width());
        let low = area.height() < LOW;
        let one = low || area.width() - self.left >= ONE_LINE;
        let mut top = area.min.y;
        if !one {
            let line = Rect::from_min_size(area.min, vec2(area.width(), SCOPE));
            ui.painter().rect_filled(line, 0.0, token::SURFACE_1);
            self.scope(ui, line, scene);
            top = line.max.y;
        }
        let head = Rect::from_min_size(pos2(area.min.x, top), vec2(area.width(), TOOLS));
        ui.painter().rect_filled(head, 0.0, token::SURFACE_1);
        active_key(ui, head.with_max_x(area.min.x + self.left), scene, &mut asks);
        self.toolbar(ui, head, scene, low, one, &mut asks);

        let x = Rangef::new(area.min.x + self.left, area.max.x - 16.0);
        if x.span() < 40.0 {
            return asks;
        }
        let axis = self.axis(x, scene);
        let ruler = Rect::from_min_max(pos2(x.min, head.max.y), pos2(area.max.x, head.max.y + RULER));
        let f = scene.comp.settings.frames;
        let marks = crate::time::marks_of(scene.comp, scene.selection);
        let on = RulerScene {
            axis,
            first: f.first,
            last: f.last,
            range: scene.range,
            frame: scene.frame,
            marks: &marks,
            kept: scene.kept,
        };
        self.ruled = ruler.width();
        let corner = Rect::from_min_max(pos2(area.min.x, ruler.min.y), pos2(x.min, ruler.max.y));
        self.corner(ui, corner, scene, one);
        asks.extend(self.ruler.ui(ui, ruler, "Timeline ruler", &on));
        let foot = if low { area.max.y } else { area.max.y - FOOT };
        let body = Rect::from_min_max(pos2(area.min.x, ruler.max.y), pos2(area.max.x, foot));
        self.navigate(ui, Rect::from_min_max(ruler.min, body.max), axis, scene);

        self.spots.clear();
        self.bars.clear();
        // The play range is lighter than what is outside it.
        let tracks = body.with_min_x(x.min);
        if scene.range != [f.first, f.last] {
            let played = Rangef::new(axis.start(scene.range[0] as f64), axis.start((scene.range[1] + 1) as f64));
            let r = Rect::from_x_y_ranges(played, tracks.y_range()).intersect(tracks);
            ui.painter().rect_filled(r, 0.0, Color32::from_white_alpha(7));
            for x in [played.min, played.max].into_iter().filter(|x| tracks.x_range().contains(*x)) {
                ui.painter().vline(x, tracks.y_range(), Stroke::new(1.0, token::LINE));
            }
        }
        if let Some(top) = scene.top {
            if self.curves {
                self.curve_panel(ui, body, axis, scene, top, &mut asks);
            } else {
                self.stack(ui, body, axis, scene, top, &mut asks);
            }
            let x = axis.at(scene.frame);
            if axis.x.contains(x) {
                ui.painter().vline(x, body.y_range(), Stroke::new(1.0, token::ACCENT));
            }
        } else {
            let text = "Nothing to show yet. Select a node in the graph and press 1 to view it.";
            empty(ui, body, text, None);
        }
        if !low {
            self.foot(ui, Rect::from_min_max(pos2(area.min.x, foot), area.max), scene);
        }
        if !ui.input(|i| i.pointer.any_down()) {
            self.drag = None;
        }
        asks
    }

    /// Whose inputs these are, and how they are arranged.
    fn scope(&mut self, ui: &mut Ui, line: Rect, scene: &LayersScene<'_>) {
        let room = line.shrink2(vec2(10.0, 3.0));
        let wide = room.width() >= 520.0;
        let mut ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(room)
                .layout(egui::Layout::right_to_left(egui::Align::Center))
                .id_salt("timeline scope"),
        );
        if wide {
            self.arranged(&mut ui);
            ui.add_space(8.0);
            self.filter(&mut ui);
        } else {
            self.view_menu(&mut ui, false);
        }
        let left = ui.available_rect_before_wrap();
        scope_text(&ui, left, scene);
    }

    /// The two ways the rows can be arranged.
    fn arranged(&mut self, ui: &mut Ui) {
        // It says how rows are listed, and Curves has none.
        let of = [
            ("Sources first", "The footage at the top, then each node after all that feeds it"),
            ("Connections", "The viewed node at the top, and under it what feeds it, by input"),
        ];
        let at = usize::from(self.arrange == Arrange::Connections);
        if let Some(i) = controls::segmented(ui, &of, at, !self.curves) {
            self.arrange = if i == 0 { Arrange::Sources } else { Arrange::Connections };
        }
    }

    fn filter(&mut self, ui: &mut Ui) {
        ui.add_enabled_ui(!self.curves, |ui| {
            let r = ui.checkbox(&mut self.animated, "Animated only");
            r.on_hover_text("Only the nodes and parameters with keyframes")
                .on_disabled_hover_text("Curves shows only what has keyframes");
        });
    }

    /// What doesn't fit on the lines, in a menu. `tools` has the tools'
    /// last ones in it too.
    fn view_menu(&mut self, ui: &mut Ui, tools: bool) {
        let r = ui.button("View").on_hover_text("How the timeline is arranged, and what it lists");
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Timeline view"));
        let popup = egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        popup.show(|ui| {
            ui.set_min_width(190.0);
            for (way, name) in [(Arrange::Sources, "Sources first"), (Arrange::Connections, "Connections")] {
                if ui.radio(self.arrange == way, name).clicked() {
                    self.arrange = way;
                }
            }
            ui.separator();
            self.filter(ui);
            if tools {
                ui.separator();
                self.fitted(ui);
            }
        });
    }

    /// The cell beside the ruler: what the column is, or with no line above
    /// for it, whose inputs these are.
    fn corner(&self, ui: &Ui, rect: Rect, scene: &LayersScene<'_>, one: bool) {
        ui.painter().rect_filled(rect, 0.0, token::SURFACE_1);
        if one {
            scope_text(ui, rect.shrink2(vec2(10.0, 0.0)), scene);
            return;
        }
        let at = rect.left_center() + vec2(10.0, 0.0);
        let text = if self.curves { curves_of(scene) } else { "Node / parameter".into() };
        controls::label_at(ui.painter(), at, Align2::LEFT_CENTER, &text, 11.0, token::MUTED, rect.width() - 20.0);
        if self.curves {
            return;
        }
        let r = ui.interact(rect, ui.scope_id().with("column"), Sense::hover());
        r.on_hover_text("The order of these rows never changes the picture: the connections in the graph do.");
    }

    /// What is picked, or the value being animated and its keys.
    fn foot(&self, ui: &Ui, rect: Rect, scene: &LayersScene<'_>) {
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, token::SURFACE_1);
        p.hline(rect.x_range(), rect.min.y, Stroke::new(1.0, token::WINDOW));
        let mut x = rect.min.x + 10.0;
        let y = rect.center().y;
        let mut put = |text: &str, font: FontId, ink: Color32| {
            x = p.text(pos2(x, y), Align2::LEFT_CENTER, text, font, ink).max.x + 8.0;
        };
        let frames = frames_of(scene.comp, &self.keys);
        let n = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
        if !frames.is_empty() {
            let (lo, hi) = ends(&frames);
            put(&format!("{} picked", n(frames.len(), "key")), theme::bold(12.0), token::TEXT);
            let at = if hi - lo < SAME_FRAME {
                format!("at frame {}", show_number(lo, 2))
            } else {
                format!("frames {} to {} · Time scale spreads them from {0}", show_number(lo, 2), show_number(hi, 2))
            };
            put(&at, FontId::proportional(12.0), token::MUTED);
            return;
        }
        let Some((node, param)) = scene.active else {
            let text = "Choose a parameter to animate: click one in Properties with a diamond beside it.";
            put(text, FontId::proportional(12.0), token::MUTED);
            return;
        };
        let name = format!("{} · {}", scene.comp.label(*node), scene.label(*node, param));
        put(&name, theme::bold(12.0), token::TEXT);
        let keys = animate::key_frames(scene.comp, *node, param);
        let here = keys.iter().any(|f| (f - scene.frame).abs() < SAME_FRAME);
        let says = match (keys.len(), here) {
            (0, _) => "No keys yet. Press K to set the first at this frame.".to_owned(),
            (k, true) => format!("{} · A key at this frame. K removes it.", n(k, "key")),
            (k, false) => format!("{} · No key at this frame. K sets one.", n(k, "key")),
        };
        put(&says, FontId::proportional(12.0), token::MUTED);
    }

    /// Ctrl and the wheel zoom the frames about the pointer; Shift and the
    /// wheel, or the middle button, go along them.
    fn navigate(&mut self, ui: &Ui, rect: Rect, axis: Axis, scene: &LayersScene<'_>) {
        if !ui.rect_contains_pointer(rect) {
            return;
        }
        let (scroll, zoom, pointer, middle, delta) = ui.input(|i| {
            let d = i.smooth_scroll_delta;
            (d.x, i.zoom_delta(), i.pointer.latest_pos(), i.pointer.middle_down(), i.pointer.delta())
        });
        let Some(p) = pointer.filter(|p| axis.x.contains(p.x)) else { return };
        let f = scene.comp.settings.frames;
        let (first, last) = (f.first as f64, (f.last + 1) as f64);
        let (mut from, mut to) = (axis.from, axis.to);
        if zoom != 1.0 {
            let at = axis.frame(p.x) + 0.5;
            let k = f64::from(1.0 / zoom);
            (from, to) = (at + (from - at) * k, at + (to - at) * k);
        }
        let along = scroll + if middle { delta.x } else { 0.0 };
        let d = f64::from(along / axis.step());
        (from, to) = (from - d, to - d);
        if zoom == 1.0 && along == 0.0 {
            return;
        }
        // No closer than four frames, and no further than half the comp
        // past either end.
        let len = (to - from).clamp(4.0, (last - first) * 2.0);
        let from = from.clamp(first - (last - first) / 2.0, last - 1.0);
        self.view = if len >= last - first && zoom < 1.0 { None } else { Some([from, from + len]) };
    }

    /// The tools, as many as fit; the rest in a menu.
    fn toolbar(&mut self, ui: &mut Ui, head: Rect, scene: &LayersScene<'_>, low: bool, one: bool, asks: &mut Vec<Ask>) {
        let room = Rect::from_min_max(head.min + vec2(self.left, 4.0), head.max - vec2(10.0, 4.0));
        let layout = egui::Layout::left_to_right(egui::Align::Center);
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(room).layout(layout).id_salt("layers tools"));
        let ui = &mut ui;
        ui.spacing_mut().item_spacing.x = 6.0;
        let of = [("Keys", "When each value changes (C)"), ("Curves", "How each value changes between its keys (C)")];
        if let Some(i) = controls::segmented(ui, &of, usize::from(self.curves), true) {
            self.curves = i == 1;
        }
        let w = room.width() - if low { 66.0 } else { 0.0 };
        ui.separator();
        self.easing(ui, w >= 900.0, scene, asks);
        if w >= 720.0 {
            ui.separator();
            self.retiming(ui, scene, asks);
            ui.separator();
            self.fitted(ui);
        } else {
            let r = ui.button("Retime").on_hover_text("Move the picked keys, or spread them");
            let popup = egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
            popup.show(|ui| {
                ui.set_min_width(190.0);
                self.retiming(ui, scene, asks);
                if !low {
                    ui.separator();
                    self.fitted(ui);
                }
            });
        }
        if low {
            self.view_menu(ui, w < 720.0);
        } else if one {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.arranged(ui);
                ui.add_space(8.0);
                self.filter(ui);
            });
        }
    }

    /// How the picked keys go from one to the next.
    fn easing(&mut self, ui: &mut Ui, named: bool, scene: &LayersScene<'_>, asks: &mut Vec<Ask>) {
        let picked = interps(scene.comp, &self.keys);
        let any = !picked.is_empty();
        ui.spacing_mut().item_spacing.x = 3.0;
        for (i, name, hint) in [
            (Interp::Linear, "Linear", "A steady change: straight lines to and from the keys"),
            (Interp::Ease, "Ease", "Slows into and out of the keys (F9). Shift+F9 eases in, Ctrl+Shift+F9 eases out"),
            (Interp::Smooth, "Smooth", "Passes through the keys without a corner or a stop"),
            (Interp::Hold, "Hold", "Keeps the value, then jumps at the next key"),
        ] {
            let on = any && picked.iter().all(|p| *p == i);
            let r = key_button(ui, i, name, any, on, named);
            let hint = if any { hint } else { "Select a key to change interpolation" };
            if r.on_hover_text(hint).clicked()
                && let Some(a) = self.interp(Some(i), Some(i))
            {
                asks.push(a);
            }
        }
        ui.spacing_mut().item_spacing.x = 6.0;
    }

    /// The picked keys moved by a typed number of frames, or spread.
    fn retiming(&mut self, ui: &mut Ui, scene: &LayersScene<'_>, asks: &mut Vec<Ask>) {
        let frames = frames_of(scene.comp, &self.keys);
        let (lo, hi) = ends(&frames);
        let none = "Select a key first";
        let w = &mut ui.visuals_mut().widgets;
        for w in [&mut w.inactive, &mut w.hovered] {
            (w.weak_bg_fill, w.bg_fill) = (token::FIELD, token::FIELD);
            w.corner_radius = egui::CornerRadius::same(controls::CORNER);
        }
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!frames.is_empty(), |ui| {
                let l = ui.label("Move (frames)");
                let v = egui::DragValue::new(&mut self.offset).speed(0.1).max_decimals(2).update_while_editing(false);
                let r = ui.add_sized([44.0, 22.0], v).labelled_by(l.id);
                let r = r.on_hover_text("Moves the picked keys this many frames later; a minus, earlier");
                if finished(&r.on_disabled_hover_text(none)) && self.offset != 0.0 {
                    asks.push(Ask::send(json!({"cmd": "key.move", "keys": self.keys, "delta": self.offset})));
                    self.offset = 0.0;
                }
            });
        });
        ui.horizontal(|ui| {
            // Keys on one frame have no time between them to spread.
            ui.add_enabled_ui(hi - lo >= SAME_FRAME, |ui| {
                let l = ui.label("Time scale ×");
                let v = egui::DragValue::new(&mut self.factor).speed(0.01).range(0.01..=100.0).max_decimals(3);
                let r = ui.add_sized([44.0, 22.0], v.update_while_editing(false)).labelled_by(l.id);
                let says = format!(
                    "Spreads the picked keys from the first, at frame {}: 2 doubles the time between them",
                    show_number(lo, 2)
                );
                let r = r.on_hover_text(says).on_disabled_hover_text("Select keys on two frames or more");
                if finished(&r) && self.factor != 1.0 {
                    let scale = json!({"cmd": "key.scale", "keys": self.keys, "pivot": lo, "factor": self.factor});
                    asks.push(Ask::send(scale));
                    self.factor = 1.0;
                }
            });
        });
    }

    fn fitted(&mut self, ui: &mut Ui) {
        ui.checkbox(&mut self.snap, "Snap to frames").on_hover_text("Keys you drag stop on whole frames");
        let tip = "Shows every frame, and in Curves every value. Ctrl and the wheel zoom in.";
        if ui.button("Fit view").on_hover_text(tip).clicked() {
            self.view = None;
            self.curve.range = None;
        }
    }

    fn curve_panel(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        axis: Axis,
        scene: &LayersScene<'_>,
        top: Id,
        asks: &mut Vec<Ask>,
    ) {
        let mut list = curves::curves(scene.comp, scene.selection);
        if list.is_empty() {
            // Nothing selected that moves: what does in all that is listed.
            let none = BTreeSet::new();
            let show = Show { arrange: Arrange::Sources, animated: false, folded: &none };
            let all = tracks::rows(scene.comp, scene.registry, top, show);
            let nodes: Vec<Id> =
                all.iter().filter_map(|r| if let Row::Node { id, .. } = r { Some(*id) } else { None }).collect();
            list = curves::curves(scene.comp, &nodes);
        }
        let (left, right) = body.split_left_right_at_x(body.min.x + self.left);
        ui.painter().rect_filled(left, 0.0, token::SURFACE_1);
        if let Some((node, param)) = curves::names(ui, left, &list, scene.frame, scene.active) {
            if !scene.selection.contains(&node) {
                asks.push(Ask::Select(vec![node]));
            }
            asks.push(Ask::Touched { node, param });
        }
        if list.is_empty() {
            let text = "No curves yet. A curve shows how a value changes between its keys: set two, at two frames.";
            empty(ui, right, text, None);
            return;
        }
        let before = self.keys.clone();
        let active = scene.active.map(|(n, p)| (*n, p.as_str()));
        let plot = CurveScene { curves: &list, axis, snap: self.snap, active };
        let mut keys = before.clone();
        let edits = self.curve.ui(ui, right, &plot, &mut keys);
        if keys != before {
            self.pick(keys, scene, asks);
        }
        asks.extend(edits);
    }

    /// The rows, scrolled.
    fn stack(&mut self, ui: &mut Ui, body: Rect, axis: Axis, scene: &LayersScene<'_>, top: Id, asks: &mut Vec<Ask>) {
        let rows = self.rows(scene, top);
        if rows.is_empty() {
            let text = "No keyframes yet. Choose a parameter, then press K or the diamond beside it.";
            if empty(ui, body, text, Some("Show every node")) {
                self.animated = false;
            }
            return;
        }
        let high = |r: &Row| if matches!(r, Row::Node { .. }) { ROW } else { KEY_ROW };
        let height: f32 = rows.iter().map(high).sum();
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body).id_salt("layer rows"));
        egui::ScrollArea::vertical().auto_shrink(false).show(&mut child, |ui| {
            let size = vec2(body.width(), height.max(body.height() - 4.0));
            let (all, back) = ui.allocate_exact_size(size, Sense::click_and_drag());
            ui.painter().rect_filled(all.with_max_x(all.min.x + self.left), 0.0, token::SURFACE_1);
            let mut y = all.min.y;
            let mut sources = false;
            // The selected node comes into view, once: after that the wheel
            // is the artist's.
            let find = self.seen.as_ref().is_some_and(|s| s != scene.selection);
            self.seen = Some(scene.selection.to_vec());
            // A deep graph's steps in are smaller, to leave its names room.
            let deepest = rows.iter().map(|r| if let Row::Node { depth, .. } = r { *depth } else { 0 }).max();
            self.step = (self.left * 0.42 / deepest.unwrap_or(0).max(1) as f32).min(20.0);
            for (i, r) in rows.iter().enumerate() {
                let h = high(r);
                let rect = Rect::from_min_size(pos2(all.min.x, y), vec2(all.width(), h));
                y += h;
                match r {
                    Row::Node { id, depth, input, folds, again } => {
                        let Some(n) = scene.comp.node(*id) else { continue };
                        if find && !again && scene.selection.last() == Some(id) {
                            let keys = rows[i + 1..].iter().take_while(|r| matches!(r, Row::Keys { .. })).count();
                            let all = rect.with_max_y(rect.max.y + keys.min(3) as f32 * KEY_ROW);
                            ui.scroll_to_rect_animation(all, None, egui::style::ScrollAnimation::none());
                        }
                        self.node_row(ui, rect, scene, (*id, n), *depth, input.as_deref(), *folds, *again, asks);
                        let source = n.inputs.values().all(Option::is_none);
                        // A line where the sources end.
                        if sources && !source && self.arrange == Arrange::Sources {
                            ui.painter().hline(rect.x_range(), rect.min.y, Stroke::new(1.0, token::LINE));
                        }
                        sources = source;
                        if !again {
                            self.bar(ui, rect, axis, scene, *id, n, source, asks);
                        }
                    }
                    Row::Keys { node, param, depth } => {
                        self.key_row(ui, rect, axis, scene, (*node, param), *depth, i, asks);
                    }
                }
            }
            self.background(ui, &back, axis, scene, asks);
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn node_row(
        &mut self,
        ui: &Ui,
        rect: Rect,
        scene: &LayersScene<'_>,
        (id, n): (Id, &Node),
        depth: usize,
        input: Option<&str>,
        folds: bool,
        again: bool,
        asks: &mut Vec<Ask>,
    ) {
        let p = ui.painter().clone();
        let selected = scene.selection.contains(&id);
        let (left, tracks) = rect.split_left_right_at_x(rect.min.x + self.left);
        p.hline(rect.x_range(), rect.max.y, Stroke::new(1.0, token::SURFACE_2));
        if selected {
            p.rect_filled(left, 0.0, token::ACCENT.gamma_multiply(0.18));
            p.rect_filled(left.with_max_x(left.min.x + 3.0), 0.0, token::ACCENT);
            p.rect_filled(tracks, 0.0, token::ACCENT.gamma_multiply(0.05));
        }
        let x = left.min.x + 8.0 + depth as f32 * self.step;
        let r = ui.interact(left, ui.scope_id().with(("layer", id, again, depth)), Sense::click());
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, format!("{} layer", n.name)));
        if r.clicked() {
            asks.push(Ask::Select(with_click(scene.selection, id, ui)));
        }
        let fold = if self.arrange == Arrange::Sources { &mut self.shut } else { &mut self.folded };
        if folds {
            let t = Rect::from_center_size(pos2(x + 4.0, left.center().y), vec2(18.0, ROW));
            let shut = fold.contains(&id);
            let b = ui.interact(t, ui.scope_id().with(("fold", id)), Sense::click());
            let name = if shut { format!("Unfold {}", n.name) } else { format!("Fold {}", n.name) };
            b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
            if b.clicked() && !fold.remove(&id) {
                fold.insert(id);
            }
            let ink = if b.hovered() || b.has_focus() { token::TEXT } else { token::MUTED };
            icons::chevron(&p, t.center(), 3.5, !shut, ink);
            let has = if self.arrange == Arrange::Sources { "its keyframes" } else { "its keyframes and inputs" };
            b.on_hover_text(format!("{} {has}", if shut { "Show" } else { "Hide" }));
        }
        let y = left.center().y;
        let mut at = x + 15.0;
        let letter = input.map(crate::images::input_label);
        if let Some(i) = &letter {
            at = p.text(pos2(at, y), Align2::LEFT_CENTER, i, theme::bold(11.0), token::MUTED).max.x + 6.0;
        }
        let kind = scene.kind(n);
        let ink = kind.colour().gamma_multiply(if n.disabled || again { 0.5 } else { 1.0 });
        kind.draw(&p, Rect::from_center_size(pos2(at + 6.0, y), Vec2::splat(12.0)), ink);
        at += 18.0;
        // Its type at the right, where the name leaves room; whether it is
        // off, or named above, always.
        let ty = scene.registry.get(&n.ty).map_or(n.ty.id.as_str(), |m| m.label.as_str());
        let (says, must) = match (again, n.disabled) {
            (true, _) => ("Shared", true),
            (_, true) => ("Off", true),
            _ => (ty, false),
        };
        let font = FontId::proportional(11.0);
        let name_w = p.layout_no_wrap(n.name.clone(), FontId::proportional(12.5), token::TEXT).size().x;
        let says_w = p.layout_no_wrap(says.to_owned(), font.clone(), token::MUTED).size().x;
        let end = left.max.x - 8.0;
        let says_fits = must || at + name_w + 10.0 + says_w < end;
        if says_fits {
            p.text(pos2(end, y), Align2::RIGHT_CENTER, says, font, token::MUTED);
        }
        let colour = if again || n.disabled { token::MUTED } else { token::TEXT };
        let room = end - at - if says_fits { says_w + 10.0 } else { 0.0 };
        let name = controls::label_at(&p, pos2(at, y), Align2::LEFT_CENTER, &n.name, 12.5, colour, room);
        if n.disabled {
            p.hline(name.x_range(), y, Stroke::new(1.0, token::MUTED));
        }
        let tip = match (&letter, again) {
            (_, true) => format!("{} · {ty}. It feeds another node too: its bar and keys are further up.", n.name),
            (Some(i), _) => format!("{} · {ty}, at input {i}", n.name),
            _ => format!("{} · {ty}", n.name),
        };
        r.on_hover_text(tip);
    }

    /// A node's bar: its range, trimmed by its ends and slid by its middle.
    /// A source's is its length; another's that is the whole comp is a thin
    /// line, as it says nothing.
    #[allow(clippy::too_many_arguments)]
    fn bar(
        &mut self,
        ui: &Ui,
        rect: Rect,
        axis: Axis,
        scene: &LayersScene<'_>,
        id: Id,
        n: &Node,
        source: bool,
        asks: &mut Vec<Ask>,
    ) {
        let f = scene.comp.settings.frames;
        let t = n.time.unwrap_or(TimeRange { first: f.first, last: f.last, offset: 0 });
        let line = rect.with_min_x(axis.x.min);
        let p = ui.painter_at(line);
        let x = [axis.start(t.first as f64), axis.start((t.last + 1) as f64)];
        let bar = Rect::from_min_max(pos2(x[0], rect.min.y + 4.0), pos2(x[1].max(x[0] + 2.0), rect.max.y - 4.0));
        self.bars.push((id, bar));
        let whole = (t.first, t.last, t.offset) == (f.first, f.last, 0);
        // A group has no range of its own, nor has a group's port: its bar
        // is the whole comp. A group's shows every key inside it.
        let fixed = n.is_group() || n.ty.is(INPUT) || n.ty.is(OUTPUT);
        let r = (!fixed).then(|| {
            let hit = bar.expand2(vec2(3.0, 2.0)).intersect(line);
            let r = ui.interact(hit, ui.scope_id().with(("bar", id)), Sense::click_and_drag());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{} bar", n.name)));
            r
        });
        let hot = r.as_ref().is_some_and(|r| r.hovered() || r.dragged() || r.has_focus());
        let selected = scene.selection.contains(&id);
        let quiet = whole && !source && !hot && !selected;
        let face = if whole && !source { bar.shrink2(vec2(0.0, 4.5)) } else { bar };
        let strength = match (n.disabled, source, quiet) {
            (true, ..) => 0.12,
            (_, true, _) => 0.42,
            (.., true) => 0.26,
            _ => 0.36,
        };
        let edge = match (selected, quiet) {
            (true, _) => Stroke::new(1.0, token::ACCENT),
            (_, true) => Stroke::NONE,
            _ => Stroke::new(1.0, scene.kind(n).colour().gamma_multiply(if n.disabled { 0.25 } else { 0.5 })),
        };
        p.rect(face, 2.0, scene.kind(n).colour().gamma_multiply(strength), edge, StrokeKind::Inside);
        if fixed {
            if n.is_group() {
                for m in marks(n) {
                    let c = pos2(axis.at(m.frame), bar.center().y);
                    draw_key(&p, c, 3.5, m.incoming, m.outgoing, token::TEXT, Stroke::NONE);
                }
            }
            return;
        }
        let Some(r) = r else { return };
        if hot {
            // Something to take hold of at each end.
            for x in [bar.min.x + 3.0, bar.max.x - 3.0] {
                let grip = Rect::from_center_size(pos2(x, bar.center().y), vec2(3.0, bar.height() - 4.0));
                p.rect_filled(grip, 1.0, token::TEXT);
            }
        }
        // What it was given, where it isn't the whole comp.
        let says = match (whole, t.offset) {
            (true, _) => String::new(),
            (_, 0) => format!("{} – {}", t.first, t.last),
            (_, o) => format!("{} – {}   {o:+}", t.first, t.last),
        };
        let g = p.layout_no_wrap(says, FontId::monospace(10.0), token::TEXT);
        if g.size().x + 20.0 < bar.width() {
            p.galley(bar.left_center() + vec2(9.0, -g.size().y / 2.0), g, token::TEXT);
        }

        let part = |q: Pos2| {
            let reach = 6.0_f32.min(bar.width() / 4.0);
            if q.x < bar.min.x + reach {
                BarPart::In
            } else if q.x > bar.max.x - reach {
                BarPart::Out
            } else {
                BarPart::Middle
            }
        };
        if let Some(q) = r.hover_pos() {
            ui.ctx().set_cursor_icon(match part(q) {
                BarPart::Middle => CursorIcon::Grab,
                _ => CursorIcon::ResizeHorizontal,
            });
        }
        if r.clicked() {
            asks.push(Ask::Select(with_click(scene.selection, id, ui)));
        }
        let (origin, at) = ui.input(|i| (i.pointer.press_origin(), i.pointer.interact_pos()));
        if r.drag_started_by(PointerButton::Primary)
            && let Some(q) = origin
        {
            let keys = marks(n).iter().map(|m| m.id).collect();
            self.drag = Some(Drag::Bar { node: id, part: part(q), from: axis.frame(q.x), start: t, keys });
        }
        if let (Some(Drag::Bar { node, part, from, start, keys }), Some(q)) = (&self.drag, at)
            && *node == id
            && r.dragged()
        {
            let by = (axis.frame(q.x) - from).round() as i64;
            let (what, requests, says) = slide(&n.name, id, *part, *start, keys, by);
            asks.push(Ask::Redrag { what, requests });
            readout(ui.painter(), q, says);
            return;
        }
        let means = if source { "It makes a picture" } else { "It takes effect" };
        let offset = if t.offset == 0 { String::new() } else { format!(", moved by {:+}", t.offset) };
        let tip = format!(
            "{}\n{means} from frame {} to {}{offset}.\nDrag an end to trim it, or the middle to slide it with its keys. \
             The play range is another thing.",
            n.name, t.first, t.last
        );
        r.on_hover_text(tip);
    }

    #[allow(clippy::too_many_arguments)]
    fn key_row(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        axis: Axis,
        scene: &LayersScene<'_>,
        (node, param): (Id, &str),
        depth: usize,
        row: usize,
        asks: &mut Vec<Ask>,
    ) {
        let Some((n, value)) = scene.comp.node(node).and_then(|n| Some((n, n.params.get(param)?))) else { return };
        let p = ui.painter().clone();
        p.hline(rect.x_range(), rect.max.y, Stroke::new(1.0, token::SURFACE_2));
        let (left, _) = rect.split_left_right_at_x(rect.min.x + self.left);
        let active = scene.is_active(node, param);
        p.rect_filled(left, 0.0, if active { token::SURFACE_2 } else { token::SURFACE_1 });
        if active {
            p.rect_filled(left.with_max_x(left.min.x + 3.0), 0.0, token::ACCENT);
        }
        let (named, key) = left.split_left_right_at_x(left.max.x - 24.0);
        // Its name makes it the value being animated.
        let r = ui.interact(named, ui.scope_id().with(("track", node, param, row)), Sense::click());
        let track = format!("{}.{param} track", n.name);
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, &track));
        if r.clicked() {
            if !scene.selection.contains(&node) {
                asks.push(Ask::Select(vec![node]));
            }
            asks.push(Ask::Touched { node, param: param.to_owned() });
        }
        let now = scene.comp.value_at(scene.registry, node, param, scene.frame).map(|v| short(&v)).unwrap_or_default();
        let text = p.with_clip_rect(named);
        let at = named.right_center() - vec2(4.0, 0.0);
        let colour = if active { token::TEXT } else { token::MUTED };
        let end = text.text(at, Align2::RIGHT_CENTER, now, FontId::monospace(11.0), colour).min.x;
        let at = pos2(left.min.x + 36.0 + depth as f32 * self.step, left.center().y);
        let colour = if active || r.hovered() { token::TEXT } else { token::MUTED };
        let text = p.with_clip_rect(named.with_max_x(end - 6.0));
        text.text(at, Align2::LEFT_CENTER, scene.label(node, param), FontId::proportional(12.0), colour);
        let frames = animate::frames(value);
        let at = egui::UiBuilder::new().max_rect(key).layout(egui::Layout::left_to_right(egui::Align::Center));
        let mut at = ui.new_child(at.id_salt(("track key", node, param, row)));
        if key_control(&mut at, &track, &scene.label(node, param), &frames, scene.frame, false, active, asks) {
            asks.extend(animate::toggle(scene.comp, scene.registry, node, param, scene.frame));
        }

        let line = rect.with_min_x(axis.x.min);
        let keys: Vec<Mark> = value.keys().into_iter().map(Mark::of).collect();
        let clip = ui.painter_at(line);
        let ends = keys.iter().fold((f64::MAX, f64::MIN), |(a, b), m| (a.min(m.frame), b.max(m.frame)));
        if ends.0 < ends.1 {
            let x = Rangef::new(axis.at(ends.0), axis.at(ends.1));
            clip.hline(x, line.center().y, Stroke::new(1.0, token::LINE));
        }
        // Between two keys: the stretch that gives this frame its value.
        let on = frames.iter().any(|f| (f - scene.frame).abs() < SAME_FRAME);
        let after = frames.partition_point(|f| *f < scene.frame);
        if !on && after > 0 && after < frames.len() {
            let x = Rangef::new(axis.at(frames[after - 1]), axis.at(frames[after]));
            clip.hline(x, line.center().y, Stroke::new(2.0, token::ACCENT));
        }
        for m in &keys {
            let c = pos2(axis.at(m.frame), line.center().y);
            self.spots.push((m.id, c));
            if !line.x_range().contains(c.x) {
                continue;
            }
            let hit = Rect::from_center_size(c, vec2(13.0_f32.min(axis.step().max(7.0)), KEY_ROW));
            let r = ui.interact(hit, ui.scope_id().with(("key", m.id, row)), Sense::click_and_drag());
            let picked = self.keys.contains(&m.id);
            let name = format!("{}.{param} key {}", n.name, show_number(m.frame, 2));
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, picked, &name));
            let fill = if picked { token::ACCENT } else { token::TEXT };
            let edge = if picked { Stroke::new(1.0, token::ACCENT) } else { Stroke::NONE };
            // The key at this frame has a diamond round it.
            if (m.frame - scene.frame).abs() < SAME_FRAME {
                let round = [vec2(0.0, -9.0), vec2(9.0, 0.0), vec2(0.0, 9.0), vec2(-9.0, 0.0)].map(|d| c + d);
                clip.add(Shape::convex_polygon(round.to_vec(), token::BG, Stroke::new(1.5, token::ACCENT)));
            }
            draw_key(&clip, c, 5.0, m.incoming, m.outgoing, fill, edge);
            self.key_input(ui, &r, axis, scene, m, asks);
            r.context_menu(|ui| self.key_menu(ui, scene, m.id, asks));
        }
    }

    fn key_input(&mut self, ui: &Ui, r: &Response, axis: Axis, scene: &LayersScene<'_>, m: &Mark, asks: &mut Vec<Ask>) {
        let mods = ui.input(|i| i.modifiers);
        if r.clicked() {
            let mut keys = if mods.shift || mods.command { self.keys.clone() } else { Vec::new() };
            match keys.iter().position(|k| *k == m.id) {
                Some(i) => {
                    keys.remove(i);
                }
                None => keys.push(m.id),
            }
            self.pick(keys, scene, asks);
        }
        if r.double_clicked() {
            asks.push(Ask::Frame(m.frame.round()));
        }
        if r.drag_started_by(PointerButton::Primary)
            && let Some(q) = ui.input(|i| i.pointer.press_origin())
        {
            if !self.keys.contains(&m.id) {
                self.pick(vec![m.id], scene, asks);
            }
            let frames = frames_of(scene.comp, &self.keys);
            let (lo, hi) = frames.iter().fold((f64::MAX, f64::MIN), |(a, b), f| (a.min(*f), b.max(*f)));
            // Alt on the first or last picked key scales about the other.
            let pivot = if !mods.alt || hi - lo < SAME_FRAME {
                None
            } else if (m.frame - lo).abs() < SAME_FRAME {
                Some(hi)
            } else if (m.frame - hi).abs() < SAME_FRAME {
                Some(lo)
            } else {
                None
            };
            self.drag = Some(Drag::Keys { from: axis.frame(q.x), at: m.frame, pivot });
        }
        if r.dragged()
            && let Some(Drag::Keys { from, at, pivot }) = &self.drag
            && let Some(q) = ui.input(|i| i.pointer.interact_pos())
        {
            let (request, says) = retime(&self.keys, *at, axis.frame(q.x) - from, *pivot, self.snap);
            asks.push(Ask::Redrag {
                what: if pivot.is_some() { "Scale keys".into() } else { "Move keys".into() },
                requests: request.into_iter().collect(),
            });
            readout(ui.painter(), q, says);
        }
    }

    fn key_menu(&mut self, ui: &mut Ui, scene: &LayersScene<'_>, key: Id, asks: &mut Vec<Ask>) {
        if !self.keys.contains(&key) {
            self.pick(vec![key], scene, asks);
        }
        use Interp::{Ease, Hold, Linear, Smooth};
        for (label, i, o) in [
            ("Linear", Some(Linear), Some(Linear)),
            ("Ease", Some(Ease), Some(Ease)),
            ("Ease in", Some(Ease), None),
            ("Ease out", None, Some(Ease)),
            ("Smooth", Some(Smooth), Some(Smooth)),
            ("Hold", None, Some(Hold)),
        ] {
            if ui.button(label).clicked()
                && let Some(a) = self.interp(i, o)
            {
                asks.push(a);
            }
        }
        ui.separator();
        if ui.button("Delete").clicked() {
            asks.push(Ask::Act(Action::Delete));
        }
    }

    /// Clicking nothing lets go of the keys; dragging on nothing picks by a
    /// box.
    fn background(&mut self, ui: &Ui, back: &Response, axis: Axis, scene: &LayersScene<'_>, asks: &mut Vec<Ask>) {
        if back.clicked() {
            self.keys.clear();
        }
        if back.drag_started_by(PointerButton::Primary)
            && let Some(q) = ui.input(|i| i.pointer.press_origin())
            && axis.x.contains(q.x)
        {
            self.drag = Some(Drag::Box(q));
        }
        if let (Some(Drag::Box(from)), Some(q)) = (&self.drag, back.interact_pointer_pos())
            && back.dragged()
        {
            let b = Rect::from_two_pos(*from, q);
            let fill = token::ACCENT.gamma_multiply(0.1);
            ui.painter().rect(b, 0.0, fill, Stroke::new(1.0, token::ACCENT), StrokeKind::Inside);
            let keys: Vec<Id> = self.spots.iter().filter(|(_, at)| b.contains(*at)).map(|(k, _)| *k).collect();
            if keys != self.keys {
                self.pick(keys, scene, asks);
            }
        }
    }
}

/// Whose curves Curves lists: more than the value being animated.
fn curves_of(scene: &LayersScene<'_>) -> String {
    let moves = |id: &&Id| !curves::curves(scene.comp, std::slice::from_ref(*id)).is_empty();
    match scene.selection.iter().filter(moves).collect::<Vec<_>>()[..] {
        [] => "Curves of every node listed".into(),
        [id] => format!("Curves of {}", scene.comp.label(*id)),
        ref many => format!("Curves of {} selected nodes", many.len()),
    }
}

/// Whose inputs the rows are.
fn scope_text(ui: &Ui, rect: Rect, scene: &LayersScene<'_>) {
    let Some(n) = scene.top.and_then(|id| scene.comp.node(id)) else { return };
    let p = ui.painter();
    let (y, font) = (rect.center().y, FontId::proportional(12.0));
    let at = p.text(pos2(rect.min.x, y), Align2::LEFT_CENTER, "Inputs to", font, token::MUTED).max.x + 5.0;
    let g = controls::elide(p, &n.name, theme::bold(12.5), token::TEXT, rect.max.x - at);
    let size = g.size();
    p.galley(pos2(at, y - size.y / 2.0), g, token::TEXT);
    let on = Rect::from_min_size(pos2(rect.min.x, rect.min.y), vec2(at + size.x - rect.min.x, rect.height()));
    let r = ui.interact(on, ui.scope_id().with("scope"), Sense::hover());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("Inputs to {}", n.name)));
    r.on_hover_text(format!(
        "{} is in the viewer: the timeline lists it and every node that feeds it. View another node to list that one's. \
         The order of the rows never changes the picture: the connections in the graph do.",
        n.name
    ));
}

/// What to do where there is nothing to show, and a button for it, if it is
/// pressed.
fn empty(ui: &mut Ui, rect: Rect, text: &str, button: Option<&str>) -> bool {
    let room = rect.shrink2(vec2(16.0, 4.0));
    let p = ui.painter_at(rect);
    let job = egui::text::LayoutJob::simple(
        text.to_owned(),
        FontId::proportional(theme::UI_SIZE),
        token::MUTED,
        room.width().min(460.0),
    );
    let g = p.layout_job(job);
    let high = g.size().y + if button.is_some() { 34.0 } else { 0.0 };
    let top = room.center().y - high / 2.0;
    let end = top + g.size().y;
    p.galley(pos2(room.center().x - g.size().x / 2.0, top), g, token::MUTED);
    let Some(name) = button else { return false };
    let at = Rect::from_center_size(pos2(room.center().x, end + 20.0), vec2(150.0, 26.0));
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(at).id_salt("empty"));
    ui.put(at, egui::Button::new(name)).clicked()
}

/// The first and the last of these frames.
fn ends(frames: &[f64]) -> (f64, f64) {
    if frames.is_empty() {
        return (0.0, 0.0);
    }
    frames.iter().fold((f64::MAX, f64::MIN), |(a, b), f| (a.min(*f), b.max(*f)))
}

/// How each of these keys goes on to the next.
fn interps(comp: &Comp, keys: &[Id]) -> Vec<Interp> {
    let on = keys.iter().filter_map(|id| {
        let (node, param) = comp.find_key(*id)?;
        comp.node(node)?.params.get(&param)?.keys().into_iter().find(|k| k.id == *id).map(|k| k.out_interp)
    });
    on.collect()
}

/// The value being animated, with its key at this frame and the ways to the
/// keys either side; its name opens the others there are to choose from.
fn active_key(ui: &mut Ui, rect: Rect, scene: &LayersScene<'_>, asks: &mut Vec<Ask>) {
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    let room = rect.shrink2(vec2(8.0, 4.0));
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(room).layout(layout).id_salt("active key"));
    let mut text = RichText::new("Choose a parameter").color(token::MUTED);
    if let Some((node, param)) = scene.active {
        let (name, label) = (scene.comp.label(*node), scene.label(*node, param));
        let frames = animate::key_frames(scene.comp, *node, param);
        let says = format!("{name}.{param}");
        ui.scope(|ui| {
            if key_control(ui, &says, &label, &frames, scene.frame, true, true, asks) {
                asks.extend(animate::toggle(scene.comp, scene.registry, *node, param, scene.frame));
            }
        });
        ui.add_space(4.0);
        text = RichText::new(format!("{name} · {label}")).color(token::TEXT);
    }
    let from = scene.active.map(|(n, _)| *n).or(scene.shown);
    let of = from.map(|id| (id, animate::choices(scene.comp, scene.registry, id))).filter(|(_, c)| !c.is_empty());
    ui.spacing_mut().button_padding.x = 5.0;
    // Room at its right for the mark that says it opens.
    let room = ui.available_width() - 14.0;
    let button = egui::Button::new(text).truncate().frame_when_inactive(false);
    let r = ui.scope(|ui| {
        ui.set_max_width(room);
        ui.add_enabled(of.is_some(), button)
    });
    let r = r.inner;
    if of.is_some() {
        let ink = if r.hovered() { token::TEXT } else { token::MUTED };
        icons::chevron(ui.painter(), r.rect.right_center() + vec2(6.0, 0.0), 3.5, true, ink);
    }
    let r = r.on_hover_text("The parameter K keys. Click to choose another of this node's.");
    let r = r.on_disabled_hover_text("Select a node with a setting that can change over time");
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, of.is_some(), "Parameter to animate"));
    let Some((id, choices)) = of else { return };
    egui::Popup::menu(&r).show(|ui| {
        ui.set_width(220.0);
        ui.label(RichText::new(format!("{} can animate", scene.comp.label(id))).small().color(token::MUTED));
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for (param, label) in choices {
                let n = animate::key_frames(scene.comp, id, &param).len();
                let about = match n {
                    0 => String::new(),
                    1 => "1 key".into(),
                    n => format!("{n} keys"),
                };
                let on = scene.is_active(id, &param);
                if controls::choice(ui, on, &label, &about, None, token::TEXT).clicked() {
                    if !scene.selection.contains(&id) {
                        asks.push(Ask::Select(vec![id]));
                    }
                    asks.push(Ask::Touched { node: id, param });
                    ui.close();
                }
            }
        });
    });
}

/// A field was finished: typed and left, or dragged and let go.
fn finished(r: &Response) -> bool {
    r.lost_focus() || r.drag_stopped()
}

/// The selection a click on `id` makes: Shift or Ctrl adds it or takes it
/// away.
fn with_click(selection: &[Id], id: Id, ui: &Ui) -> Vec<Id> {
    if !ui.input(|i| i.modifiers.shift || i.modifiers.command) {
        return vec![id];
    }
    let mut s = selection.to_vec();
    match s.iter().position(|n| *n == id) {
        Some(i) => {
            s.remove(i);
        }
        None => s.push(id),
    }
    s
}

fn interp(keys: &[Id], incoming: Option<Interp>, outgoing: Option<Interp>) -> Json {
    let mut r = json!({"cmd": "key.set_interp", "keys": keys});
    if let Some(i) = incoming {
        r["in"] = json!(i);
    }
    if let Some(o) = outgoing {
        r["out"] = json!(o);
    }
    r
}

/// The frames of these keys.
#[must_use]
pub fn frames_of(comp: &Comp, keys: &[Id]) -> Vec<f64> {
    let on = keys.iter().filter_map(|id| {
        let (node, param) = comp.find_key(*id)?;
        comp.node(node)?.params.get(&param)?.keys().into_iter().find(|k| k.id == *id).map(|k| k.frame)
    });
    on.collect()
}

/// What a drag on a bar asks for, `by` frames from where it began. Sliding
/// takes the range, the offset and the node's keys along together, so the
/// node does what it did, later.
fn slide(name: &str, node: Id, part: BarPart, t: TimeRange, keys: &[Id], by: i64) -> (String, Vec<Json>, String) {
    match part {
        BarPart::In => {
            let v = (t.first + by).min(t.last);
            let set = json!({"cmd": "node.set_time", "node": node, "in": v});
            (format!("Trim {name}"), if v == t.first { vec![] } else { vec![set] }, format!("in {v}"))
        }
        BarPart::Out => {
            let v = (t.last + by).max(t.first);
            let set = json!({"cmd": "node.set_time", "node": node, "out": v});
            (format!("Trim {name}"), if v == t.last { vec![] } else { vec![set] }, format!("out {v}"))
        }
        BarPart::Middle => {
            let mut r = Vec::new();
            if by != 0 {
                let (first, last, offset) = (t.first + by, t.last + by, t.offset + by);
                r.push(json!({"cmd": "node.set_time", "node": node, "in": first, "out": last, "offset": offset}));
                if !keys.is_empty() {
                    r.push(json!({"cmd": "key.move", "keys": keys, "delta": by}));
                }
            }
            (format!("Slide {name}"), r, format!("{by:+}  offset {:+}", t.offset + by))
        }
    }
}

/// What a drag on the keys asks for: the grabbed key, at frame `at`, dragged
/// `by` frames; about `pivot`, the rest spread in proportion.
fn retime(keys: &[Id], at: f64, by: f64, pivot: Option<f64>, snap: bool) -> (Option<Json>, String) {
    let to = if snap { (at + by).round() } else { ((at + by) * 100.0).round() / 100.0 };
    match pivot {
        None => {
            let delta = to - at;
            let r = (delta != 0.0).then(|| json!({"cmd": "key.move", "keys": keys, "delta": delta}));
            (r, format!("{}  ({}{})", show_number(to, 2), if delta < 0.0 { "" } else { "+" }, show_number(delta, 2)))
        }
        Some(p) => {
            let factor = (to - p) / (at - p);
            let r = (factor > 0.0 && factor != 1.0)
                .then(|| json!({"cmd": "key.scale", "keys": keys, "pivot": p, "factor": factor}));
            (r, format!("× {}", show_number(factor.max(0.0), 3)))
        }
    }
}

/// A button with a key's shape on it, and its name where there is room.
/// `on` when the picked keys are all of that shape.
fn key_button(ui: &mut Ui, i: Interp, name: &str, enabled: bool, on: bool, named: bool) -> Response {
    let font = FontId::proportional(12.0);
    let text = ui.painter().layout_no_wrap(name.to_owned(), font, Color32::PLACEHOLDER);
    let w = if named { text.size().x + 32.0 } else { 26.0 };
    let (rect, r) = ui.allocate_exact_size(vec2(w, 24.0), if enabled { Sense::click() } else { Sense::hover() });
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, on, name));
    let fill = match (on, enabled && (r.hovered() || r.has_focus())) {
        (true, _) => token::PICKED,
        (_, true) => token::LINE,
        _ => token::SURFACE_2,
    };
    let p = ui.painter();
    p.rect_filled(rect, f32::from(controls::CORNER), if enabled { fill } else { token::FIELD });
    let colour = if enabled { token::TEXT } else { token::MUTED.gamma_multiply(0.6) };
    let at = pos2(rect.min.x + 13.0, rect.center().y);
    draw_key(p, at, 5.0, i, i, colour, Stroke::NONE);
    if named {
        p.galley(pos2(rect.min.x + 24.0, rect.center().y - text.size().y / 2.0), text, colour);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(v: &Json) -> Id {
        serde_json::from_value(v.clone()).unwrap()
    }

    #[test]
    fn sliding_takes_the_keys_along() {
        let n = id(&json!("n_000001"));
        let k = [id(&json!("k_000001"))];
        let t = TimeRange { first: 1001, last: 1024, offset: 0 };
        let (_, r, _) = slide("A", n, BarPart::Middle, t, &k, 5);
        assert_eq!((&r[0]["in"], &r[0]["out"], &r[0]["offset"]), (&json!(1006), &json!(1029), &json!(5)));
        assert_eq!(r[1]["delta"], json!(5));
        assert!(slide("A", n, BarPart::Middle, t, &k, 0).1.is_empty(), "back where it was, nothing to do");
        // Trimming stops at the other end.
        let (_, r, _) = slide("A", n, BarPart::In, t, &k, 900);
        assert_eq!(r[0]["in"], json!(1024));
    }

    #[test]
    fn keys_move_to_whole_frames_and_scale_about_the_other_end() {
        let k = [id(&json!("k_000001"))];
        assert_eq!(retime(&k, 10.0, 2.3, None, true).0.unwrap()["delta"], json!(2.0));
        assert_eq!(retime(&k, 10.0, 2.3, None, false).0.unwrap()["delta"].as_f64().unwrap().round(), 2.0);
        assert_eq!(retime(&k, 10.0, 0.2, None, true).0, None);
        let r = retime(&k, 20.0, 10.0, Some(10.0), true).0.unwrap();
        assert_eq!((&r["pivot"], &r["factor"]), (&json!(10.0), &json!(2.0)));
        // It can't turn the keys round.
        assert_eq!(retime(&k, 20.0, -15.0, Some(10.0), true).0, None);
    }
}
