// SPDX-License-Identifier: MIT OR Apache-2.0
//! Properties (ui-design.md, Properties): a node's parameters as rows, used
//! by the inspector and by a card opened in the graph. Each row has a dot
//! when its value isn't the default, its label with the term under it, a
//! control for its type, and a key diamond. A group's rows are its knobs,
//! then the group's own parameters.

use std::collections::BTreeMap;

use egui::{Align, Color32, Layout, RichText, Sense, Stroke, Ui, vec2};
use protostar_commands::recipes::Library;
use protostar_graph::manifest::{Manifest, ParamSpec, ParamType, SHARED_PARAMS};
use protostar_graph::value::SAME_FRAME;
use protostar_graph::{Comp, Id, Level, Named, ParamValue, Plain, Registry, Target};
use serde_json::{Value as Json, json};

use crate::animate;
use crate::ask::Ask;
use crate::controls;
use crate::fields::{Face, Fields, Look, Number, Out, fit_number, show_number};
use crate::footage::{self, Footage};
use crate::images::{self, ImageLayers};
use crate::picker::{self, Picked, ScreenColour};
use crate::render::Renders;
use crate::spaces::{self, Names};
use crate::theme::{self, token};

mod write;

/// What the rows read.
#[derive(Clone, Copy, Debug)]
pub struct PropScene<'a> {
    pub(crate) grain: Option<&'a crate::grain::Sampler>,
    pub comp: &'a Comp,
    pub registry: &'a Registry,
    pub recipes: &'a Library,
    pub frame: f64,
    /// For swatches and the picker.
    pub screen: Option<&'a ScreenColour>,
    /// What the probe last read, for the picker.
    pub probe: Option<[f64; 3]>,
    /// The inspected Read's range, or the Read directly feeding a TimeOffset.
    pub footage: Option<&'a Footage>,
    /// What the comp's colour config names, for pickers.
    pub names: Option<Names<'a>>,
    /// The renders that run, and the play range, for a Write's buttons.
    pub renders: Option<(&'a Renders, [i64; 2])>,
    /// What layers the images at the nodes' inputs have, for pickers.
    pub images: Option<&'a ImageLayers>,
    /// The value being animated: K's.
    pub target: Option<&'a (Id, String)>,
    /// The shape tool, for a Roto's list of shapes.
    pub roto: Option<RotoNow<'a>>,
}

/// The Roto tool, which the viewer draws with too, and the node in the
/// viewer.
#[derive(Clone, Copy, Debug)]
pub struct RotoNow<'a> {
    pub tool: &'a crate::roto::RotoTool,
    pub seen: Option<Id>,
}

/// A node type's name in words, for a menu: what else it is called when that
/// is its label with spaces, as `Invert Alpha`, or its label.
#[must_use]
pub fn type_name(m: &Manifest) -> &str {
    m.aka.iter().find(|a| a.contains(' ') && a.replace(' ', "") == m.label).unwrap_or(&m.label)
}

impl PropScene<'_> {
    /// How the image layer a row names stands; `None` for other rows.
    fn layer(&self, row: &Row) -> Option<images::Look> {
        let names = row.spec.layers.as_ref()?;
        let node = row.targets.first().map_or(row.node, |t| t.node);
        Some(images::look(self.images?, self.comp, node, names, row.value.as_ref()?.as_str()?))
    }

    fn is_target(&self, row: &Row) -> bool {
        self.target.is_some_and(|(n, p)| *n == row.node && *p == row.param)
    }
}

/// One parameter, or one of a group's knobs, as its row shows it.
#[derive(Clone, Debug)]
pub struct Row {
    /// The node a `param.set` names: the group, for a knob.
    pub node: Id,
    pub param: String,
    pub spec: ParamSpec,
    pub knob: bool,
    /// The parameters that hold the value: itself, or a knob's targets.
    pub targets: Vec<Target>,
    pub stored: ParamValue,
    /// The value at the frame; `None` when an expression fails there.
    pub value: Option<Plain>,
    /// Why there is no value.
    pub error: Option<String>,
    /// The manifest's default; `None` for a knob, whose targets the recipe
    /// set.
    pub default: Option<Plain>,
}

impl Row {
    #[must_use]
    pub fn label(&self) -> String {
        self.spec.label.clone().unwrap_or_else(|| humanize(&self.param))
    }

    fn matches(&self, scene: &PropScene<'_>, find: &str) -> bool {
        let term = self.spec.term.as_deref().unwrap_or_default();
        let group = self.spec.group.as_deref().unwrap_or_default();
        let label = self.label();
        // A layer is found by its name, its input's and that of the node
        // there too.
        let look = scene.layer(self);
        let now = self.value.as_ref().filter(|_| look.is_some()).and_then(Plain::as_str);
        let from = look.and_then(|l| l.source).map(|s| [images::input_label(&s.input), s.name]);
        let of = from.iter().flatten().map(String::as_str).chain(now);
        let named = [label.as_str(), term, group, self.param.as_str()].into_iter().chain(of);
        named.into_iter().any(|t| t.to_lowercase().contains(find))
    }

    pub(crate) fn changed(&self) -> bool {
        self.default.as_ref().is_some_and(|d| self.stored != ParamValue::Const(d.clone()))
    }

    pub(crate) fn set(&self, value: &Plain, frame: f64) -> Json {
        json!({"cmd": "param.set", "node": self.node, "param": self.param, "value": value, "frame": frame})
    }

    fn set_expr(&self, text: &str) -> Json {
        json!({"cmd": "param.set_expr", "node": self.node, "param": self.param, "expr": text})
    }

    /// The expression of dimension `i`, when the value is split.
    fn part_expr(&self, i: usize) -> Option<&str> {
        match &self.stored {
            ParamValue::Split(parts) => match parts.get(i)? {
                ParamValue::Expr(t) => Some(t),
                _ => None,
            },
            _ => None,
        }
    }

    /// Dimension `i` set to an expression, the others kept as they are.
    fn set_part_expr(&self, i: usize, text: &str) -> Result<Json, String> {
        let mut parts = match &self.stored {
            ParamValue::Split(parts) => parts.clone(),
            ParamValue::Const(v) => {
                let n = v.numbers().unwrap_or_default();
                n.into_iter().map(|n| ParamValue::Const(Plain::Float(n))).collect()
            }
            _ => return Err("Separate the dimensions first: right-click the name.".into()),
        };
        let Some(part) = parts.get_mut(i) else { return Err("There is no such dimension.".into()) };
        *part = ParamValue::Expr(text.to_owned());
        let value = ParamValue::Split(parts);
        Ok(json!({"cmd": "param.set", "node": self.node, "param": self.param, "value": value}))
    }

    /// Dimension `i`, which is an expression, set to a number.
    fn without_part(&self, i: usize, v: f64) -> Option<Json> {
        let ParamValue::Split(parts) = &self.stored else { return None };
        let mut parts = parts.clone();
        *parts.get_mut(i)? = ParamValue::Const(Plain::Float(v));
        let value = ParamValue::Split(parts);
        Some(json!({"cmd": "param.set", "node": self.node, "param": self.param, "value": value}))
    }

    /// Back to the default, without its keys.
    pub(crate) fn reset(&self) -> Option<Ask> {
        self.to_default().map(Ask::send)
    }

    fn to_default(&self) -> Option<Json> {
        let d = self.default.as_ref()?;
        Some(json!({"cmd": "param.set", "node": self.node, "param": self.param, "value": {"const": d}}))
    }
}

/// The artist is at this row: the help is about it, and where it can change
/// over time it is the value being animated. A row that can't leaves the
/// one before it.
pub(crate) fn touch(row: &Row, fields: &mut Fields) {
    let at = (row.node, row.param.clone());
    if keyed(row) {
        fields.target = Some(at.clone());
    }
    fields.focused = Some(at);
}

/// `screen_colour` as `Screen colour`.
pub(crate) fn humanize(name: &str) -> String {
    let words = name.replace('_', " ");
    let mut c = words.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

/// Node `id`'s rows: a group's knobs first, then its parameters in manifest
/// order.
#[must_use]
pub fn rows(scene: &PropScene<'_>, id: Id) -> Vec<Row> {
    let Some(node) = scene.comp.node(id) else { return Vec::new() };
    let Some(m) = scene.registry.get(&node.ty) else { return Vec::new() };
    let mut out = Vec::new();
    let recipe = node.recipe.as_ref().and_then(|r| scene.recipes.get(&r.id).ok()).map(|(r, _)| r);
    for k in &node.knobs {
        let Some(first) = k.targets.first() else { continue };
        let Some(t) = scene.comp.node(first.node) else { continue };
        let Some(stored) = t.params.get(&first.param) else { continue };
        let Some(mut spec) = scene.registry.get(&t.ty).and_then(|m| m.param(&first.param)).cloned() else { continue };
        let (value, error) = value_of(scene, id, &k.name);
        spec.ty = k.ty;
        spec.label = Some(k.label.clone());
        (spec.section, spec.group) = (None, None);
        if let Some(rk) = recipe.and_then(|r| r.knob(&k.name)) {
            spec.range = rk.range.or(spec.range);
            spec.term.clone_from(&rk.term);
            spec.unit = rk.unit.clone().or(spec.unit);
        }
        out.push(Row {
            node: id,
            param: k.name.clone(),
            spec,
            knob: true,
            targets: k.targets.clone(),
            stored: stored.clone(),
            value,
            error,
            default: None,
        });
    }
    for (name, spec) in &m.params {
        let stored = node.params.get(name).cloned().unwrap_or_else(|| ParamValue::Const(spec.default.clone()));
        let (value, error) = value_of(scene, id, name);
        out.push(Row {
            node: id,
            param: name.clone(),
            spec: spec.clone(),
            knob: false,
            targets: vec![Target { node: id, param: name.clone() }],
            value,
            error,
            stored,
            default: Some(spec.default.clone()),
        });
    }
    out
}

/// The few of a node's rows its open card shows: the manifest's `quick`, or
/// a group's first knobs.
#[must_use]
pub fn quick(scene: &PropScene<'_>, id: Id) -> Vec<Row> {
    let all = rows(scene, id);
    if all.iter().any(|r| r.knob) {
        return all.into_iter().filter(|r| r.knob).take(4).collect();
    }
    let m = scene.comp.node(id).and_then(|n| scene.registry.get(&n.ty));
    all.into_iter().filter(|r| m.is_some_and(|m| m.quick.contains(&r.param))).collect()
}

/// Whether a node's card has anything to open to: what [`quick`] would
/// give, told without working any value out.
#[must_use]
pub fn opens(comp: &Comp, registry: &Registry, node: &protostar_graph::Node) -> bool {
    let knob = |k: &protostar_graph::Knob| {
        let Some(t) = k.targets.first() else { return false };
        let Some(n) = comp.node(t.node).filter(|n| n.params.contains_key(&t.param)) else { return false };
        registry.get(&n.ty).is_some_and(|m| m.param(&t.param).is_some())
    };
    let quick = || registry.get(&node.ty).is_some_and(|m| m.quick.iter().any(|q| m.param(q).is_some()));
    node.knobs.iter().any(knob) || quick()
}

fn value_of(scene: &PropScene<'_>, id: Id, param: &str) -> (Option<Plain>, Option<String>) {
    match scene.comp.value_at(scene.registry, id, param, scene.frame) {
        Ok(v) => (Some(v), None),
        Err(e) => (None, Some(e.message)),
    }
}

/// The card's one line: the manifest's `summary` with each `{param}` filled
/// in (node style guide, How a node looks).
#[must_use]
pub fn summary(comp: &Comp, registry: &Registry, recipes: &Library, id: Id, frame: f64) -> String {
    let Some(node) = comp.node(id) else { return String::new() };
    if let Some(r) = &node.recipe {
        return recipes.get(&r.id).map_or_else(|_| r.id.clone(), |(r, _)| r.label.clone());
    }
    if let Some(g) = &node.graph {
        let n = g.nodes.len();
        return format!("{n} node{}", if n == 1 { "" } else { "s" });
    }
    let Some(m) = registry.get(&node.ty) else { return format!("{} isn't in this build", node.ty.id) };
    if node.ty.is("protostar.clone-paint")
        && let Some(ParamValue::Const(v)) = node.params.get("paint")
    {
        let n = v.get("strokes").and_then(Plain::as_list).map_or(0, <[Plain]>::len);
        let tracked =
            if v.get("motion").and_then(Plain::as_list).is_some_and(|m| !m.is_empty()) { "Tracked · " } else { "" };
        return format!("{tracked}{n} stroke{}", if n == 1 { "" } else { "s" });
    }
    if node.ty.is("protostar.planar-tracker")
        && let Some(ParamValue::Const(v)) = node.params.get("tracks")
        && let Some(points) = v.get("points").and_then(Plain::as_list)
    {
        return points
            .first()
            .and_then(|p| p.get("keys")?.as_list())
            .map_or_else(|| "Draw surface".into(), |keys| format!("Surface · {}f", keys.len()));
    }
    if node.ty.is("protostar.tracker-2d")
        && let Some(ParamValue::Const(v)) = node.params.get("tracks")
        && let Some(points) = v.get("points").and_then(Plain::as_list)
    {
        let enabled = points.iter().filter(|p| p.get("enabled").and_then(Plain::as_bool) == Some(true)).count();
        let total = points.len();
        return if total == 0 {
            "Add a point".into()
        } else if enabled != total {
            format!("{enabled}/{total} enabled")
        } else if total == 1 {
            "1 point".into()
        } else {
            format!("{total} points")
        };
    }
    let Some(template) = &m.summary else { return m.label.clone() };
    let mut out = String::new();
    let mut rest = template.as_str();
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        let Some((name, tail)) = after.split_once('}') else {
            rest = after;
            break;
        };
        out.push_str(&summary_value(m, node.params.get(name), name, frame));
        rest = tail;
    }
    out.push_str(rest);
    out.replace("\r\n", "\n").replace(['\r', '\n'], " ↵ ")
}

fn summary_value(m: &Manifest, v: Option<&ParamValue>, name: &str, frame: f64) -> String {
    let Some(spec) = m.param(name) else { return String::new() };
    if let Some(ParamValue::Expr(e)) = v {
        return format!("= {e}");
    }
    let v = v.and_then(|v| v.at(frame)).unwrap_or_else(|| spec.default.clone());
    match (&v, spec.ty) {
        (Plain::Str(s), ParamType::Path) => {
            let file = s.rsplit(['/', '\\']).next().unwrap_or(s);
            if file.is_empty() { "no file".into() } else { file.to_owned() }
        }
        (Plain::Str(s), _) => option_label(spec, s).to_lowercase(),
        (Plain::Bool(b), _) => {
            let label = spec.label.clone().unwrap_or_else(|| humanize(name)).to_lowercase();
            if *b { label } else { format!("{label} off") }
        }
        _ => {
            let n = v.numbers().unwrap_or_default();
            // A colour whose R, G and B agree, or an even vector, reads as one.
            let shown = if spec.ty == ParamType::Colour { &n[..n.len().min(3)] } else { &n[..] };
            if shown.windows(2).all(|w| w[0] == w[1]) {
                shown.first().map_or(String::new(), |x| show_number(*x, 2))
            } else {
                shown.iter().map(|x| show_number(*x, 2)).collect::<Vec<_>>().join(" ")
            }
        }
    }
}

fn option_label<'a>(spec: &'a ParamSpec, id: &'a str) -> &'a str {
    spec.options.iter().position(|o| o == id).and_then(|i| spec.option_labels.get(i)).map_or(id, String::as_str)
}

/// How much bigger than 100% `ui` draws: a card's rows follow the graph's
/// zoom.
fn scale(ui: &Ui) -> f32 {
    ui.spacing().interact_size.y / 26.0
}

/// The place name of a card's rows.
pub const CARD: &str = "card";
/// The place name of the inspector's.
pub const PANEL: &str = "panel";
/// How the numbers under a colour wheel are laid out: on one line.
const TIGHT: &str = "tight";

/// A parameter's name: what it means on hover, its menu on a right-click.
pub(crate) fn name(
    ui: &mut Ui,
    place: &str,
    scene: &PropScene<'_>,
    row: &Row,
    text: RichText,
    fields: &mut Fields,
    asks: &mut Vec<Ask>,
) {
    let name = ui.add(egui::Label::new(text).truncate().show_tooltip_when_elided(false).sense(Sense::click()));
    let name = name.on_hover_ui(|ui| define(ui, row));
    name.context_menu(|ui| label_menu(ui, place, scene, row, fields, asks));
    if place == PANEL && footage::timing::is_offset(scene, row) && ui.available_width() >= 16.0 {
        footage::timing::info(ui, row.node);
    }
}

/// Whether a row has a key diamond: its value takes keys.
fn keyed(row: &Row) -> bool {
    animate::takes_keys(&row.spec, &row.stored).is_ok()
}

/// Whether a row's control is words, which want all the room there is.
fn is_words(place: &str, row: &Row, fields: &Fields) -> bool {
    matches!(row.stored, ParamValue::Expr(_))
        || fields.is_open(&expr_key(place, row))
        || row.spec.ty == ParamType::Path
        || (row.spec.ty == ParamType::String && row.spec.names.is_none() && row.spec.layers.is_none())
}

/// A row's key diamond with its arrows, 48 wide.
pub(crate) fn keys(ui: &mut Ui, scene: &PropScene<'_>, row: &Row, asks: &mut Vec<Ask>) {
    if keyed(row) {
        ui.scope(|ui| diamond(ui, scene, row, &row.label(), true, asks));
    }
}

/// A colour's numbers alone, or the expression that gives them.
pub(crate) fn exact(
    ui: &mut Ui,
    place: &str,
    tight: bool,
    scene: &PropScene<'_>,
    row: &Row,
    fields: &mut Fields,
    asks: &mut Vec<Ask>,
) {
    let label = row.label();
    if matches!(row.stored, ParamValue::Expr(_)) || fields.is_open(&expr_key(place, row)) {
        expression(ui, place, scene, row, &label, fields, asks);
    } else if let Some(n) = row.value.as_ref().and_then(Plain::numbers) {
        number_fields(
            ui,
            if tight { TIGHT } else { place },
            &format!("{place}.{}.{}", row.node, row.param),
            scene,
            row,
            &label,
            &n,
            fields,
            asks,
        );
    }
}

/// A colour's swatch, which opens the picker.
pub(crate) fn swatch(
    ui: &mut Ui,
    place: &str,
    scene: &PropScene<'_>,
    row: &Row,
    size: egui::Vec2,
    asks: &mut Vec<Ask>,
) {
    let Some(n) = row.value.as_ref().and_then(Plain::numbers).filter(|n| n.len() >= 3) else { return };
    let key = format!("{place}.{}.{}", row.node, row.param);
    let picked = picker::swatch(ui, &key, &row.label(), [n[0], n[1], n[2]], size, scene.screen, scene.probe);
    let with = |c: [f64; 3]| {
        let mut v = n.clone();
        v[..3].copy_from_slice(&c);
        row.set(&Plain::floats(v), scene.frame)
    };
    match picked {
        Some(Picked::Dragged(c)) => {
            asks.push(Ask::Drag {
                what: format!("Set {}.{}", scene.comp.label(row.node), row.param),
                request: with(c),
            });
        }
        Some(Picked::Probe(c)) => asks.push(Ask::send(with(c))),
        None => {}
    }
}

/// Draws one row. `place` keeps a card's rows apart from the inspector's.
pub fn row(ui: &mut Ui, place: &str, scene: &PropScene<'_>, row: &Row, fields: &mut Fields, asks: &mut Vec<Ask>) {
    if let Some(now) = scene.roto.filter(|_| place == PANEL && row.spec.ty == ParamType::Shapes) {
        crate::roto_panel::ui(ui, scene, now, row, fields, asks);
        return;
    }
    let label = row.label();
    line(ui, place, scene, row, fields, asks, |ui, fields, asks| control(ui, place, scene, row, &label, fields, asks));
}

/// A row's dot, name and keys, round the control `draw` draws.
pub(crate) fn line(
    ui: &mut Ui,
    place: &str,
    scene: &PropScene<'_>,
    row: &Row,
    fields: &mut Fields,
    asks: &mut Vec<Ask>,
    draw: impl FnOnce(&mut Ui, &mut Fields, &mut Vec<Ask>),
) {
    if place != CARD {
        panel_line(ui, place, scene, row, fields, asks, draw);
        return;
    }
    // A card is narrow: shorter labels, and no arrows from key to key.
    let k = scale(ui);
    let label = row.label();
    let label_w = 86.0 * k;
    let drawn = ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0 * k;
        // The dot: a click puts the default back.
        let (dot, r) = ui.allocate_exact_size(vec2(8.0, 24.0) * k, Sense::click());
        if row.changed() {
            ui.painter().circle_filled(dot.center(), 3.0 * k, token::ACCENT);
            let r = r.on_hover_text("Changed. Click to put the default back.");
            if r.accessible_name(format!("Reset {label}")).clicked() {
                asks.extend(row.reset());
            }
        }
        ui.allocate_ui_with_layout(vec2(label_w, 24.0 * k), Layout::top_down(Align::Min), |ui| {
            ui.set_width(label_w);
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(4.0 * k);
            name(ui, place, scene, row, RichText::new(&label), fields, asks);
        });
        let keys_w = if row.spec.animatable { 20.0 * k } else { 0.0 };
        let w = (ui.available_width() - keys_w).max(60.0 * k);
        ui.allocate_ui_with_layout(vec2(w, 24.0 * k), Layout::top_down(Align::Min), |ui| {
            ui.set_width(w);
            draw(ui, fields, asks);
        });
        if keyed(row) {
            diamond(ui, scene, row, &label, false, asks);
        }
    });
    if ui.rect_contains_pointer(drawn.response.rect) {
        fields.hovered = Some((row.node, row.param.clone()));
    }
}

/// A panel's row (parameter-controls.md): the dot of a changed value, the
/// label, the control and the keys, each in its place whatever the row
/// holds, so they line up down the panel.
fn panel_line(
    ui: &mut Ui,
    place: &str,
    scene: &PropScene<'_>,
    row: &Row,
    fields: &mut Fields,
    asks: &mut Vec<Ask>,
    draw: impl FnOnce(&mut Ui, &mut Fields, &mut Vec<Ask>),
) {
    if fields.bring.as_ref().is_some_and(|(n, p)| *n == row.node && *p == row.param) {
        fields.bring = None;
        let at = egui::Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), crate::controls::ROW));
        ui.scroll_to_rect(at, None);
    }
    use controls::{KEYS, RESET, ROW};
    let label = row.label();
    let shape = controls::shape(ui.available_width());
    let keyed = keyed(row);
    let words = is_words(place, row, fields) && !keyed;
    let drawn = ui.scope(|ui| {
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        let mut draw = Some(draw);
        ui.horizontal_top(|ui| {
            dot(ui, row, &label, asks);
            let cell = vec2(shape.label, ROW);
            ui.allocate_ui_with_layout(cell, Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_size(cell);
                ui.set_max_width(shape.label - 8.0);
                name(ui, place, scene, row, RichText::new(&label), fields, asks);
            });
            if !shape.stacked
                && let Some(draw) = draw.take()
            {
                let w = shape.controls + if words { KEYS } else { 0.0 };
                ui.allocate_ui_with_layout(vec2(w, ROW), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(w);
                    draw(ui, fields, asks);
                });
            }
            if keyed {
                diamond(ui, scene, row, &label, true, asks);
            }
        });
        if let Some(draw) = draw.take() {
            ui.horizontal_top(|ui| {
                ui.add_space(RESET);
                ui.allocate_ui_with_layout(vec2(shape.controls, ROW), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(shape.controls);
                    draw(ui, fields, asks);
                });
            });
        }
    });
    if ui.rect_contains_pointer(drawn.response.rect) {
        fields.hovered = Some((row.node, row.param.clone()));
    }
}

/// The dot before a changed value: a click puts the default back.
pub(crate) fn dot(ui: &mut Ui, row: &Row, label: &str, asks: &mut Vec<Ask>) {
    let (cell, r) = ui.allocate_exact_size(vec2(controls::RESET, controls::ROW), Sense::click());
    if !row.changed() {
        return;
    }
    let at = cell.left_center() + vec2(5.0, 0.0);
    ui.painter().circle_filled(at, 3.0, token::ACCENT);
    if r.hovered() || r.has_focus() {
        ui.painter().circle_stroke(at, 5.0, Stroke::new(1.0, token::ACCENT));
    }
    let also = if !row.stored.keys().is_empty() {
        " This removes its keys."
    } else if matches!(row.stored, ParamValue::Expr(_) | ParamValue::Split(_)) {
        " This removes its expression."
    } else {
        ""
    };
    let r = r.on_hover_text(format!("Changed. Click to put the default back.{also}"));
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Reset {label}")));
    if r.clicked() {
        asks.extend(row.reset());
    }
}

/// Right-click on a row's label.
fn label_menu(ui: &mut Ui, place: &str, scene: &PropScene<'_>, row: &Row, fields: &mut Fields, asks: &mut Vec<Ask>) {
    expression_menu(ui, place, scene, row, fields, asks);
    crate::teach::menu(ui, scene.comp, row, scene.frame, asks);
    ui.separator();
    if row.knob {
        ui.label("A knob: it sets parameters inside the group.");
        return;
    }
    if ui.add_enabled(row.changed(), egui::Button::new("Reset")).clicked() {
        asks.extend(row.reset());
    }
    if !row.stored.keys().is_empty() && ui.button("Remove the animation").clicked() {
        asks.push(Ask::send(
            json!({"cmd": "param.remove_animation", "node": row.node, "param": row.param, "frame": scene.frame}),
        ));
    }
    if row.spec.ty.is_multi() && row.spec.animatable {
        let split = matches!(row.stored, ParamValue::Split(_));
        if ui.button(if split { "Join the dimensions" } else { "Separate the dimensions" }).clicked() {
            asks.push(Ask::send(
                json!({"cmd": "param.split_dimensions", "node": row.node, "param": row.param, "split": !split}),
            ));
        }
    }
    if let Some(Level::In(g)) = scene.comp.level_of(row.node)
        && ui.button("Add a knob on the group").clicked()
    {
        // The parameter's own name, or with the node's when it's taken.
        let taken = scene.comp.node(g).is_some_and(|g| g.knobs.iter().any(|k| k.name == row.param));
        let node = scene.comp.node(row.node).map(|n| n.name.to_lowercase()).unwrap_or_default();
        let name = if taken { format!("{node}_{}", row.param) } else { row.param.clone() };
        asks.push(Ask::send(json!({"cmd": "group.add_knob", "group": g, "name": name, "label": row.label(),
            "targets": [{"node": row.node, "param": row.param}]})));
    }
}

/// The part of the label's menu about expressions.
fn expression_menu(
    ui: &mut Ui,
    place: &str,
    scene: &PropScene<'_>,
    row: &Row,
    fields: &mut Fields,
    asks: &mut Vec<Ask>,
) {
    if row.spec.ty == ParamType::Shapes {
        return;
    }
    if matches!(row.stored, ParamValue::Expr(_)) {
        let bake = egui::Button::new("Remove the expression");
        let r = ui.add_enabled(row.value.is_some(), bake).on_hover_text("Keeps the value it has at this frame");
        if let (true, Some(v)) = (r.clicked(), &row.value) {
            asks.push(Ask::send(row.set(v, scene.frame)));
        }
    } else if !row.spec.animatable {
        // It has one value for the whole comp, so it takes no expression.
        ui.add_enabled(false, egui::Button::new("Set an expression"))
            .on_disabled_hover_text("This one can't change over time, so it takes no expression.");
    } else if ui.button("Set an expression").clicked() {
        let now = row.value.as_ref().map(written).unwrap_or_default();
        fields.begin(&expr_key(place, row), format!("= {now}"));
    }
    if ui.button("Copy as a link").on_hover_text("Then paste it on another parameter's label").clicked() {
        fields.link = Some(Named { node: row.node, name: row.param.clone(), component: None });
        ui.copy_text(format!("{}.{}", scene.comp.label(row.node), row.param));
    }
    let own = |l: &Named| l.node == row.node && l.name == row.param;
    let Some(mut link) =
        fields.link.clone().filter(|l| row.spec.animatable && !own(l) && scene.comp.node(l.node).is_some())
    else {
        return;
    };
    // One number takes a vector's first.
    let from = scene.comp.value_at(scene.registry, link.node, &link.name, scene.frame).ok();
    let many = from.is_some_and(|v| v.as_list().is_some());
    if many && matches!(row.spec.ty, ParamType::Float | ParamType::Int) {
        link.component = Some("x".into());
    }
    let path = scene.comp.path_to(row.node, &link);
    if ui.button(format!("Link to {path}")).clicked() {
        asks.push(Ask::send(row.set_expr(&path)));
    }
}

/// A value as an expression writes it.
fn written(v: &Plain) -> String {
    match v {
        Plain::Str(s) => format!("\"{s}\""),
        Plain::Bool(b) => u8::from(*b).to_string(),
        Plain::List(_) => {
            let n: Vec<String> = v.numbers().unwrap_or_default().iter().map(|n| show_number(*n, 6)).collect();
            format!("[{}]", n.join(", "))
        }
        v => v.as_f64().map_or(String::new(), |n| show_number(n, 6)),
    }
}

/// The key of a row's expression field.
fn expr_key(place: &str, row: &Row) -> String {
    format!("{place}.{}.{}.=", row.node, row.param)
}

fn words_look(place: &str) -> Look {
    if place == CARD { Look::Card } else { Look::Text }
}

const EXPR_HELP: &str = "= and an expression: Grade1.gain * 2, self.mix, parent.size, frame / 10.\n\
A plain number, or nothing, makes it a value again.";

/// The field of a row that is an expression, or is being given one: the
/// text, and under it what it gives now, or why it gives nothing.
fn expression(
    ui: &mut Ui,
    place: &str,
    scene: &PropScene<'_>,
    row: &Row,
    label: &str,
    fields: &mut Fields,
    asks: &mut Vec<Ask>,
) {
    let key = expr_key(place, row);
    let shown = if let ParamValue::Expr(e) = &row.stored { format!("= {e}") } else { String::new() };
    let name = format!("{label} expression");
    let face = Face { width: ui.available_width(), look: words_look(place) };
    let (out, r) = fields.show(ui, &key, &name, &shown, face, None);
    note_focus(&r, row, fields);
    r.on_hover_text(EXPR_HELP);
    if let Out::Typed(t) = out {
        let t = t.trim();
        let text = t.strip_prefix('=').unwrap_or(t).trim();
        // A number is a value again, and so is an empty field.
        let request = match (text.parse::<f64>(), &row.value) {
            (Ok(n), Some(v)) if v.as_f64().is_some() => {
                let whole = row.spec.ty == ParamType::Int && n.fract() == 0.0;
                Some(row.set(&if whole { Plain::Int(n as i64) } else { Plain::Float(n) }, scene.frame))
            }
            _ if !text.is_empty() => Some(row.set_expr(text)),
            (_, Some(v)) => Some(row.set(v, scene.frame)),
            _ => None,
        };
        match request {
            Some(request) => asks.push(Ask::Typed { field: key.clone(), request }),
            None => fields.refused(&key, "It has no value to keep: give one.".into()),
        }
    }
    if fields.error(&key).is_some() {
        fields.show_error(ui, &key);
    } else if matches!(row.stored, ParamValue::Expr(_)) {
        now_line(ui, row);
    }
}

/// What a row with an expression gives at this frame, or why it fails.
fn now_line(ui: &mut Ui, row: &Row) {
    match (&row.value, &row.error) {
        (Some(v), _) => ui.label(RichText::new(show_plain(v)).monospace().small().color(token::MUTED)),
        (None, e) => ui.label(RichText::new(e.as_deref().unwrap_or("no value")).small().color(token::ERROR)),
    };
}

fn show_plain(v: &Plain) -> String {
    match (v, v.numbers()) {
        (Plain::Str(s), _) => s.clone(),
        (Plain::Bool(b), _) => if *b { "on" } else { "off" }.into(),
        (_, Some(n)) => n.iter().map(|x| show_number(*x, 4)).collect::<Vec<_>>().join("  "),
        _ => String::new(),
    }
}

/// The key diamond: filled on a key, outlined when there are keys, faint
/// when there are none; arrows to the keys either side.
fn diamond(ui: &mut Ui, scene: &PropScene<'_>, row: &Row, label: &str, arrows: bool, asks: &mut Vec<Ask>) {
    let frames = animate::key_frames(scene.comp, row.node, &row.param);
    if key_control(ui, label, label, &frames, scene.frame, arrows, scene.is_target(row), asks) {
        asks.push(Ask::Touched { node: row.node, param: row.param.clone() });
        asks.extend(animate::toggle(scene.comp, scene.registry, row.node, &row.param, scene.frame));
    }
}

/// The diamond and its arrows for keys at `frames`, in order. True when the
/// diamond is clicked. `label` tells it from the others, `what` is the
/// setting's own name, and `target` says it is the one K keys.
#[allow(clippy::too_many_arguments)]
pub(crate) fn key_control(
    ui: &mut Ui,
    label: &str,
    what: &str,
    frames: &[f64],
    frame: f64,
    arrows: bool,
    target: bool,
    asks: &mut Vec<Ask>,
) -> bool {
    let k = scale(ui);
    ui.spacing_mut().item_spacing.x = 0.0;
    let on = frames.iter().any(|f| (f - frame).abs() < SAME_FRAME);
    let prev = frames.iter().rev().find(|f| **f < frame - SAME_FRAME).copied();
    let next = frames.iter().find(|f| **f > frame + SAME_FRAME).copied();
    let arrow = |ui: &mut Ui, to: Option<f64>, dir: f32, name: &str, asks: &mut Vec<Ask>| {
        let (r, resp) = ui.allocate_exact_size(vec2(12.0, 26.0) * k, Sense::click());
        let Some(to) = to else { return };
        let (c, s) = (r.center(), 3.5 * k);
        ui.painter().add(egui::Shape::convex_polygon(
            vec![c + vec2(dir * s, 0.0), c + vec2(-dir * s, -s), c + vec2(-dir * s, s)],
            if resp.hovered() { token::TEXT } else { token::MUTED },
            Stroke::NONE,
        ));
        let says = format!("{name} key of {label}");
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &says));
        let tip = format!("{name} {what} key, at frame {}", show_number(to, 2));
        if resp.on_hover_text(tip).clicked() {
            asks.push(Ask::Frame(to));
        }
    };
    if arrows {
        arrow(ui, prev, -1.0, "Previous", asks);
    }
    // With arrows it is a panel's: 48 in all, whatever keys there are.
    let wide = if arrows { 24.0 } else { 16.0 };
    let (r, resp) = ui.allocate_exact_size(vec2(wide, if arrows { 26.0 } else { 24.0 }) * k, Sense::click());
    let (c, s) = (r.center(), 5.0 * k);
    let pts = vec![c + vec2(0.0, -s), c + vec2(s, 0.0), c + vec2(0.0, s), c + vec2(-s, 0.0)];
    let (fill, line) = match (on, frames.is_empty()) {
        (true, _) => (token::ACCENT, token::ACCENT),
        (false, false) => (Color32::TRANSPARENT, token::ACCENT),
        (false, true) => (Color32::TRANSPARENT, if resp.hovered() { token::TEXT } else { token::UNKEYED }),
    };
    if target && arrows {
        // The one K keys.
        ui.painter().circle_filled(c, 10.0 * k, token::SURFACE_2);
    }
    ui.painter().add(egui::Shape::convex_polygon(pts, fill, Stroke::new(1.25, line)));
    if resp.has_focus() {
        ui.painter().rect_stroke(r.shrink(2.0), 3.0, Stroke::new(1.0, token::ACCENT), egui::StrokeKind::Inside);
    }
    let at = show_number(frame, 2);
    let does = if on { format!("Remove {what} key") } else { format!("Set {what} key") };
    let tip = format!("{does} at frame {at}{}", if target { " (K)" } else { "" });
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, format!("Key {label}")));
    let clicked = resp.on_hover_text(tip).clicked();
    if arrows {
        arrow(ui, next, 1.0, "Next", asks);
    }
    clicked
}

/// How fast a number drags, per point: its range over about 300 points.
pub(crate) fn speed(spec: &ParamSpec) -> f64 {
    match spec.range {
        _ if spec.ty == ParamType::Int => 1.0,
        Some([a, b]) if b > a => 10f64.powf(((b - a) / 300.0).log10().round()),
        _ if spec.unit.as_deref() == Some("px") => 1.0,
        _ => 0.01,
    }
}

// Changing the screen channel alone can leave the untouched green swatch
// on a blue key. Only pair our stock swatches. Never replace a sample,
// animation or expression, or edit a colour a clean plate overrides.
fn enum_change(scene: &PropScene<'_>, row: &Row, option: String) -> Ask {
    let change = row.set(&Plain::Str(option.clone()), scene.frame);
    if row.param == "screen"
        && let Some(node) = scene.comp.node(row.node)
        && node.ty.is("protostar.keyer")
        && !node.inputs.get("clean_plate").is_some_and(Option::is_some)
        && matches!(node.params.get("screen_colour"), None | Some(ParamValue::Const(_)))
        && let Some(c) = value_of(scene, row.node, "screen_colour").0.and_then(|p| p.numbers())
    {
        let green = [0.1, 0.6, 0.15, 1.0];
        let blue = [0.1, 0.15, 0.6, 1.0];
        let target = match option.as_str() {
            "blue" if c == green => Some(blue),
            "green" if c == blue => Some(green),
            _ => None,
        };
        if let Some(target) = target {
            let colour = json!({"cmd":"param.set","node":row.node,"param":"screen_colour","value":target});
            return Ask::Together {
                label: format!("Choose {option} screen"),
                requests: vec![change, colour],
                at: None,
            };
        }
    }
    Ask::send(change)
}

fn screen_note(ui: &mut Ui, scene: &PropScene<'_>, id: Id, node: &protostar_graph::Node) {
    let get = |k| value_of(scene, id, k).0;
    let Some(swatch) = get("screen_colour").and_then(|v| v.numbers()) else { return };
    let mode = get("screen");
    let mode = mode.as_ref().and_then(Plain::as_str).unwrap_or("auto");
    let green = match mode {
        "green" => true,
        "blue" => false,
        _ => swatch[1] > swatch[2],
    };
    let channel = if green { "Green" } else { "Blue" };
    let clean = node.inputs.get("clean_plate").is_some_and(Option::is_some);
    if clean {
        let msg = if mode == "auto" {
            format!("Clean plate · {channel} from swatch. Choose Green or Blue to match your plate.")
        } else {
            format!("Clean plate · {channel} screen")
        };
        ui.add(
            egui::Label::new(RichText::new(msg).small().color(if mode == "auto" { token::WARN } else { token::MUTED }))
                .wrap(),
        );
    } else {
        let weight = |name| get(name).and_then(|v| v.as_f64()).unwrap_or(0.5);
        let (main, other) = if green { (1, 2) } else { (2, 1) };
        if swatch[main] - weight("red_weight") * swatch[0] - weight("other_weight") * swatch[other] <= 1e-6 {
            ui.add(
                egui::Label::new(
                    RichText::new(format!(
                        "{channel} cannot key this sample. Pick the screen again or change Screen type."
                    ))
                    .small()
                    .color(token::WARN),
                )
                .wrap(),
            );
        }
    }
}

fn control(
    ui: &mut Ui,
    place: &str,
    scene: &PropScene<'_>,
    row: &Row,
    label: &str,
    fields: &mut Fields,
    asks: &mut Vec<Ask>,
) {
    let width = ui.available_width();
    let key = format!("{place}.{}.{}", row.node, row.param);
    if matches!(row.stored, ParamValue::Expr(_)) || fields.is_open(&expr_key(place, row)) {
        expression(ui, place, scene, row, label, fields, asks);
        return;
    }
    if let (ParamValue::Split(parts), None) = (&row.stored, &row.value) {
        // A dimension's expression fails: the others still show.
        let of = |p: &ParamValue| p.at(scene.frame).and_then(|v| v.as_f64()).unwrap_or(0.0);
        let n: Vec<f64> = parts.iter().map(of).collect();
        number_fields(ui, place, &key, scene, row, label, &n, fields, asks);
        return;
    }
    let Some(value) = &row.value else {
        now_line(ui, row);
        return;
    };
    match row.spec.ty {
        ParamType::Bool => {
            let mut on = value.as_bool().unwrap_or(false);
            if ui.checkbox(&mut on, "").accessible_name(label).changed() {
                asks.push(Ask::send(row.set(&Plain::Bool(on), scene.frame)));
            }
        }
        // Curves and HueCorrect only transform RGB. The generic alpha-only setting would
        // silently disable the correction. Keep non-default scripted values
        // editable so an artist can recover an existing comp.
        ParamType::Enum
            if row.param == "channels"
                && value.as_str() == Some("colour")
                && scene
                    .comp
                    .node(row.node)
                    .is_some_and(|n| n.ty.is("protostar.curves") || n.ty.is("protostar.hue-correct")) =>
        {
            ui.label(RichText::new("RGB · alpha unchanged").color(token::MUTED));
        }
        ParamType::Enum => {
            let now = value.as_str().unwrap_or_default();
            let mut pick = None;
            if place != CARD {
                let shown = option_label(&row.spec, now);
                let tips = &row.spec.option_tips;
                let r = controls::select(ui, &key, label, shown, width.min(controls::SELECT), |ui| {
                    if !tips.is_empty() {
                        ui.set_min_width(390.0);
                        ui.spacing_mut().item_spacing.y = 0.0;
                    }
                    for (i, o) in row.spec.options.iter().enumerate() {
                        let name = option_label(&row.spec, o);
                        let r = match tips.get(i) {
                            Some(tip) => controls::choice(ui, o == now, name, tip, Some(82.0), token::TEXT),
                            None => ui.selectable_label(o == now, name),
                        };
                        if r.clicked() && o != now {
                            pick = Some(o.clone());
                        }
                    }
                });
                if r.clicked() || r.has_focus() {
                    touch(row, fields);
                }
                if let Some(tip) = row.spec.options.iter().position(|o| o == now).and_then(|i| tips.get(i)) {
                    ui.add(egui::Label::new(RichText::new(tip).small().color(token::MUTED)).wrap());
                    ui.add_space(3.0);
                }
                if let Some(o) = pick {
                    asks.push(enum_change(scene, row, o));
                }
                return;
            }
            egui::ComboBox::from_id_salt(&key)
                .width(width)
                .selected_text(option_label(&row.spec, now))
                .show_ui(ui, |ui| {
                    ui.reset_style();
                    for o in &row.spec.options {
                        if ui.selectable_label(o == now, option_label(&row.spec, o)).clicked() && o != now {
                            pick = Some(o.clone());
                        }
                    }
                })
                .response
                .accessible_name(label);
            if let Some(o) = pick {
                asks.push(enum_change(scene, row, o));
            }
        }
        ParamType::String if row.spec.layers.is_some() && scene.images.is_some() => {
            let (Some(names), Some(look)) = (&row.spec.layers, scene.layer(row)) else { return };
            let now = value.as_str().unwrap_or_default();
            let (mut pick, r) = images::picker(ui, &key, label, names, now, &look, width, place == CARD);
            if r.clicked() || r.has_focus() {
                touch(row, fields);
            }
            if place != CARD {
                pick = pick.or(images::repair(ui, now, &look));
                let there = look.source.is_some() && now != "rgba";
                if names.new && there && ui.small_button(format!("View {now}")).clicked() {
                    asks.push(Ask::ViewLayer { node: row.node, layer: now.to_owned() });
                }
            }
            if let Some(n) = pick {
                asks.push(Ask::send(row.set(&Plain::Str(n), scene.frame)));
            }
        }
        ParamType::String if row.spec.names.is_some() && scene.names.is_some() => {
            let (Some(list), Some(names)) = (row.spec.names, scene.names) else { return };
            let now = value.as_str().unwrap_or_default();
            let node = row.targets.first().map_or(row.node, |t| t.node);
            if let Some(n) = spaces::picker(ui, &key, label, list, now, &names, scene.comp, node, width, place == CARD)
            {
                asks.push(Ask::send(row.set(&Plain::Str(n), scene.frame)));
            }
        }
        ParamType::String
            if row.param == "text" && scene.comp.node(row.node).is_some_and(|n| n.ty.is("protostar.text")) =>
        {
            let face = Face { width, look: words_look(place) };
            let (out, r) = fields.message(ui, &key, label, value.as_str().unwrap_or_default(), face);
            note_focus(&r, row, fields);
            if let Out::Typed(text) = out {
                asks.push(Ask::Typed { field: key.clone(), request: row.set(&Plain::Str(text), scene.frame) });
            }
            fields.show_error(ui, &key);
        }
        ParamType::String | ParamType::Path => {
            let shown = value.as_str().unwrap_or_default();
            let path = row.spec.ty == ParamType::Path;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let w = if path { width - 34.0 * scale(ui) } else { width };
                let (out, r) = fields.show(ui, &key, label, shown, Face { width: w, look: words_look(place) }, None);
                note_focus(&r, row, fields);
                if let Out::Typed(t) = out {
                    let request = row.set(&Plain::Str(t.trim().to_owned()), scene.frame);
                    asks.push(Ask::Typed { field: key.clone(), request });
                }
                if path && ui.button("…").on_hover_text("Choose a file").clicked() {
                    asks.push(Ask::Browse { node: row.node, param: row.param.clone() });
                }
            });
            fields.show_error(ui, &key);
        }
        ParamType::Paint => {
            let n = value.get("strokes").and_then(Plain::as_list).map_or(0, <[Plain]>::len);
            ui.label(format!("{n} strokes"));
        }
        ParamType::Tracks => {
            let n = value.get("points").and_then(Plain::as_list).map_or(0, <[Plain]>::len);
            ui.label(format!("{n} tracks"));
        }
        ParamType::Curve | ParamType::HueCurve => {
            let n = value.as_list().map_or(0, <[Plain]>::len);
            ui.label(RichText::new(format!("{n} points")).color(token::MUTED));
        }
        ParamType::Shapes => {
            let n = value.as_list().map_or(0, <[Plain]>::len);
            ui.label(
                RichText::new(format!("{n} shape{}", if n == 1 { "" } else { "s" })).monospace().color(token::MUTED),
            );
        }
        ParamType::Float | ParamType::Int | ParamType::Vec2 | ParamType::Vec3 | ParamType::Vec4 | ParamType::Colour => {
            if let Some(n) = value.numbers() {
                if row.spec.ty == ParamType::Colour && place == CARD {
                    // A card shows the colour; its numbers are in Properties.
                    swatch(ui, place, scene, row, vec2(width, 22.0 * scale(ui)), asks);
                    return;
                }
                number_fields(ui, place, &key, scene, row, label, &n, fields, asks);
            }
        }
    }
}

fn note_focus(r: &egui::Response, row: &Row, fields: &mut Fields) {
    if r.has_focus() {
        touch(row, fields);
    }
}

/// A number, or a vector's or colour's numbers side by side: typed, dragged
/// or stepped; one number with a range has a slider too.
#[allow(clippy::too_many_arguments)]
fn number_fields(
    ui: &mut Ui,
    place: &str,
    key: &str,
    scene: &PropScene<'_>,
    row: &Row,
    label: &str,
    n: &[f64],
    fields: &mut Fields,
    asks: &mut Vec<Ask>,
) {
    let width = ui.available_width();
    let what = format!("Set {}.{}", scene.comp.label(row.node), row.param);
    let whole = row.spec.ty == ParamType::Int;
    let many = n.len() > 1;
    let put = |i: usize, v: f64| -> Json {
        let plain = if many {
            let mut n = n.to_vec();
            n[i] = v;
            Plain::floats(n)
        } else if whole {
            Plain::Int(v.round() as i64)
        } else {
            Plain::Float(v)
        };
        row.set(&plain, scene.frame)
    };

    // Dragging and stepping stop at the hard limits; typing past them is
    // refused, and says why.
    let clamp = |v: f64| v.clamp(row.spec.min.unwrap_or(f64::MIN), row.spec.max.unwrap_or(f64::MAX));
    let speed = speed(&row.spec);
    let mut refused = Vec::new();
    let panel = place != CARD;
    let offset = place == PANEL && footage::timing::is_offset(scene, row);
    let count = n.len();
    let places = match count {
        1 => 4,
        2 | 3 => 3,
        _ => 2,
    };
    let is_colour = row.spec.ty == ParamType::Colour;
    let rgb = count == 3 && scene.comp.node(row.node).is_some_and(|n| n.ty.is("protostar.grain"));
    let axes = if rgb { ParamType::Colour } else { row.spec.ty };
    let (per, w) = match (panel, many) {
        (false, true) => (count, (width - 2.0 * (count as f32 - 1.0)) / count as f32),
        (false, false) if row.spec.range.is_some() && width > 110.0 * scale(ui) => (1, width * 0.42),
        (false, false) => (1, width),
        // Under a wheel: side by side, however narrow.
        (true, _) if place == TIGHT => (count, (width - 2.0 * (count as f32 - 1.0)) / count as f32),
        (true, _) if rgb && width >= 3. * 60. + 2. * controls::BETWEEN => {
            (3, ((width - 2. * controls::BETWEEN) / 3.).min(controls::NUMBER))
        }
        (true, _) => controls::per_line(width, count),
    };
    let gap = match (panel, many) {
        (true, false) => 0.0,
        (true, true) if place != TIGHT => controls::BETWEEN,
        _ => 2.0,
    };
    let mut under = false;
    for (line, part) in n.chunks(per).enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (at, v) in part.iter().enumerate() {
                let i = line * per + at;
                let name = if many { format!("{label} {}", component(axes, i)) } else { label.to_owned() };
                let k = format!("{key}.{i}");
                let number = Number { value: *v, speed, whole };
                let expr = row.part_expr(i);
                let (shown, number) = match expr {
                    Some(e) => (format!("= {e}"), None),
                    None => (show_number(*v, places), Some(number)),
                };
                let letters = if panel { crate::fields::letters(w, many) } else { 12 };
                let cut = panel && number.is_some() && shown.chars().count() > letters;
                let shown = if cut { fit_number(*v, shown, letters) } else { shown };
                let look = match panel {
                    false => Look::Card,
                    true => Look::Number(many.then(|| component(axes, i))),
                };
                let (out, r) = fields.show(ui, &k, &name, &shown, Face { width: w, look }, number);
                if offset && width >= w + 14.0 {
                    ui.add_space(3.0);
                    ui.label(RichText::new("f").font(theme::mono()).color(token::MUTED));
                }
                note_focus(&r, row, fields);
                if let Some(e) = expr {
                    r.on_hover_text(format!("= {e}\n{}", show_number(*v, 6)));
                } else if cut {
                    r.on_hover_text(v.to_string());
                }
                match out {
                    Out::Quiet => {}
                    Out::Typed(t) if t.trim().is_empty() && expr.is_some() => {
                        // The value it has stays, as a number.
                        match row.value.as_ref().and_then(|_| row.without_part(i, *v)) {
                            Some(request) => asks.push(Ask::Typed { field: k.clone(), request }),
                            None => fields.refused(&k, "It has no value to keep: give one.".into()),
                        }
                    }
                    Out::Typed(t) if t.trim().starts_with('=') => {
                        let text = t.trim().trim_start_matches('=').trim();
                        let request = if many { row.set_part_expr(i, text) } else { Ok(row.set_expr(text)) };
                        match request {
                            Ok(request) => asks.push(Ask::Typed { field: k.clone(), request }),
                            Err(why) => fields.refused(&k, why),
                        }
                    }
                    Out::Typed(t) => match t.trim().parse::<f64>() {
                        Ok(v) if v.is_finite() && (!whole || v.fract() == 0.0) => {
                            asks.push(Ask::Typed {
                                field: k.clone(),
                                request: row
                                    .part_expr(i)
                                    .and_then(|_| row.without_part(i, v))
                                    .unwrap_or_else(|| put(i, v)),
                            });
                        }
                        _ => fields
                            .refused(&k, if whole { "Takes a whole number." } else { "Takes a number." }.to_owned()),
                    },
                    Out::Dragged(v) => asks.push(Ask::Drag { what: what.clone(), request: put(i, clamp(v)) }),
                    Out::Stepped(v) => asks.push(Ask::Step { what: what.clone(), request: put(i, clamp(v)) }),
                }
                if fields.error(&k).is_some() {
                    refused.push(k);
                }
            }
            if line == 0 && is_colour && panel && place != TIGHT {
                // The swatch ends the first line, or has its own.
                let room = ui.available_width().min(40.0);
                under = room < 20.0;
                if !under {
                    swatch(ui, place, scene, row, vec2(room, controls::FACE), asks);
                }
            }
            if many {
                return;
            }
            if panel {
                let Some(range) = row.spec.range.filter(|[a, b]| b > a && (b - a).is_finite()) else { return };
                let Some(length) = controls::rail_width(width) else { return };
                let (range, length) =
                    if offset { (footage::timing::rail_range(scene, range), length - 14.0) } else { (range, length) };
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(controls::GAP);
                let (to, r) = controls::rail(ui, &format!("{label} slider"), n[0], range, length, whole, true);
                note_focus(&r, row, fields);
                if let Some(v) = to {
                    // The ends are exactly the range's.
                    let v = if range.contains(&v) { v } else { round3(v, range[1] - range[0]) };
                    let v = clamp(if whole { v.round() } else { v });
                    if v != n[0] {
                        let (what, request) = (what.clone(), put(0, v));
                        asks.push(if ui.input(|i| i.pointer.any_down()) {
                            Ask::Drag { what, request }
                        } else {
                            Ask::Step { what, request }
                        });
                    }
                }
                let says =
                    format!("{} · {} to {}", show_number(n[0], 6), show_number(range[0], 4), show_number(range[1], 4));
                r.on_hover_text(says);
                return;
            }
            if let Some([a, b]) = row.spec.range.filter(|_| width > 110.0 * scale(ui)) {
                let mut v = n[0];
                ui.spacing_mut().slider_width = (ui.available_width() - 2.0).max(20.0);
                let mut s = egui::Slider::new(&mut v, a..=b).show_value(false).clamping(egui::SliderClamping::Never);
                if whole {
                    s = s.integer();
                }
                let r = ui.add(s).accessible_name(format!("{label} slider"));
                if r.changed() && v != n[0] {
                    let request = put(0, clamp(round3(v, b - a)));
                    asks.push(if ui.input(|i| i.pointer.any_down()) {
                        Ask::Drag { what: what.clone(), request }
                    } else {
                        Ask::Step { what: what.clone(), request }
                    });
                }
            }
        });
    }
    if under {
        swatch(ui, place, scene, row, vec2(width.min(controls::NUMBER), 12.0), asks);
    }
    for k in refused {
        fields.show_error(ui, &k);
    }
    if row.value.is_none() {
        now_line(ui, row);
    }
}

/// A slider's value to a thousandth of its range, so it reads as a number
/// someone would type.
pub(crate) fn round3(v: f64, range: f64) -> f64 {
    let k = 10f64.powi((3.0 - range.abs().max(1e-9).log10()).ceil().clamp(0.0, 9.0) as i32);
    (v * k).round() / k
}

/// The letter of a value's component.
fn component(ty: ParamType, i: usize) -> &'static str {
    let names = if ty == ParamType::Colour { ["R", "G", "B", "A"] } else { ["X", "Y", "Z", "W"] };
    names.get(i).copied().unwrap_or("")
}

/// The Properties tab's own state.
#[derive(Clone, Debug, Default)]
pub struct Properties {
    /// An explicit, frame-specific snapshot of output alpha.
    pub coverage: Option<(Id, u64, f64, [u64; 32])>,
    pub filter: String,
    /// The manifest section shown: `None` is the first, unnamed one.
    pub section: Option<String>,
    /// The node it stays on whatever is selected.
    pub pinned: Option<Id>,
    /// The shared settings are open where they fold.
    pub shared: bool,
    /// Whether what a setting does is told, once that was chosen: it is
    /// until then, where there is room.
    pub explained: Option<bool>,
    /// The groups of settings opened or folded by hand, by node and name,
    /// and whether something in them was wrong then.
    pub groups: BTreeMap<(Id, String), (bool, bool)>,
    /// The animation curve is folded away.
    pub no_curve: bool,
    /// Where the rows were drawn, last frame.
    pub rect: Option<egui::Rect>,
}

/// From this width a node's rows go in two columns.
const TWO_COLUMNS: f32 = 720.0;

/// A small picture to click in the panel's header.
fn icon_button(
    ui: &mut Ui,
    name: &str,
    tip: &str,
    enabled: bool,
    draw: impl FnOnce(&egui::Painter, egui::Rect, Color32),
) -> bool {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (r, resp) = ui.allocate_exact_size(vec2(28.0, 26.0), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, name));
    let hot = enabled && (resp.hovered() || resp.has_focus());
    if hot {
        ui.painter().rect_filled(r, 6.0, token::SURFACE_2);
    }
    let ink = match (enabled, hot) {
        (false, _) => token::LINE,
        (true, true) => token::TEXT,
        (true, false) => token::MUTED,
    };
    draw(ui.painter(), egui::Rect::from_center_size(r.center(), vec2(15.0, 15.0)), ink);
    resp.on_hover_text(tip).clicked()
}

impl Properties {
    /// The full panel for `id`.
    pub fn ui(&mut self, ui: &mut Ui, scene: &PropScene<'_>, id: Id, fields: &mut Fields, asks: &mut Vec<Ask>) {
        let Some(node) = scene.comp.node(id) else { return };
        let manifest = scene.registry.get(&node.ty);
        let ty = manifest.map_or_else(|| node.ty.id.clone(), |m| m.label.clone());
        let mut rows = rows(scene, id);
        let write = node.ty.is("protostar.write");
        let paint = node.ty.is("protostar.clone-paint");
        let lens = node.ty.is("protostar.lens-distortion") || node.ty.is("protostar.st-map");
        if node.ty.is("protostar.read")
            && node.params.get("raw_data").and_then(|v| v.at(0.)).is_some_and(|v| v.as_bool() == Some(true))
        {
            rows.retain(|r| r.param != "colour_space");
        }
        let tracker = node.ty.is("protostar.tracker-2d") || node.ty.is("protostar.planar-tracker");
        if write {
            write::prepare(scene.comp, node, &mut rows);
        }
        let key = format!("name.{id}");
        let mut filter_here = false;
        // Keep the one-control TimeOffset header compact. A filter already
        // in use stays visible when changing the inspected node.
        let compact_filter =
            (node.ty.is("protostar.time-offset") || node.ty.is("protostar.grain") || node.ty.is("protostar.defocus"))
                && ui.available_width() >= 265.0;
        let search_id = ui.scope_id().with(("offset search", id));
        let mut search = !self.filter.is_empty() || ui.data(|d| d.get_temp::<bool>(search_id).unwrap_or_default());
        let mut focus_filter = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let kind = crate::icons::Kind::of(&node.ty.id, manifest.map_or("", |m| m.category.as_str()));
            // In a very narrow pane the name has the room, not its picture.
            let narrow = ui.available_width() < 230.0;
            if !narrow {
                let (chip, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                ui.painter().rect_filled(chip, 7.0, kind.colour().gamma_multiply(0.18));
                kind.draw(ui.painter(), egui::Rect::from_center_size(chip.center(), vec2(16.0, 16.0)), kind.colour());
            }
            // On, the pin and the reset at the end; its kind where it fits.
            let kind_w = ui.painter().layout_no_wrap(ty.clone(), theme::body(), token::MUTED).size().x + 12.0;
            let room = ui.available_width() - 52.0 - 2.0 * 34.0 - kind_w - if compact_filter { 32.0 } else { 0.0 };
            let most = if room < 96.0 { room + kind_w } else { room.min(260.0) };
            // It reads as a title: as wide as the name, and a field to type in.
            let name = ui.painter().layout_no_wrap(node.name.clone(), theme::bold(14.0), token::TEXT).size().x + 10.0;
            let w = if fields.is_open(&key) { name.max(180.0) } else { name }.min(most).max(60.0);
            let (out, r) = fields.show(ui, &key, "Name", &node.name, Face { width: w, look: Look::Title }, None);
            r.on_hover_text("Click to rename it");
            if let Out::Typed(t) = out {
                let request = json!({"cmd": "node.rename", "node": id, "name": t.trim()});
                asks.push(Ask::Typed { field: key.clone(), request });
            }
            if room >= 96.0 {
                ui.label(RichText::new(&ty).color(token::MUTED));
            }
            // In a wide pane the filter goes here, for a row more of settings.
            filter_here = !write
                && !paint
                && !tracker
                && !lens
                && !compact_filter
                && !rows.is_empty()
                && ui.available_width() > 420.0;
            if filter_here {
                ui.add_space(12.0);
                filter_field(ui, &mut self.filter, 180.0);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                // Files aren't settings to put back.
                let back: Vec<Json> = rows
                    .iter()
                    .filter(|r| r.changed() && r.spec.ty != ParamType::Path)
                    .filter_map(Row::to_default)
                    .collect();
                let tip = "Put every setting's default back, as one undo step. A file it reads or writes stays.";
                let draw = |p: &egui::Painter, r, c| crate::icons::reset(p, r, c);
                if icon_button(ui, "Reset the node", tip, !back.is_empty(), draw) {
                    asks.push(Ask::Together { label: format!("Reset {}", node.name), requests: back, at: None });
                }
                let held = self.pinned == Some(id);
                let (name, tip) = if held {
                    ("Unpin Properties", "Pinned: these settings stay here whatever you select. Click to let go.")
                } else {
                    ("Pin Properties", "Keep these settings here while you select other nodes")
                };
                let draw =
                    |p: &egui::Painter, r, c| crate::icons::pin(p, r, if held { token::ACCENT } else { c }, held);
                if icon_button(ui, name, tip, true, draw) {
                    asks.push(Ask::Pin((!held).then_some(id)));
                }
                let mut on = !node.disabled;
                let r = ui.checkbox(&mut on, if narrow { "" } else { "On" });
                if r.on_hover_text("On. Off passes the first input through (D)").accessible_name("On").changed() {
                    asks.push(Ask::send(json!({"cmd": "node.set_disabled", "nodes": [id], "disabled": !on})));
                }
                if compact_filter {
                    let draw = |p: &egui::Painter, rect: egui::Rect, c| {
                        let ink = if search { token::STAGED } else { c };
                        let center = rect.center() - vec2(2., 2.);
                        let stroke = Stroke::new(1.4, ink);
                        p.circle_stroke(center, 4.5, stroke);
                        p.line_segment([center + vec2(3., 3.), center + vec2(8., 8.)], stroke);
                    };
                    if icon_button(ui, "Toggle parameter search", "Filter parameters", true, draw) {
                        search = !search;
                        focus_filter = search;
                        if !search {
                            self.filter.clear();
                        }
                        ui.data_mut(|d| d.insert_temp(search_id, search));
                    }
                    filter_here = !search;
                }
            });
        });
        fields.show_error(ui, &key);
        if self.pinned == Some(id) {
            ui.label(RichText::new("Pinned: it stays here whatever you select.").small().color(token::ACCENT));
        }
        if node.is_group() {
            group(ui, scene, id, asks);
        }
        if lens {
            self.rect = Some(ui.available_rect_before_wrap());
            fields.hovered = None;
            crate::lens::panel(ui, scene, id, node, &rows, fields, asks);
            return;
        }
        if paint {
            self.rect = Some(ui.available_rect_before_wrap());
            fields.hovered = None;
            crate::paint::panel(ui, scene, id, node, &rows, fields, asks);
            return;
        }
        if tracker {
            self.rect = Some(ui.available_rect_before_wrap());
            fields.hovered = None;
            crate::tracker::panel(ui, scene, id, node, &rows, fields, asks);
            return;
        }
        if write {
            self.rect = Some(ui.available_rect_before_wrap());
            fields.hovered = None;
            write::panel(ui, scene, id, node, &rows, fields, asks);
            return;
        }
        ui.separator();

        if node.ty.is("protostar.defocus") && self.filter.is_empty() {
            crate::aperture::panel(ui, id, &mut rows, asks);
        }
        if node.ty.is("protostar.grain")
            && self.filter.is_empty()
            && let Some(grain) = scene.grain
        {
            // Keep the proposal and Apply reachable in shallow split panes.
            egui::ScrollArea::vertical()
                .id_salt(("grain sampler", id))
                .auto_shrink([false, true])
                .max_height((ui.available_height() - 76.).max(86.))
                .show(ui, |ui| grain.panel(ui, id, node, asks));
        }
        if node.ty.is("protostar.keyer") {
            let plate = crate::images::connected(scene.comp, id, "in").is_some();
            let clean = node.inputs.get("clean_plate").is_some_and(Option::is_some);
            if !clean
                && ui
                    .add_enabled(plate, egui::Button::new("Sample screen"))
                    .on_hover_text(
                        "Click the green or blue screen on the upstream plate in the viewer. Escape cancels.",
                    )
                    .clicked()
            {
                asks.push(Ask::SampleSource(id));
            }
            screen_note(ui, scene, id, node);
        }
        if node.ty.is("protostar.matte-grade") {
            if ui
                .small_button("Measure coverage")
                .on_hover_text(
                    "Count output alpha across this frame. Log scale, clear on the left and solid on the right.",
                )
                .clicked()
            {
                asks.push(Ask::MeasureCoverage(id));
            }
            if let Some((at, _, frame, bins)) = &self.coverage
                && *at == id
                && *frame == scene.frame
            {
                let peak = (*bins.iter().max().unwrap_or(&0) as f32).ln_1p().max(0.01);
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::hover());
                ui.painter().rect_filled(rect, 3.0, token::SURFACE_2);
                let w = rect.width() / 32.0;
                for (i, n) in bins.iter().enumerate() {
                    let h = (*n as f32).ln_1p() / peak * rect.height();
                    let left = rect.left() + i as f32 * w;
                    ui.painter().rect_filled(
                        egui::Rect::from_min_size(egui::pos2(left, rect.bottom() - h), vec2((w - 1.0).max(1.0), h)),
                        0.0,
                        token::ACCENT,
                    );
                }
                if let Some(pos) = response.hover_pos() {
                    let i = (((pos.x - rect.left()) / w) as usize).min(31);
                    response.on_hover_text(format!(
                        "Alpha {:.3}–{:.3} · {} pixels",
                        i as f32 / 32.0,
                        (i + 1) as f32 / 32.0,
                        bins[i]
                    ));
                }
            }
        }
        if node.ty.is("protostar.text") && self.filter.is_empty() {
            let driven = |name| node.params.get(name).is_some_and(protostar_graph::ParamValue::has_expr);
            let tip = if node.disabled {
                "Enable Text to place it in the Viewer."
            } else if driven("position") {
                "An expression controls Position. Edit the expression to move the title."
            } else if driven("size") {
                "Drag the title to move it. An expression controls Size."
            } else {
                "Drag the title to move  ·  Shift locks an axis  ·  Drag a corner to resize"
            };
            ui.label(RichText::new(tip).small().color(token::MUTED)).on_hover_text(
                "View the composite or select Text and press 1 to see the title on its own. Pause playback to edit.",
            );
        }
        if node.ty.is("protostar.text")
            && node
                .params
                .get("font_file")
                .and_then(|v| v.at(0.0))
                .is_some_and(|v| v.as_str().is_some_and(|p| !p.is_empty()))
            && ui
                .small_button("Use bundled font")
                .on_hover_text("Clear the custom font file and use the selected built-in typeface.")
                .clicked()
        {
            asks.push(Ask::send(json!({"cmd":"param.set","node":id,"param":"font_file","value":""})));
        }
        if node.ty.is(crate::roto_panel::INVERT_ALPHA) {
            crate::roto_panel::inverter(ui, scene, id, asks);
            return;
        }
        if rows.is_empty() {
            ui.label(RichText::new("This node has no parameters.").color(token::MUTED));
            return;
        }
        let mut sections: Vec<Option<String>> = Vec::new();
        for r in &rows {
            if !sections.contains(&r.spec.section) {
                sections.push(r.spec.section.clone());
            }
        }
        if !sections.contains(&self.section) {
            self.section.clone_from(&sections[0]);
        }
        let wheels = self.filter.trim().is_empty() && crate::balance::fits(&rows);
        let tabs = sections.len() > 1 && self.filter.is_empty() && !wheels;
        let head = |ui: &mut Ui| {
            if tabs {
                for s in &sections {
                    if ui.selectable_label(self.section == *s, s.as_deref().unwrap_or("Main")).clicked() {
                        self.section.clone_from(s);
                    }
                }
            }
            if !filter_here {
                // Beside the sections, or under them.
                if ui.available_size_before_wrap().x < 100.0 {
                    ui.end_row();
                }
                let w = ui.available_size_before_wrap().x;
                let response = filter_field(ui, &mut self.filter, w);
                if focus_filter {
                    response.request_focus();
                } else if compact_filter && response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    self.filter.clear();
                    ui.data_mut(|d| d.insert_temp(search_id, false));
                }
            }
        };
        if tabs || !filter_here {
            ui.horizontal_wrapped(head);
        }
        let find = self.filter.trim().to_lowercase();
        let shows = |r: &Row| {
            if find.is_empty() {
                return r.spec.section == self.section;
            }
            r.matches(scene, &find)
        };
        fields.hovered = None;
        self.rect = Some(ui.available_rect_before_wrap());
        if wheels {
            crate::balance::ui(ui, scene, &rows, &mut self.shared, fields, asks);
            return;
        }
        // The settings used most above the rest, after a group's knobs.
        let of_shared = |r: &Row| find.is_empty() && is_shared(manifest.map(|m| &**m), r);
        let shared: Vec<&Row> = rows.iter().filter(|r| of_shared(r)).collect();
        // Those of a named group fold together; a search finds them all.
        let folds = |r: &Row| find.is_empty() && r.spec.group.is_some();
        let mut grouped: Vec<(&str, Vec<&Row>)> = Vec::new();
        for r in rows.iter().filter(|r| shows(r) && folds(r)) {
            let name = r.spec.group.as_deref().unwrap_or_default();
            match grouped.iter_mut().find(|(n, _)| *n == name) {
                Some((_, of)) => of.push(r),
                None => grouped.push((name, vec![r])),
            }
        }
        let mut shown: Vec<&Row> = rows.iter().filter(|r| shows(r) && !of_shared(r) && !folds(r)).collect();
        let hue = node.ty.is("protostar.hue-correct");
        let curve_rows: Vec<_> = shown
            .iter()
            .copied()
            .filter(|r| {
                (node.ty.is("protostar.curves") && r.spec.ty == ParamType::Curve)
                    || (hue && r.spec.ty == ParamType::HueCurve)
            })
            .collect();
        if !curve_rows.is_empty() {
            shown.retain(|r| !matches!(r.spec.ty, ParamType::Curve | ParamType::HueCurve));
        }
        let common = |r: &Row| manifest.is_some_and(|m| m.quick.contains(&r.param));
        shown.sort_by_key(|r| (!r.knob, !common(r)));
        let (shared_open, opened) = (&mut self.shared, &mut self.groups);
        let mut group_rows = |ui: &mut Ui, fields: &mut Fields, asks: &mut Vec<Ask>| {
            for (name, of) in &grouped {
                if group_fold(ui, scene, id, name, of, opened, fields) {
                    for r in of {
                        row(ui, PANEL, scene, r, fields, asks);
                    }
                    if let Some(m) = manifest.filter(|_| of.iter().any(|r| r.spec.layers.is_some())) {
                        about_layers(ui, m, asks);
                    }
                }
            }
        };
        let draw = |ui: &mut Ui, rows: &[&Row], fields: &mut Fields, asks: &mut Vec<Ask>| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut after_knobs = false;
            for r in rows {
                if after_knobs && !r.knob {
                    ui.separator();
                }
                after_knobs = r.knob;
                row(ui, PANEL, scene, r, fields, asks);
                if r.param == "path" && node.ty.is("protostar.read") {
                    footage::placement(ui, id, node, asks);
                    if let Some(f) = scene.footage {
                        footage::note(ui, scene.comp, id, f, scene.frame, asks);
                    }
                }
                if footage::timing::is_offset(scene, r) {
                    footage::timing::panel(ui, scene, node, r, fields, asks);
                }
            }
        };
        let wide = ui.available_width() >= TWO_COLUMNS;
        let panel_height = ui.available_height();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let down = Layout::top_down(Align::Min);
            if let Some(m) = manifest.filter(|m| find.is_empty() && !m.roles.is_empty()) {
                inputs(ui, scene, id, m, asks);
            }
            if !curve_rows.is_empty() {
                let editor = |ui: &mut Ui, fields: &mut Fields, asks: &mut Vec<Ask>| {
                    if hue {
                        let connected = crate::images::connected(scene.comp, id, "in").is_some();
                        crate::hue_panel::show(ui, &curve_rows, scene.frame, panel_height, connected, fields, asks);
                    } else {
                        crate::rgb_curves::show(ui, &rows, &curve_rows, scene.frame, panel_height, fields, asks);
                    }
                };
                if wide {
                    ui.columns(2, |c| {
                        c[0].with_layout(down, |ui| editor(ui, fields, asks));
                        c[1].with_layout(down, |ui| {
                            draw(ui, &shown, fields, asks);
                            if !shared.is_empty() {
                                group_title(ui, SHARED);
                                draw(ui, &shared, fields, asks);
                            }
                        });
                    });
                    return;
                }
                editor(ui, fields, asks);
                ui.separator();
            }
            if wide && !grouped.is_empty() {
                ui.columns(2, |c| {
                    c[0].with_layout(down, |ui| draw(ui, &shown, fields, asks));
                    c[1].with_layout(down, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        group_rows(ui, fields, asks);
                    });
                });
            } else if wide && !shared.is_empty() && shown.len() + shared.len() > 4 {
                // What the node does at the left, what it does it to at the
                // right.
                ui.columns(2, |c| {
                    c[0].with_layout(down, |ui| draw(ui, &shown, fields, asks));
                    c[1].with_layout(down, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        group_title(ui, SHARED);
                        draw(ui, &shared, fields, asks);
                    });
                });
            } else if wide && shown.len() > 4 {
                let half = shown.len().div_ceil(2);
                ui.columns(2, |c| {
                    c[0].with_layout(down, |ui| draw(ui, &shown[..half], fields, asks));
                    c[1].with_layout(down, |ui| draw(ui, &shown[half..], fields, asks));
                });
            } else {
                draw(ui, &shown, fields, asks);
                group_rows(ui, fields, asks);
                if shared_fold(ui, scene, id, &shared, shared_open, fields) {
                    for r in &shared {
                        row(ui, PANEL, scene, r, fields, asks);
                    }
                }
            }
        });
    }
}

/// The nodes at a node's inputs, for one whose manifest says what each is
/// for, such as Merge's foreground and background. A click selects one.
fn inputs(ui: &mut Ui, scene: &PropScene<'_>, id: Id, m: &Manifest, asks: &mut Vec<Ask>) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut of: Vec<&(String, String)> = m.roles.iter().collect();
    of.sort();
    for (input, role) in of {
        let (cell, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
        let label = controls::shape(cell.width()).label;
        let y = cell.center().y;
        let x = cell.min.x + controls::RESET;
        let letter = images::input_label(input);
        let p = ui.painter();
        let left = egui::Align2::LEFT_CENTER;
        let end = p.text(egui::pos2(x, y), left, &letter, theme::bold(12.5), token::TEXT).max.x;
        // In a narrow panel the name has the room, and the tip the role.
        let narrow = cell.width() < label + 130.0;
        let label = if narrow { 20.0 } else { label };
        if !narrow {
            controls::label_at(p, egui::pos2(end + 6.0, y), left, role, 12.0, token::MUTED, x + label - end - 12.0);
        }
        let at = egui::Rect::from_min_max(egui::pos2(x + label, cell.min.y), cell.max);
        let found = images::connected(scene.comp, id, input);
        let Some((s, n)) = found.and_then(|s| Some((s.port.0, scene.comp.node(s.port.0)?))) else {
            let to = at.left_center() + vec2(2.0, 0.0);
            controls::label_at(p, to, left, "Not connected", 12.0, token::MUTED, at.width());
            continue;
        };
        let r = ui.interact(at, ui.scope_id().with(("input", id, input)), Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{letter} is {}", n.name)));
        let category = scene.registry.get(&n.ty).map_or("", |m| m.category.as_str());
        let kind = crate::icons::Kind::of(&n.ty.id, category);
        let p = ui.painter();
        kind.draw(p, egui::Rect::from_center_size(egui::pos2(at.min.x + 8.0, y), vec2(13.0, 13.0)), kind.colour());
        let ink = if r.hovered() || r.has_focus() { token::ACCENT } else { token::TEXT };
        let to = egui::pos2(at.min.x + 20.0, y);
        controls::label_at(p, to, left, &n.name, 12.5, ink, at.max.x - to.x);
        let tip = format!("{} is connected to {letter}, the {}. Click to select it.", n.name, role.to_lowercase());
        if r.on_hover_text(tip).clicked() {
            asks.push(Ask::Select(vec![s]));
        }
    }
    ui.add_space(4.0);
}

/// The heading a named group of settings folds under. Open when a setting
/// in it isn't as it comes, until that is chosen otherwise; one with
/// something wrong in it opens by itself.
fn group_fold(
    ui: &mut Ui,
    scene: &PropScene<'_>,
    id: Id,
    name: &str,
    rows: &[&Row],
    opened: &mut BTreeMap<(Id, String), (bool, bool)>,
    fields: &Fields,
) -> bool {
    let looks: Vec<Option<images::Look>> = rows.iter().map(|r| scene.layer(r)).collect();
    let wrong = looks.iter().flatten().any(|l| l.missing) || rows.iter().any(|r| r.value.is_none());
    let changed = rows.iter().any(|r| r.changed());
    let key = (id, name.to_owned());
    let chosen = opened.get(&key).filter(|(_, was)| *was == wrong).map(|(open, _)| *open);
    let mut open = chosen.unwrap_or(wrong || changed);
    let told: Vec<(String, String, bool)> = rows
        .iter()
        .zip(&looks)
        .filter_map(|(r, l)| {
            let missing = l.as_ref().is_some_and(|l| l.missing);
            let now = r.value.as_ref()?.as_str()?;
            let now = if missing { format!("{now} (missing)") } else { now.to_owned() };
            Some((r.label(), now, r.spec.layers.as_ref()?.new))
        })
        .collect();
    ui.add_space(4.0);
    let x = ui.available_rect_before_wrap().x_range();
    ui.painter().hline(x, ui.cursor().min.y, Stroke::new(1.0, token::LINE));
    ui.add_space(2.0);
    let was = open;
    let r = controls::fold(ui, name, &mut open, &images::routing(&told), wrong || changed);
    r.on_hover_text("Which image layers it reads, and where the result goes. Keep rgba for the main picture.");
    if open != was {
        opened.insert(key, (open, wrong));
    }
    let held = |r: &&Row| fields.is_open(&format!("{PANEL}.{}.{}", r.node, r.param));
    open || rows.iter().any(held)
}

/// Under image-layer settings: which to use, and the node's guide.
fn about_layers(ui: &mut Ui, m: &Manifest, asks: &mut Vec<Ask>) {
    ui.add_space(4.0);
    ui.horizontal_top(|ui| {
        ui.add_space(controls::RESET);
        ui.vertical(|ui| {
            let text = "Keep rgba for the main picture. Use another for one light or pass of a multilayer EXR.";
            ui.add(egui::Label::new(RichText::new(text).small().color(token::MUTED)).wrap());
            ui.add_space(3.0);
            let more = ui.small_button(RichText::new("More about image layers").small());
            if more.on_hover_text("This node's guide, in the Lessons column").clicked() {
                asks.push(Ask::Guide(m.id.clone()));
            }
        });
    });
}

/// What the settings every effect shares are called together.
pub(crate) const SHARED: &str = "Channels & mask";

/// Whether `r` is one of the settings every effect shares (r52 ADR 0018).
pub(crate) fn is_shared(m: Option<&Manifest>, r: &Row) -> bool {
    !r.knob && m.is_some_and(|m| m.shared) && SHARED_PARAMS.contains(&r.param.as_str())
}

/// A group's name over its rows.
pub(crate) fn group_title(ui: &mut Ui, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), controls::ROW), Sense::hover());
    let at = rect.left_center() + vec2(controls::RESET, 0.0);
    let width = rect.width() - controls::RESET;
    let g = controls::elide(ui.painter(), text, theme::bold(12.0), token::MUTED, width);
    ui.painter().galley(at - vec2(0.0, g.size().y / 2.0), g, token::MUTED);
}

/// The heading the shared settings fold under, telling what they are set to
/// while they are closed. Whether they are open: a refused value in one
/// keeps them so.
pub(crate) fn shared_fold(
    ui: &mut Ui,
    scene: &PropScene<'_>,
    id: Id,
    rows: &[&Row],
    open: &mut bool,
    fields: &Fields,
) -> bool {
    if rows.is_empty() {
        return false;
    }
    let (told, marked) = told(scene, id, rows);
    ui.add_space(4.0);
    let x = ui.available_rect_before_wrap().x_range();
    ui.painter().hline(x, ui.cursor().min.y, Stroke::new(1.0, token::LINE));
    ui.add_space(2.0);
    controls::fold(ui, SHARED, open, &told, marked).on_hover_text("The layer and channels it changes, and where");
    let held = |r: &&Row| {
        if scene.layer(r).is_some_and(|l| l.missing) {
            return true;
        }
        let key = format!("{PANEL}.{}.{}", r.node, r.param);
        fields.is_open(&key) || fields.is_open(&format!("{key}.0")) || fields.is_open(&format!("{key}.="))
    };
    *open || rows.iter().any(held)
}

/// What the shared settings are, in a few words, and whether any isn't as
/// it comes.
fn told(scene: &PropScene<'_>, id: Id, rows: &[&Row]) -> (String, bool) {
    let masked = scene.comp.node(id).is_some_and(|n| n.inputs.get("mask").is_some_and(|c| c.is_some()));
    let mut says = Vec::new();
    for r in rows {
        let Some(v) = &r.value else {
            says.push(format!("{} fails", r.label()));
            continue;
        };
        match (r.param.as_str(), v) {
            ("layer", Plain::Str(s)) => says.push(s.clone()),
            ("channels", Plain::Str(s)) => says.push(option_label(&r.spec, s).to_owned()),
            ("mix", v) => says.push(format!("Mix {}", v.as_f64().map_or(String::new(), |n| show_number(n, 2)))),
            ("mask_channel", Plain::Str(s)) if masked => says.push(format!("Mask {}", option_label(&r.spec, s))),
            ("mask_invert", Plain::Bool(true)) => says.push("Inverted".into()),
            _ => {}
        }
    }
    (says.join(" · "), masked || rows.iter().any(|r| r.changed()))
}

/// The field that finds a setting by name.
fn filter_field(ui: &mut Ui, text: &mut String, width: f32) -> egui::Response {
    search_field(ui, text, width, "Filter parameters", "Filter the parameters")
}

fn search_field(ui: &mut Ui, text: &mut String, width: f32, hint: &str, name: &str) -> egui::Response {
    let (cell, _) = ui.allocate_exact_size(vec2(width.max(40.0), controls::ROW), Sense::hover());
    let id = ui.scope_id().with("filter");
    let ui = &mut ui.new_child(egui::UiBuilder::new().id_salt("filter face").max_rect(cell));
    let at = controls::face_of(cell);
    let edge = if ui.memory(|m| m.has_focus(id)) { controls::Edge::Focus } else { controls::Edge::Rest };
    controls::face(ui.painter(), at, edge);
    ui.spacing_mut().interact_size.y = 0.0;
    let field = egui::TextEdit::singleline(text)
        .id(id)
        .hint_text(hint)
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .align(egui::Align2::LEFT_CENTER);
    ui.put(at.shrink2(vec2(controls::PAD, 1.0)), field).accessible_name(name)
}

/// A group's recipe, looks and buttons.
fn group(ui: &mut Ui, scene: &PropScene<'_>, id: Id, asks: &mut Vec<Ask>) {
    let Some(node) = scene.comp.node(id) else { return };
    let recipe = node.recipe.as_ref().and_then(|r| scene.recipes.get(&r.id).ok()).map(|(r, _)| r);
    if let Some(r) = &node.recipe {
        let label = recipe.map_or(r.id.as_str(), |x| x.label.as_str());
        ui.label(format!("Recipe: {label}, version {}", r.version));
    }
    if !node.looks.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label("Looks");
            for l in &node.looks {
                let label = recipe
                    .and_then(|r| r.looks.iter().find(|(n, _)| *n == l.name))
                    .map_or(l.name.as_str(), |(_, x)| x.label.as_str());
                if ui.button(label).clicked() {
                    asks.push(Ask::send(json!({"cmd": "group.apply_look", "group": id, "look": l.name})));
                }
            }
        });
    }
    ui.horizontal(|ui| {
        if ui.button("Open the group").clicked() {
            asks.push(Ask::Level(Level::In(id)));
        }
        if ui.button("Ungroup").clicked() {
            asks.push(Ask::send(json!({"cmd": "group.ungroup", "group": id})));
        }
    });
}

/// What a setting means, as its label's hover says: its name, what else it
/// is called, its tip, then the range, unit and id (ADR 0052).
fn define(ui: &mut Ui, r: &Row) {
    ui.set_max_width(320.0);
    let label = r.label();
    ui.horizontal(|ui| {
        ui.label(RichText::new(&label).family(theme::semibold()));
        if let Some(t) = r.spec.term.as_deref().filter(|t| !t.eq_ignore_ascii_case(&label)) {
            ui.label(RichText::new(t).color(token::MUTED));
        }
    });
    if let Some(t) = &r.spec.tip {
        ui.label(t);
    }
    let mut facts = Vec::new();
    if let Some([a, b]) = r.spec.range {
        facts.push(format!("{} to {}", show_number(a, 4), show_number(b, 4)));
    }
    facts.extend(r.spec.unit.clone());
    facts.push(r.param.clone());
    ui.label(RichText::new(facts.join(" · ")).font(theme::mono()).color(token::MUTED));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_summary_fills_in_its_parameters() {
        let (reg, _) = protostar_nodes::standard();
        let recipes = Library::default();
        let mut comp = Comp::new();
        let mut add = |id: &str| {
            let ty = reg.latest(id).unwrap().type_ref();
            comp.add_node(&reg, Level::Root, &ty, None).unwrap()
        };
        let (grade, read, merge) = (add("protostar.grade"), add("protostar.read"), add("protostar.merge"));
        comp.set_param(&reg, read, "path", ParamValue::constant("D:/shots/plate.####.exr")).unwrap();
        let s = |id| summary(&comp, &reg, &recipes, id, 1001.0);
        assert_eq!(s(grade), "gain 1");
        assert_eq!(s(read), "plate.####.exr");
        assert_eq!(s(merge), "over");
    }
}
