// SPDX-License-Identifier: MIT OR Apache-2.0
//! A comp: settings, the root graph and the viewer (data model, Overview),
//! and the edits the model allows.
//!
//! Every edit either succeeds whole or leaves the comp as it was. An edit is
//! refused if it would add a connection the port table refuses, a cycle, or
//! any other error [`Comp::check_connections`] finds that was not there
//! before it; errors already in a comp that was opened do not block edits.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Map;

use crate::error::{ErrorCode, ModelError, Result, err};
use crate::graph::{Backdrop, Graph, Knob, Look, Node, Source, TimeRange};
use crate::id::{Id, IdGen, IdKind};
use crate::links;
use crate::manifest::{Manifest, ParamSpec, ParamType};
use crate::name;
use crate::port::{InputSpec, OutputSpec, PortType};
use crate::registry::{DOT, GROUP, INPUT, OUTPUT, Registry, TypeRef};
use crate::value::{ParamValue, Plain, SAME_FRAME};

/// Comp-wide settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// Frames per second as a rational: `[24, 1]`, `[24000, 1001]`.
    pub fps: [u32; 2],
    pub frames: Frames,
    pub format: Format,
    pub colour: ColourSettings,
    /// Comp-level `@NAME` variables.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub variables: BTreeMap<String, String>,
    #[serde(flatten)]
    pub extra: Map<String, serde_json::Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            fps: [24, 1],
            frames: Frames { first: 1001, last: 1100 },
            format: Format { width: 1920, height: 1080, aspect: 1.0 },
            colour: ColourSettings::default(),
            variables: BTreeMap::new(),
            extra: Map::new(),
        }
    }
}

/// The comp's frame range, both ends inclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Frames {
    pub first: i64,
    pub last: i64,
}

/// The display window.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Format {
    pub width: u32,
    pub height: u32,
    /// Pixel aspect.
    pub aspect: f64,
}

/// The OCIO config and working space (data model, Colour).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ColourSettings {
    /// `builtin:aces-cg`, or a path.
    pub config: String,
    pub working: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_lut: Option<DisplayLut>,
}

/// One display-ready file, shared by the Viewer and opt-in review Writes.
/// Viewer bypass is temporary. A Write must request the bake separately.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct DisplayLut {
    pub path: String,
    /// Empty follows the comp's working space.
    #[serde(default)]
    pub input: String,
    #[serde(default)]
    pub interpolation: LutInterpolation,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LutInterpolation {
    #[default]
    Linear,
    Tetrahedral,
}

impl Default for ColourSettings {
    fn default() -> Self {
        Self { config: "builtin:aces-cg".into(), working: "ACEScg".into(), display_lut: None }
    }
}

/// Viewer slots, wipe and update mode, saved with the comp (r52 ADRs 0037,
/// 0038). The display and view are per machine and not saved here.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Viewer {
    /// Slot `"0"` to `"9"`, and the node it shows.
    #[serde(default)]
    pub slots: BTreeMap<String, Id>,
    #[serde(default)]
    pub wipe: Wipe,
    #[serde(default)]
    pub update: UpdateMode,
}

/// The A/B wipe between two slots.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Wipe {
    pub a: String,
    pub b: String,
    pub on: bool,
    /// Where the divider is, 0 to 1 across the image.
    pub position: f64,
}

impl Default for Wipe {
    fn default() -> Self {
        Self { a: "1".into(), b: "2".into(), on: false, position: 0.5 }
    }
}

/// When the app's viewer renders after an edit (ui-design.md, Viewer).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UpdateMode {
    #[default]
    Auto,
    OnRelease,
    Manual,
}

/// A graph level: the root graph, or the graph inside a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Level {
    Root,
    In(Id),
}

/// A node's ports, resolved: a group's from the nodes inside it, and
/// `same:<input>` outputs from what that input is connected to.
#[derive(Clone, Debug, PartialEq)]
pub struct Ports {
    pub inputs: Vec<(String, InputSpec)>,
    pub outputs: Vec<(String, PortType)>,
}

impl Ports {
    pub fn input(&self, name: &str) -> Option<&InputSpec> {
        self.inputs.iter().find(|(n, _)| n == name).map(|(_, s)| s)
    }

    pub fn output(&self, name: &str) -> Option<PortType> {
        self.outputs.iter().find(|(n, _)| n == name).map(|(_, t)| *t)
    }
}

/// One comp version.
#[derive(Clone, Debug)]
pub struct Comp {
    pub settings: Settings,
    pub graph: Graph,
    pub viewer: Viewer,
    /// Top-level fields this build does not know, kept through a save.
    pub extra: Map<String, serde_json::Value>,
    pub(crate) ids: IdGen,
}

impl Default for Comp {
    fn default() -> Self {
        Self::new()
    }
}

/// How deep `same:` outputs are followed before giving up: further than any
/// real chain of pass-through nodes, and a stop on a cycle.
const SAME_DEPTH: usize = 256;

impl Comp {
    /// An empty comp with the default settings.
    pub fn new() -> Self {
        Self::with_ids(IdGen::new())
    }

    /// An empty comp whose ids come from `seed`, the same every run, for tests.
    pub fn with_seed(seed: u64) -> Self {
        Self::with_ids(IdGen::with_seed(seed))
    }

    pub(crate) fn with_ids(ids: IdGen) -> Self {
        Self {
            settings: Settings::default(),
            graph: Graph::default(),
            viewer: Viewer::default(),
            extra: Map::new(),
            ids,
        }
    }

    /// See [`IdGen::reseed`].
    pub fn reseed_ids(&mut self, seed: Option<u64>) {
        self.ids.reseed(seed);
    }

    /// A new id of `kind`, never used in this comp.
    pub fn new_id(&mut self, kind: IdKind) -> Id {
        self.ids.next(kind)
    }

    // ---- Finding things -------------------------------------------------

    /// The graph at `level`.
    pub fn graph_at(&self, level: Level) -> Result<&Graph> {
        match level {
            Level::Root => Ok(&self.graph),
            Level::In(g) => find_group(&self.graph, g).ok_or_else(|| no_group(g)),
        }
    }

    pub(crate) fn graph_at_mut(&mut self, level: Level) -> Result<&mut Graph> {
        match level {
            Level::Root => Ok(&mut self.graph),
            Level::In(g) => find_group_mut(&mut self.graph, g).ok_or_else(|| no_group(g)),
        }
    }

    /// The level that holds node, group or backdrop `id`.
    pub fn level_of(&self, id: Id) -> Option<Level> {
        find_level(&self.graph, id, Level::Root)
    }

    pub fn node(&self, id: Id) -> Option<&Node> {
        self.graph_at(self.level_of(id)?).ok()?.nodes.get(&id)
    }

    pub fn node_mut(&mut self, id: Id) -> Option<&mut Node> {
        let level = self.level_of(id)?;
        self.graph_at_mut(level).ok()?.nodes.get_mut(&id)
    }

    pub(crate) fn node_or_err(&self, id: Id) -> Result<&Node> {
        self.node(id).ok_or_else(|| missing(id))
    }

    /// The node with `name` at `level`.
    pub fn find_by_name(&self, level: Level, name: &str) -> Option<Id> {
        self.graph_at(level).ok()?.nodes.iter().find(|(_, n)| n.name == name).map(|(id, _)| *id)
    }

    /// A JSON pointer to the graph at `level`, such as
    /// `/graph/nodes/g_1c22e0/graph`.
    pub fn level_pointer(&self, level: Level) -> String {
        let mut p = "/graph".to_string();
        if let Level::In(g) = level {
            for id in group_chain(&self.graph, g).unwrap_or_default() {
                p.push_str(&format!("/nodes/{id}/graph"));
            }
        }
        p
    }

    /// A JSON pointer to node `id`.
    pub fn pointer(&self, id: Id) -> String {
        let level = self.level_of(id).unwrap_or(Level::Root);
        let field = if id.kind() == IdKind::Backdrop { "backdrops" } else { "nodes" };
        format!("{}/{field}/{id}", self.level_pointer(level))
    }

    pub fn label(&self, id: Id) -> String {
        self.node(id).map(|n| n.name.clone()).unwrap_or_else(|| id.to_string())
    }

    // ---- Types and ports ------------------------------------------------

    /// The manifest of node `id`'s type, or `unknown_type` if this build
    /// doesn't have it.
    pub fn manifest<'r>(&self, reg: &'r Registry, id: Id) -> Result<&'r Manifest> {
        let node = self.node_or_err(id)?;
        reg.get(&node.ty).map(|m| m.as_ref()).ok_or_else(|| unknown_type(&node.ty))
    }

    /// Node `id`'s ports.
    pub fn ports(&self, reg: &Registry, id: Id) -> Result<Ports> {
        self.ports_at_depth(reg, id, 0)
    }

    fn ports_at_depth(&self, reg: &Registry, id: Id, depth: usize) -> Result<Ports> {
        let node = self.node_or_err(id)?;
        if node.ty.is(GROUP) {
            let inner = node.graph.as_ref().ok_or_else(|| no_group(id))?;
            let mut inputs: Vec<(String, InputSpec)> = inner
                .nodes
                .values()
                .filter(|n| n.ty.is(INPUT))
                .map(|n| (n.name.clone(), InputSpec { ty: port_param(n), optional: bool_param(n, "optional") }))
                .collect();
            inputs.sort_by(|a, b| a.0.cmp(&b.0));
            inputs.push(("mask".into(), InputSpec { ty: PortType::Mask, optional: true }));
            let mut outputs: Vec<(String, PortType)> =
                inner.nodes.values().filter(|n| n.ty.is(OUTPUT)).map(|n| (output_port(n), port_param(n))).collect();
            outputs.sort_by(|a, b| (a.0 != "out", &a.0).cmp(&(b.0 != "out", &b.0)));
            if !outputs.iter().any(|(p, _)| p == "out") {
                outputs.insert(0, ("out".into(), PortType::Image));
            }
            return Ok(Ports { inputs, outputs });
        }
        if node.ty.is(INPUT) {
            return Ok(Ports { inputs: Vec::new(), outputs: vec![("out".into(), port_param(node))] });
        }
        if node.ty.is(OUTPUT) {
            let input = InputSpec { ty: port_param(node), optional: false };
            return Ok(Ports { inputs: vec![("in".into(), input)], outputs: Vec::new() });
        }
        let m = reg.get(&node.ty).ok_or_else(|| unknown_type(&node.ty))?;
        let mut outputs = Vec::with_capacity(m.outputs.len());
        for (port, spec) in &m.outputs {
            let ty = match spec {
                OutputSpec::Fixed(t) => *t,
                OutputSpec::Same(input) => {
                    let declared = m.input(input).map(|s| s.ty).unwrap_or(PortType::Image);
                    match node.inputs.get(input).cloned().flatten() {
                        Some(src) if depth < SAME_DEPTH => self
                            .ports_at_depth(reg, src.node, depth + 1)
                            .ok()
                            .and_then(|p| p.output(&src.port))
                            .unwrap_or(declared),
                        _ => declared,
                    }
                }
            };
            outputs.push((port.clone(), ty));
        }
        Ok(Ports { inputs: m.inputs.clone(), outputs })
    }

    // ---- Checks ----------------------------------------------------------

    /// Every connection problem in the comp: inputs that don't exist, sources
    /// that aren't there, types the port table refuses, and cycles. Nodes of
    /// types this build doesn't know are kept and not checked.
    pub fn check_connections(&self, reg: &Registry) -> Vec<ModelError> {
        let mut errors = Vec::new();
        let mut levels = vec![(Level::Root, &self.graph)];
        levels.extend(self.graph.groups().into_iter().map(|(g, graph)| (Level::In(g), graph)));
        for (level, graph) in levels {
            for (id, node) in &graph.nodes {
                let ports = self.ports(reg, *id).ok();
                for (input, src) in &node.inputs {
                    let at = format!("{}/inputs/{input}", self.pointer(*id));
                    if let Some(p) = &ports
                        && p.input(input).is_none()
                    {
                        errors.push(
                            err(ErrorCode::InvalidValue, format!("{} has no input called {input}.", node.name)).at(&at),
                        );
                        continue;
                    }
                    let Some(src) = src else { continue };
                    if let Err(e) = self.check_source(reg, level, *id, input, src, ports.as_ref()) {
                        errors.push(e.at(&at));
                    }
                }
            }
            if let Some(id) = graph.find_cycle() {
                errors.push(
                    err(ErrorCode::Cycle, format!("{} is on a loop: the graph must flow one way.", self.label(id)))
                        .at(self.pointer(id)),
                );
            }
        }
        errors
    }

    fn check_source(
        &self,
        reg: &Registry,
        level: Level,
        node: Id,
        input: &str,
        src: &Source,
        ports: Option<&Ports>,
    ) -> Result<()> {
        if self.level_of(src.node) != Some(level) || !src.node.is_node_like() {
            return Err(err(
                ErrorCode::UnknownNode,
                format!("{}.{input} connects to {}, which isn't in the same graph.", self.label(node), src.node),
            ));
        }
        let (Some(ports), Ok(src_ports)) = (ports, self.ports(reg, src.node)) else { return Ok(()) };
        let Some(from) = src_ports.output(&src.port) else {
            return Err(err(
                ErrorCode::InvalidValue,
                format!("{} has no output called {}.", self.label(src.node), src.port),
            )
            .hint(format!("Its outputs are {}.", names(src_ports.outputs.iter().map(|(n, _)| n)))));
        };
        let Some(spec) = ports.input(input) else { return Ok(()) };
        // A Dot takes whatever it is given, and gives that out.
        if self.node(node).is_some_and(|n| n.ty.is(DOT)) {
            return Ok(());
        }
        if !spec.ty.accepts(from) {
            let e = err(
                ErrorCode::PortTypeMismatch,
                format!(
                    "{}.{input} takes {}; {}.{} is {}.",
                    self.label(node),
                    spec.ty.accepted_in_words(),
                    self.label(src.node),
                    src.port,
                    from.with_article()
                ),
            );
            let alpha = from == PortType::Image && spec.ty.accepts(PortType::Matte);
            return Err(if alpha {
                e.hint("To use an image's alpha, put a Shuffle after it and connect the Shuffle's matte output.")
            } else {
                e
            });
        }
        Ok(())
    }

    /// Runs `edit`, and undoes it if it fails or adds a connection problem.
    pub(crate) fn guarded<T>(&mut self, reg: &Registry, edit: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let before = self.clone();
        let known: HashSet<(ErrorCode, Option<String>)> =
            self.check_connections(reg).into_iter().map(|e| (e.code, e.path)).collect();
        let result = edit(self).and_then(|value| {
            match self.check_connections(reg).into_iter().find(|e| !known.contains(&(e.code, e.path.clone()))) {
                Some(problem) => Err(problem),
                None => Ok(value),
            }
        });
        if result.is_err() {
            *self = before;
        }
        result
    }

    // ---- Nodes -----------------------------------------------------------

    /// Adds a node of type `ty` at `level`, with its default parameters and
    /// its inputs unconnected. With no name, it is named from its label:
    /// `Grade1`, `Grade2`.
    pub fn add_node(&mut self, reg: &Registry, level: Level, ty: &TypeRef, name: Option<&str>) -> Result<Id> {
        let m = reg.get(ty).ok_or_else(|| unknown_type(ty))?.clone();
        let graph = self.graph_at(level)?;
        if ty.is(INPUT) || ty.is(OUTPUT) {
            let Level::In(_) = level else {
                return Err(err(ErrorCode::InvalidValue, format!("{} nodes belong inside a group.", m.label)));
            };
        }
        let name = match name {
            Some(n) => {
                name::check(n)?;
                if graph.nodes.values().any(|other| other.name == n) {
                    return Err(name_taken(n));
                }
                n.to_string()
            }
            None => name::first_free(&name::stem(&m.label), |n| graph.nodes.values().any(|other| other.name == n)),
        };
        if ty.is(INPUT) && name == "mask" {
            return Err(mask_name());
        }
        let kind = if ty.is(GROUP) { IdKind::Group } else { IdKind::Node };
        let id = self.new_id(kind);
        let mut node = Node::new(&name, ty.clone());
        node.params = m.params.iter().map(|(p, spec)| (p.clone(), ParamValue::Const(spec.default.clone()))).collect();
        node.inputs = m.inputs.iter().map(|(i, _)| (i.clone(), None)).collect();
        if ty.is(OUTPUT) {
            node.inputs.insert("in".into(), None);
            // The main output, or the next free port after it.
            let taken: BTreeSet<String> =
                self.graph_at(level)?.nodes.values().filter(|n| n.ty.is(OUTPUT)).map(output_port).collect();
            let port = std::iter::once("out".to_string())
                .chain((2u32..).map(|n| format!("out{n}")))
                .find(|p| !taken.contains(p))
                .unwrap_or_default();
            node.params.insert("port".into(), ParamValue::Const(Plain::Str(port)));
        }
        if ty.is(GROUP) {
            node.graph = Some(Graph::default());
        }
        self.graph_at_mut(level)?.nodes.insert(id, node);
        if let Level::In(g) = level {
            self.sync_group_inputs(g);
        }
        Ok(id)
    }

    /// Removes node or group `id`. Inputs that used it are disconnected, and
    /// viewer slots, knob targets and look values that named it, or anything
    /// inside it, are dropped.
    pub fn remove_node(&mut self, id: Id) -> Result<Node> {
        let level = self.level_of(id).filter(|_| id.is_node_like()).ok_or_else(|| missing(id))?;
        let graph = self.graph_at_mut(level)?;
        let node = graph.nodes.remove(&id).ok_or_else(|| no_group(id))?;
        for other in graph.nodes.values_mut() {
            for src in other.inputs.values_mut() {
                if src.as_ref().is_some_and(|s| s.node == id) {
                    *src = None;
                }
            }
        }
        let mut gone: HashSet<Id> = HashSet::from([id]);
        if let Some(g) = &node.graph {
            collect_ids(g, &mut gone);
        }
        self.viewer.slots.retain(|_, n| !gone.contains(n));
        forget_targets(&mut self.graph, &gone);
        if let Level::In(g) = level {
            self.sync_group_inputs(g);
        }
        Ok(node)
    }

    /// Renames node `id`. Names are unique within a graph level. Renaming an
    /// Input renames the group's input, keeping its connection. Expressions
    /// that name the node follow it.
    pub fn rename(&mut self, id: Id, new_name: &str) -> Result<()> {
        name::check(new_name)?;
        let level = self.level_of(id).ok_or_else(|| missing(id))?;
        let graph = self.graph_at(level)?;
        let node = graph.nodes.get(&id).ok_or_else(|| missing(id))?;
        if node.name == new_name {
            return Ok(());
        }
        if graph.nodes.values().any(|n| n.name == new_name) {
            return Err(name_taken(new_name));
        }
        let is_input = node.ty.is(INPUT);
        if is_input && new_name == "mask" {
            return Err(mask_name());
        }
        let links = self.links();
        let old = std::mem::replace(&mut self.node_mut(id).ok_or_else(|| no_group(id))?.name, new_name.to_string());
        if let (true, Level::In(g)) = (is_input, level)
            && let Some(group) = self.node_mut(g)
            && let Some(src) = group.inputs.remove(&old)
        {
            group.inputs.insert(new_name.to_string(), src);
        }
        if let Level::In(g) = level {
            self.sync_group_inputs(g);
        }
        self.relink(&links);
        Ok(())
    }

    /// Connects `node`'s `input` to `source`. Refused if either node is
    /// missing, they are in different graphs, a port is missing, the port
    /// table refuses the types, or the graph would loop.
    pub fn connect(&mut self, reg: &Registry, node: Id, input: &str, source: Source) -> Result<()> {
        self.guarded(reg, |comp| {
            let target = comp.node_or_err(node)?;
            comp.node_or_err(source.node)?;
            let level = comp.level_of(node).ok_or_else(|| no_group(node))?;
            // Both ends' types must be known to check the connection; a node of
            // a type this build doesn't have is kept, but not wired.
            let ports = comp.ports(reg, node)?;
            comp.ports(reg, source.node)?;
            let at = format!("{}/inputs/{input}", comp.pointer(node));
            if ports.input(input).is_none() {
                return Err(err(ErrorCode::InvalidValue, format!("{} has no input called {input}.", target.name))
                    .at(at)
                    .hint(format!("Its inputs are {}.", names(ports.inputs.iter().map(|(n, _)| n)))));
            }
            comp.check_source(reg, level, node, input, &source, Some(&ports)).map_err(|e| e.at(&at))?;
            if comp.graph_at(level)?.upstream(source.node).contains(&node) {
                return Err(err(
                    ErrorCode::Cycle,
                    format!(
                        "Connecting {} into {}.{input} would make a loop: {} is already upstream of {}.",
                        comp.label(source.node),
                        comp.label(node),
                        comp.label(node),
                        comp.label(source.node)
                    ),
                )
                .at(at));
            }
            let target = comp.node_mut(node).ok_or_else(|| no_group(node))?;
            target.inputs.insert(input.to_string(), Some(source));
            Ok(())
        })
    }

    /// Leaves `node`'s `input` unconnected.
    pub fn disconnect(&mut self, node: Id, input: &str) -> Result<()> {
        let n = self.node_or_err(node)?;
        if !n.inputs.contains_key(input) {
            return Err(err(ErrorCode::InvalidValue, format!("{} has no input called {input}.", n.name)));
        }
        if let Some(n) = self.node_mut(node) {
            n.inputs.insert(input.to_string(), None);
        }
        Ok(())
    }

    pub fn move_node(&mut self, node: Id, pos: [f64; 2]) -> Result<()> {
        self.node_or_err(node)?;
        if !pos.iter().all(|x| x.is_finite()) {
            return Err(err(ErrorCode::InvalidValue, "A position is two finite numbers."));
        }
        if let Some(n) = self.node_mut(node) {
            n.pos = pos;
        }
        Ok(())
    }

    pub fn set_disabled(&mut self, node: Id, disabled: bool) -> Result<()> {
        self.node_or_err(node)?;
        if let Some(n) = self.node_mut(node) {
            n.disabled = disabled;
        }
        Ok(())
    }

    /// Sets the node's time range; `None` makes it active over the whole comp.
    pub fn set_time(&mut self, node: Id, time: Option<TimeRange>) -> Result<()> {
        self.node_or_err(node)?;
        if let Some(t) = time
            && t.first > t.last
        {
            return Err(err(
                ErrorCode::InvalidValue,
                format!("A time range can't end ({}) before it starts ({}).", t.last, t.first),
            ));
        }
        if let Some(n) = self.node_mut(node) {
            n.time = time;
        }
        Ok(())
    }

    // ---- Parameters ------------------------------------------------------

    /// Sets parameter `param` of `node` to `value`, checked against the
    /// node's manifest. Keys need ids of their own (from [`Comp::new_id`]),
    /// used by no other parameter. An expression must parse; whether what it
    /// names is there is for [`Comp::check_expr`], once the graph is whole.
    pub fn set_param(&mut self, reg: &Registry, node: Id, param: &str, value: ParamValue) -> Result<()> {
        self.guarded(reg, |comp| {
            let m = comp.manifest(reg, node)?;
            let at = format!("{}/params/{param}", comp.pointer(node));
            let spec = param_spec(m, comp.label(node), param).map_err(|e| e.at(&at))?;
            links::check_text(&value, &format!("{}.{param}", comp.label(node)), &at)?;
            let value = checked(spec, &comp.label(node), param, &value).map_err(|e| e.at(&at))?;
            comp.check_key_ids(node, param, &value).map_err(|e| e.at(&at))?;
            if param == "port" && comp.node_or_err(node)?.ty.is(OUTPUT) {
                comp.check_output_port(node, &value).map_err(|e| e.at(&at))?;
            }
            for key in value.keys() {
                comp.ids.mark(key.id);
            }
            let n = comp.node_mut(node).ok_or_else(|| no_group(node))?;
            n.params.insert(param.to_string(), value);
            Ok(())
        })
    }

    /// An Output's port is snake_case and no other Output of its group's.
    fn check_output_port(&self, node: Id, value: &ParamValue) -> Result<()> {
        let ParamValue::Const(Plain::Str(p)) = value else {
            return Err(err(ErrorCode::InvalidValue, "An Output's port is a name, such as out or matte."));
        };
        if !is_port_name(p) {
            return Err(err(ErrorCode::InvalidValue, format!("{p:?} can't be a port: use snake_case, such as matte.")));
        }
        let level = self.level_of(node).ok_or_else(|| no_group(node))?;
        let taken =
            self.graph_at(level)?.nodes.iter().any(|(id, n)| *id != node && n.ty.is(OUTPUT) && output_port(n) == *p);
        if taken {
            return Err(err(ErrorCode::InvalidValue, format!("Another Output of this group gives its port {p}.")));
        }
        Ok(())
    }

    /// Key ids must be keys' ids, appear once, and not be used by another
    /// parameter, a node, a group or a backdrop.
    fn check_key_ids(&self, node: Id, param: &str, value: &ParamValue) -> Result<()> {
        let mut used = HashSet::new();
        collect_ids_except(&self.graph, Some((node, param)), &mut used);
        let mut seen = HashSet::new();
        for key in value.keys() {
            if key.id.kind() != IdKind::Key {
                return Err(err(
                    ErrorCode::InvalidValue,
                    format!("{} is not a key id; key ids start with k_.", key.id),
                ));
            }
            if !seen.insert(key.id) || used.contains(&key.id) {
                return Err(err(ErrorCode::InvalidValue, format!("The key id {} is in use already.", key.id))
                    .hint("Get a new key id from the comp."));
            }
        }
        Ok(())
    }

    // ---- Backdrops -------------------------------------------------------

    pub fn add_backdrop(&mut self, level: Level, backdrop: Backdrop) -> Result<Id> {
        check_backdrop(&backdrop)?;
        self.graph_at(level)?;
        let id = self.new_id(IdKind::Backdrop);
        self.graph_at_mut(level)?.backdrops.insert(id, backdrop);
        Ok(id)
    }

    pub fn set_backdrop(&mut self, id: Id, backdrop: Backdrop) -> Result<()> {
        check_backdrop(&backdrop)?;
        let level = self.backdrop_level(id)?;
        self.graph_at_mut(level)?.backdrops.insert(id, backdrop);
        Ok(())
    }

    /// Removes a backdrop; the nodes on it stay.
    pub fn remove_backdrop(&mut self, id: Id) -> Result<Backdrop> {
        let level = self.backdrop_level(id)?;
        self.graph_at_mut(level)?.backdrops.remove(&id).ok_or_else(|| no_backdrop(id))
    }

    fn backdrop_level(&self, id: Id) -> Result<Level> {
        let level = self.level_of(id).filter(|_| id.kind() == IdKind::Backdrop).ok_or_else(|| no_backdrop(id))?;
        self.graph_at(level)?.backdrops.contains_key(&id).then_some(level).ok_or_else(|| no_backdrop(id))
    }

    // ---- Groups ----------------------------------------------------------

    /// Adds a knob to group `group`. Its targets are parameters of nodes
    /// inside the group, by id, all of the knob's type.
    pub fn add_knob(&mut self, reg: &Registry, group: Id, knob: Knob) -> Result<()> {
        let g = self.group(group)?;
        let at = format!("{}/knobs", self.pointer(group));
        if !knob.name.chars().next().is_some_and(|c| c.is_ascii_lowercase())
            || !knob.name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        {
            return Err(
                err(ErrorCode::InvalidValue, format!("{:?} can't be a knob name: use snake_case.", knob.name)).at(at)
            );
        }
        if g.knobs.iter().any(|k| k.name == knob.name) || g.params.contains_key(&knob.name) {
            return Err(name_taken(&knob.name).at(at));
        }
        if knob.targets.is_empty() {
            return Err(err(ErrorCode::InvalidValue, "A knob needs at least one target.").at(at));
        }
        let inner = g.graph.as_ref().ok_or_else(|| no_group(group))?;
        for t in &knob.targets {
            let spec = self.inner_spec(reg, inner, group, t.node, &t.param)?;
            if !knob_fits(knob.ty, spec.ty) {
                return Err(err(
                    ErrorCode::InvalidValue,
                    format!(
                        "The knob {} is a {}, but {}.{} is a {}.",
                        knob.name,
                        knob.ty,
                        self.label(t.node),
                        t.param,
                        spec.ty
                    ),
                )
                .at(at));
            }
        }
        if let Some(g) = self.node_mut(group) {
            g.knobs.push(knob);
        }
        Ok(())
    }

    /// Adds a look to group `group`: values for parameters inside it.
    pub fn add_look(&mut self, reg: &Registry, group: Id, mut look: Look) -> Result<()> {
        let g = self.group(group)?;
        let at = format!("{}/looks", self.pointer(group));
        if look.name.trim().is_empty() {
            return Err(err(ErrorCode::InvalidValue, "A look needs a name.").at(at));
        }
        if g.looks.iter().any(|l| l.name == look.name) {
            return Err(name_taken(&look.name).at(at));
        }
        let inner = g.graph.as_ref().ok_or_else(|| no_group(group))?;
        for v in &mut look.set {
            let spec = self.inner_spec(reg, inner, group, v.node, &v.param)?;
            if matches!(v.value, ParamValue::Keys(_)) {
                return Err(err(ErrorCode::InvalidValue, "A look sets values, not keys.").at(at));
            }
            v.value = checked(spec, &self.label(v.node), &v.param, &v.value)?;
        }
        if let Some(g) = self.node_mut(group) {
            g.looks.push(look);
        }
        Ok(())
    }

    pub(crate) fn group(&self, id: Id) -> Result<&Node> {
        let node = self.node_or_err(id)?;
        if node.is_group() { Ok(node) } else { Err(no_group(id)) }
    }

    /// The spec of a parameter of a node somewhere inside a group's graph.
    fn inner_spec<'r>(
        &self,
        reg: &'r Registry,
        inner: &Graph,
        group: Id,
        node: Id,
        param: &str,
    ) -> Result<&'r ParamSpec> {
        let inside = inner.nodes.contains_key(&node) || inner.groups().iter().any(|(_, g)| g.nodes.contains_key(&node));
        if !inside {
            return Err(err(
                ErrorCode::UnknownNode,
                format!("{} is not inside the group {}.", node, self.label(group)),
            ));
        }
        let m = self.manifest(reg, node)?;
        param_spec(m, self.label(node), param)
    }

    /// Makes the group's inputs match the Input nodes inside it, keeping the
    /// connections of inputs that remain.
    pub(crate) fn sync_group_inputs(&mut self, g: Id) {
        let Some(group) = self.node(g) else { return };
        let Some(inner) = &group.graph else { return };
        let mut names: BTreeSet<String> =
            inner.nodes.values().filter(|n| n.ty.is(INPUT)).map(|n| n.name.clone()).collect();
        names.insert("mask".into());
        let old = group.inputs.clone();
        let inputs = names.into_iter().map(|n| (n.clone(), old.get(&n).cloned().flatten())).collect();
        if let Some(group) = self.node_mut(g) {
            group.inputs = inputs;
        }
    }

    // ---- Viewer ----------------------------------------------------------

    /// Shows `node` in viewer slot `slot` (`"0"` to `"9"`), or empties it.
    pub fn set_slot(&mut self, slot: &str, node: Option<Id>) -> Result<()> {
        check_slot(slot)?;
        match node {
            Some(id) => {
                self.node_or_err(id)?;
                self.viewer.slots.insert(slot.to_string(), id);
            }
            None => {
                self.viewer.slots.remove(slot);
            }
        }
        Ok(())
    }

    pub fn set_wipe(&mut self, a: &str, b: &str, on: bool, position: f64) -> Result<()> {
        check_slot(a)?;
        check_slot(b)?;
        if !(0.0..=1.0).contains(&position) {
            return Err(err(ErrorCode::InvalidValue, "The wipe's position goes from 0 to 1."));
        }
        self.viewer.wipe = Wipe { a: a.into(), b: b.into(), on, position };
        Ok(())
    }

    pub fn set_update(&mut self, mode: UpdateMode) {
        self.viewer.update = mode;
    }

    // ---- Structure ---------------------------------------------------------

    /// Checks what every comp must be, whatever node types this build knows:
    /// ids unique and of the right kind, names valid and unique per level,
    /// connections within one level and acyclic, keys in frame order, and
    /// viewer slots, knobs and looks naming things that exist. A comp file
    /// that fails is not opened.
    pub fn check_structure(&self) -> Result<()> {
        let mut seen = HashSet::new();
        self.check_graph(&self.graph, Level::Root, &mut seen)?;
        for (slot, id) in &self.viewer.slots {
            check_slot(slot).map_err(|e| e.at(format!("/viewer/slots/{slot}")))?;
            if !id.is_node_like() || self.node(*id).is_none() {
                return Err(err(
                    ErrorCode::UnknownNode,
                    format!("Viewer slot {slot} shows {id}, which isn't in the comp."),
                )
                .at(format!("/viewer/slots/{slot}")));
            }
        }
        Ok(())
    }

    fn check_graph(&self, graph: &Graph, level: Level, seen: &mut HashSet<Id>) -> Result<()> {
        let base = self.level_pointer(level);
        let mut names = HashSet::new();
        for (id, node) in &graph.nodes {
            let at = format!("{base}/nodes/{id}");
            let invalid = |message: String| err(ErrorCode::InvalidValue, message).at(&at);
            if !seen.insert(*id) {
                return Err(invalid(format!("The id {id} is used twice.")));
            }
            let is_group = node.ty.is(GROUP);
            match (id.kind(), is_group, node.graph.is_some()) {
                (IdKind::Group, true, true) | (IdKind::Node, false, false) => {}
                _ => {
                    return Err(invalid(format!(
                        "{id} must be a g_ id with a graph for a group, or an n_ id without one for a node."
                    )));
                }
            }
            name::check(&node.name).map_err(|e| e.at(&at))?;
            if !names.insert(node.name.as_str()) {
                return Err(name_taken(&node.name).at(&at));
            }
            if let Some(t) = node.time
                && t.first > t.last
            {
                return Err(invalid(format!("{}'s time range ends before it starts.", node.name)));
            }
            for (input, src) in &node.inputs {
                if let Some(src) = src
                    && (!src.node.is_node_like() || !graph.nodes.contains_key(&src.node))
                {
                    return Err(err(
                        ErrorCode::UnknownNode,
                        format!("{}.{input} connects to {}, which isn't in the same graph.", node.name, src.node),
                    )
                    .at(format!("{at}/inputs/{input}")));
                }
            }
            for (param, value) in &node.params {
                check_keys_in_order(value, seen).map_err(|e| e.at(format!("{at}/params/{param}")))?;
            }
            if let Some(inner) = &node.graph {
                self.check_graph(inner, Level::In(*id), seen)?;
                let mut inside = HashSet::new();
                collect_ids(inner, &mut inside);
                let targets = node.knobs.iter().flat_map(|k| k.targets.iter().map(|t| t.node));
                let looks = node.looks.iter().flat_map(|l| l.set.iter().map(|v| v.node));
                if let Some(missing) = targets.chain(looks).find(|n| !inside.contains(n)) {
                    return Err(err(
                        ErrorCode::UnknownNode,
                        format!("A knob or look of {} names {missing}, which isn't inside it.", node.name),
                    )
                    .at(&at));
                }
                let mut ports = BTreeSet::new();
                for o in inner.nodes.values().filter(|n| n.ty.is(OUTPUT)) {
                    let p = output_port(o);
                    if !is_port_name(&p) {
                        return Err(invalid(format!(
                            "{}'s Output {} has the port {p:?}: a port is snake_case, such as out or matte.",
                            node.name, o.name
                        )));
                    }
                    if !ports.insert(p.clone()) {
                        return Err(invalid(format!("{} has two Output nodes for its port {p}.", node.name)));
                    }
                }
            } else if !node.knobs.is_empty() || !node.looks.is_empty() {
                return Err(invalid(format!("{} has knobs or looks but is not a group.", node.name)));
            }
            if (node.ty.is(INPUT) || node.ty.is(OUTPUT)) && level == Level::Root {
                return Err(invalid(format!("{} is an Input or Output outside a group.", node.name)));
            }
        }
        for (id, backdrop) in &graph.backdrops {
            let at = format!("{base}/backdrops/{id}");
            if id.kind() != IdKind::Backdrop || !seen.insert(*id) {
                return Err(err(ErrorCode::InvalidValue, format!("{id} can't be a backdrop's id here.")).at(at));
            }
            check_backdrop(backdrop).map_err(|e| e.at(at))?;
        }
        if let Some(id) = graph.find_cycle() {
            return Err(err(
                ErrorCode::Cycle,
                format!("{} is on a loop: the graph must flow one way.", self.label(id)),
            )
            .at(format!("{base}/nodes/{id}")));
        }
        Ok(())
    }

    /// Marks every id in the comp as used.
    pub(crate) fn mark_ids(&mut self) {
        let mut all = HashSet::new();
        collect_ids(&self.graph, &mut all);
        for id in all {
            self.ids.mark(id);
        }
    }
}

// ---- Helpers ---------------------------------------------------------------

fn find_group(graph: &Graph, g: Id) -> Option<&Graph> {
    if let Some(inner) = graph.nodes.get(&g).and_then(|n| n.graph.as_ref()) {
        return Some(inner);
    }
    graph.nodes.values().filter_map(|n| n.graph.as_ref()).find_map(|inner| find_group(inner, g))
}

fn find_group_mut(graph: &mut Graph, g: Id) -> Option<&mut Graph> {
    if graph.nodes.get(&g).is_some_and(|n| n.graph.is_some()) {
        return graph.nodes.get_mut(&g)?.graph.as_mut();
    }
    graph.nodes.values_mut().filter_map(|n| n.graph.as_mut()).find_map(|inner| find_group_mut(inner, g))
}

fn find_level(graph: &Graph, id: Id, here: Level) -> Option<Level> {
    if graph.nodes.contains_key(&id) || graph.backdrops.contains_key(&id) {
        return Some(here);
    }
    graph
        .nodes
        .iter()
        .filter_map(|(g, n)| Some((*g, n.graph.as_ref()?)))
        .find_map(|(g, inner)| find_level(inner, id, Level::In(g)))
}

/// The groups from the root down to `g`, `g` last.
fn group_chain(graph: &Graph, g: Id) -> Option<Vec<Id>> {
    if graph.nodes.get(&g).is_some_and(|n| n.graph.is_some()) {
        return Some(vec![g]);
    }
    graph.nodes.iter().filter_map(|(id, n)| Some((*id, n.graph.as_ref()?))).find_map(|(id, inner)| {
        let mut chain = group_chain(inner, g)?;
        chain.insert(0, id);
        Some(chain)
    })
}

/// Every node, group, backdrop and key id in `graph` and inside it.
pub(crate) fn collect_ids(graph: &Graph, out: &mut HashSet<Id>) {
    collect_ids_except(graph, None, out);
}

/// As [`collect_ids`], leaving out the keys of one parameter.
fn collect_ids_except(graph: &Graph, skip: Option<(Id, &str)>, out: &mut HashSet<Id>) {
    out.extend(graph.backdrops.keys().copied());
    for (id, node) in &graph.nodes {
        out.insert(*id);
        for (param, value) in &node.params {
            if Some((*id, param.as_str())) != skip {
                out.extend(value.keys().iter().map(|k| k.id));
            }
        }
        if let Some(inner) = &node.graph {
            collect_ids_except(inner, skip, out);
        }
    }
}

/// Drops knob targets and look values that name removed nodes, in every
/// group.
fn forget_targets(graph: &mut Graph, gone: &HashSet<Id>) {
    for node in graph.nodes.values_mut() {
        for knob in &mut node.knobs {
            knob.targets.retain(|t| !gone.contains(&t.node));
        }
        node.knobs.retain(|k| !k.targets.is_empty());
        for look in &mut node.looks {
            look.set.retain(|v| !gone.contains(&v.node));
        }
        if let Some(inner) = &mut node.graph {
            forget_targets(inner, gone);
        }
    }
}

fn check_keys_in_order(value: &ParamValue, seen: &mut HashSet<Id>) -> Result<()> {
    for key in value.keys() {
        if key.id.kind() != IdKind::Key || !seen.insert(key.id) {
            return Err(err(
                ErrorCode::InvalidValue,
                format!("The key id {} is not a key id, or is used twice.", key.id),
            ));
        }
        if !key.frame.is_finite() {
            return Err(err(ErrorCode::InvalidValue, "A key's frame must be a finite number."));
        }
    }
    let in_order = |keys: &[crate::value::Key]| keys.windows(2).all(|w| w[1].frame - w[0].frame >= SAME_FRAME);
    let ordered = match value {
        ParamValue::Keys(keys) => in_order(keys),
        ParamValue::Split(parts) => parts.iter().all(|p| !matches!(p, ParamValue::Keys(k) if !in_order(k))),
        ParamValue::Const(_) | ParamValue::Expr(_) => true,
    };
    if !ordered {
        return Err(err(ErrorCode::InvalidValue, "Keys must be in frame order, one per frame."));
    }
    Ok(())
}

fn param_spec<'m>(m: &'m Manifest, node: String, param: &str) -> Result<&'m ParamSpec> {
    m.param(param).ok_or_else(|| {
        err(ErrorCode::UnknownParam, format!("{node} has no parameter called {param}."))
            .hint(format!("Its parameters are {}.", names(m.params.iter().map(|(n, _)| n))))
    })
}

fn checked(spec: &ParamSpec, node: &str, param: &str, value: &ParamValue) -> Result<ParamValue> {
    spec.check_value(value).map_err(|(code, why)| err(code, format!("{node}.{param} {why}.")))
}

/// The port type an Input or Output node's `type` parameter names.
pub(crate) fn port_param(node: &Node) -> PortType {
    match node.params.get("type") {
        Some(ParamValue::Const(Plain::Str(s))) => s.parse().unwrap_or(PortType::Image),
        _ => PortType::Image,
    }
}

/// Whether a knob of type `knob` can drive a parameter of type `param`: the
/// same type, or a float knob over every component of a vector, so one
/// Size knob sets a width and a height.
pub fn knob_fits(knob: ParamType, param: ParamType) -> bool {
    use ParamType::{Colour, Float, Vec2, Vec3, Vec4};
    knob == param || (knob == Float && matches!(param, Vec2 | Vec3 | Vec4 | Colour))
}

/// The port an Output node gives its group: its `port` parameter, `out`
/// when it has none.
pub fn output_port(node: &Node) -> String {
    match node.params.get("port") {
        Some(ParamValue::Const(Plain::Str(s))) => s.clone(),
        _ => "out".into(),
    }
}

fn is_port_name(p: &str) -> bool {
    p.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && p.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn bool_param(node: &Node, param: &str) -> bool {
    matches!(node.params.get(param), Some(ParamValue::Const(Plain::Bool(true))))
}

fn check_slot(slot: &str) -> Result<()> {
    if slot.len() == 1 && slot.bytes().all(|b| b.is_ascii_digit()) {
        Ok(())
    } else {
        Err(err(ErrorCode::InvalidValue, format!("{slot:?} is not a viewer slot: the slots are 0 to 9.")))
    }
}

fn check_backdrop(b: &Backdrop) -> Result<()> {
    if !b.rect.iter().all(|x| x.is_finite()) || b.rect[2] < 0.0 || b.rect[3] < 0.0 {
        return Err(err(
            ErrorCode::InvalidValue,
            "A backdrop's rect is x, y, width and height, finite, with no negative size.",
        ));
    }
    let hex = b.colour.strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|c| c.is_ascii_hexdigit()));
    if hex.is_none() {
        return Err(err(ErrorCode::InvalidValue, format!("{:?} is not a colour: write it as #rrggbb.", b.colour)));
    }
    Ok(())
}

pub(crate) fn names<'a>(items: impl Iterator<Item = &'a String>) -> String {
    let v: Vec<&str> = items.map(String::as_str).collect();
    if v.is_empty() { "none".into() } else { v.join(", ") }
}

pub(crate) fn missing(id: Id) -> ModelError {
    err(ErrorCode::UnknownNode, format!("There is no node {id} in this comp."))
        .hint("List the nodes with graph.query to find the id.")
}

fn unknown_type(ty: &TypeRef) -> ModelError {
    err(ErrorCode::UnknownType, format!("ProtoStar doesn't know the node type {ty}."))
        .hint("List the node types with types.list.")
}

pub(crate) fn name_taken(name: &str) -> ModelError {
    err(ErrorCode::NameTaken, format!("The name {name} is taken at this level.")).hint("Choose another name.")
}

pub(crate) fn mask_name() -> ModelError {
    err(ErrorCode::InvalidValue, "A group's Input can't be called mask: every group has a mask input already.")
}

pub(crate) fn no_group(id: Id) -> ModelError {
    err(ErrorCode::UnknownId, format!("There is no group {id} in this comp."))
}

fn no_backdrop(id: Id) -> ModelError {
    err(ErrorCode::UnknownId, format!("There is no backdrop {id} in this comp."))
}
