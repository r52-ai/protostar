// SPDX-License-Identifier: MIT OR Apache-2.0
//! Recipes (recipe-format.md): a folder of plain text files, `recipe.toml`
//! and `graph.json`, with `checks.toml` and `guide.md` when it has them.
//! This module reads them and checks them against the node types a build
//! has; laying a recipe out in a comp is the command layer's
//! `recipe.apply`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path};
use std::str::FromStr;

use serde::Deserialize;
use serde_json::Value as Json;

use crate::comp::{Comp, Level};
use crate::graph::{Knob, Target};
use crate::id::Id;
use crate::manifest::ParamType;
use crate::port::{InputSpec, OutputSpec, PortType};
use crate::registry::{GROUP, Registry, TypeRef};
use crate::value::{ParamValue, Plain};
use crate::{knob_fits, name};

/// A recipe, read and checked.
#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    pub id: String,
    pub version: u32,
    pub label: String,
    pub summary: String,
    pub tags: Vec<String>,
    pub authors: Vec<String>,
    pub licence: Option<String>,
    pub requires: Vec<TypeRef>,
    /// How many rounds an agent may tune knobs against the checks, 0 to 10.
    pub max_fix_rounds: u32,
    pub shot_types: Vec<String>,
    pub needs_slots: Vec<String>,
    pub hint: Option<String>,
    /// In file order.
    pub slots: Vec<(String, Slot)>,
    pub outputs: Vec<(String, Output)>,
    pub knobs: Vec<(String, RecipeKnob)>,
    pub looks: Vec<(String, RecipeLook)>,
    pub stages: Vec<Stage>,
    /// The nodes, by recipe key.
    pub nodes: BTreeMap<String, RecipeNode>,
    pub checks: Vec<Check>,
    pub guide: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub ty: PortType,
    pub optional: bool,
    pub label: String,
    pub tip: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    pub ty: PortType,
    /// `recipe_key:port`.
    pub from: Port,
}

/// A node's output: a recipe key and a port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Port {
    pub key: String,
    pub port: String,
}

impl Port {
    /// `key:port`, or `key` for its `out`.
    pub fn parse(s: &str) -> Self {
        match s.split_once(':') {
            Some((k, p)) => Self { key: k.to_string(), port: p.to_string() },
            None => Self { key: s.to_string(), port: "out".into() },
        }
    }
}

impl std::fmt::Display for Port {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.key, self.port)
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeKnob {
    pub label: String,
    #[serde(default)]
    pub term: Option<String>,
    #[serde(rename = "type")]
    pub ty: ParamType,
    #[serde(default)]
    pub range: Option<[f64; 2]>,
    #[serde(default)]
    pub unit: Option<String>,
    pub targets: Vec<KnobTarget>,
    /// An expression, evaluated when the recipe is applied with
    /// `first_pass: true`.
    #[serde(default)]
    pub first_pass: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KnobTarget {
    pub node: String,
    pub param: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecipeLook {
    pub label: String,
    /// Knob values, by knob.
    pub set: Vec<(String, Plain)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stage {
    pub id: String,
    pub label: String,
    pub nodes: Vec<String>,
}

/// One node of `graph.json`.
#[derive(Clone, Debug, PartialEq)]
pub struct RecipeNode {
    pub name: String,
    pub ty: TypeRef,
    pub pos: [f64; 2],
    pub inputs: BTreeMap<String, Option<Feed>>,
    pub params: BTreeMap<String, ParamValue>,
}

/// What feeds an input: another node's port, or a slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Feed {
    Node(Port),
    Slot(String),
}

impl Feed {
    fn parse(s: &str) -> Self {
        match s.strip_prefix("@slot:") {
            Some(slot) => Feed::Slot(slot.to_string()),
            None => Feed::Node(Port::parse(s)),
        }
    }
}

impl std::fmt::Display for Feed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Feed::Node(p) => write!(f, "{p}"),
            Feed::Slot(s) => write!(f, "@slot:{s}"),
        }
    }
}

/// One `[[check]]` of `checks.toml`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub id: String,
    pub label: String,
    pub measure: String,
    /// `recipe_key:port`, or `out` for the recipe's output.
    pub on: String,
    #[serde(default)]
    pub inside: Option<String>,
    #[serde(default)]
    pub compare: Option<Vec<String>>,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    pub severity: Severity,
    #[serde(default)]
    pub hint: Option<String>,
    #[serde(default)]
    pub fix: Option<Fix>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Info,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "info",
        }
    }
}

/// Which knob an agent may turn when a check fails, and which way.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fix {
    pub knob: String,
    pub direction: Direction,
    #[serde(default)]
    pub step: Option<f64>,
    #[serde(default)]
    pub target: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Up,
    Down,
    Toward,
}

/// The built-in measures a check may name (recipe-format.md, checks.toml).
pub const MEASURES: [&str; 13] = [
    "matte_holes",
    "matte_speckle",
    "screen_left",
    "matte_coverage",
    "temporal_edge_variance",
    "spill_residual",
    "negative_fraction",
    "nan_fraction",
    "clipped_fraction",
    "noise_ratio",
    "black_level_match",
    "frame_range_matches",
    "colour_space_matches",
];

/// The regions a check's `inside` or `compare` may name, besides
/// `matte:<key:port>` and `screen:<slot>`.
pub const REGIONS: [&str; 3] = ["core", "edge", "outside"];

/// The files of a recipe folder, as text.
#[derive(Clone, Debug, Default)]
pub struct Files {
    pub recipe: String,
    pub graph: String,
    pub checks: Option<String>,
    pub guide: Option<String>,
}

impl Files {
    /// Reads a recipe folder's files. Only `recipe.toml` and `graph.json`
    /// are needed.
    pub fn read(dir: &Path) -> Result<Self, String> {
        let read = |name: &str| std::fs::read_to_string(dir.join(name));
        let optional = |name: &str| match read(name) {
            Ok(t) => Ok(Some(t)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("Can't read {name}: {e}.")),
        };
        Ok(Self {
            recipe: read("recipe.toml").map_err(|e| format!("Can't read recipe.toml: {e}."))?,
            graph: read("graph.json").map_err(|e| format!("Can't read graph.json: {e}."))?,
            checks: optional("checks.toml")?,
            guide: optional("guide.md")?,
        })
    }
}

/// Every path inside a folder, checked: no `..`, no absolute paths and no
/// links, so a recipe can't reach outside its folder (Where recipes live).
pub fn check_folder(dir: &Path) -> Result<(), String> {
    fn walk(root: &Path, dir: &Path) -> Result<(), String> {
        let entries = std::fs::read_dir(dir).map_err(|e| format!("Can't read {}: {e}.", dir.display()))?;
        for e in entries {
            let e = e.map_err(|e| e.to_string())?;
            let meta = std::fs::symlink_metadata(e.path()).map_err(|e| e.to_string())?;
            let rel = e.path().strip_prefix(root).map(Path::to_path_buf).unwrap_or_default();
            if meta.file_type().is_symlink() {
                return Err(format!("{} is a link; a recipe holds only its own files.", rel.display()));
            }
            if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
                return Err(format!("{} leaves the recipe's folder.", rel.display()));
            }
            if meta.is_dir() {
                walk(root, &e.path())?;
            }
        }
        Ok(())
    }
    walk(dir, dir)
}

/// The `[recipe]` table and the rest of `recipe.toml`, as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Head {
    id: String,
    version: u32,
    label: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    authors: Vec<String>,
    #[serde(default)]
    licence: Option<String>,
    #[serde(default)]
    requires: Vec<String>,
    #[serde(default)]
    max_fix_rounds: Option<u32>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct MatchTable {
    #[serde(default)]
    shot_types: Vec<String>,
    #[serde(default)]
    needs_slots: Vec<String>,
    #[serde(default)]
    hint: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SlotTable {
    #[serde(rename = "type")]
    ty: String,
    label: String,
    #[serde(default)]
    tip: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OutputTable {
    #[serde(rename = "type")]
    ty: String,
    from: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LookTable {
    label: String,
    set: toml::Table,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChecksFile {
    #[serde(default)]
    check: Vec<Check>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GraphFile {
    format: String,
    version: u32,
    nodes: serde_json::Map<String, Json>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NodeEntry {
    name: String,
    #[serde(rename = "type")]
    ty: String,
    #[serde(default)]
    pos: [f64; 2],
    #[serde(default)]
    inputs: BTreeMap<String, Option<String>>,
    #[serde(default)]
    params: BTreeMap<String, ParamValue>,
}

/// The entries of a table, in file order, each read as `T`.
fn entries<T: serde::de::DeserializeOwned>(t: &toml::Table, key: &str) -> Result<Vec<(String, T)>, String> {
    let Some(v) = t.get(key) else { return Ok(Vec::new()) };
    let table = v.as_table().ok_or_else(|| format!("[{key}] is a table."))?;
    table
        .iter()
        .map(|(k, v)| {
            T::deserialize(v.clone()).map(|x| (k.clone(), x)).map_err(|e| format!("[{key}.{k}]: {}", e.message()))
        })
        .collect()
}

fn toml_plain(v: &toml::Value) -> Result<Plain, String> {
    serde_json::to_value(v)
        .map_err(|e| e.to_string())
        .and_then(|j| serde_json::from_value(j).map_err(|e| e.to_string()))
}

impl Recipe {
    /// Reads a recipe's files, without checking it against node types.
    pub fn parse(files: &Files) -> Result<Self, String> {
        let t: toml::Table =
            files.recipe.parse().map_err(|e: toml::de::Error| format!("recipe.toml: {}", e.message()))?;
        let known = ["recipe", "match", "slots", "outputs", "knobs", "looks", "stages"];
        if let Some(k) = t.keys().find(|k| !known.contains(&k.as_str())) {
            return Err(format!("recipe.toml has [{k}], which isn't part of a recipe."));
        }
        let head: Head = t
            .get("recipe")
            .ok_or("recipe.toml needs a [recipe] table.")?
            .clone()
            .try_into()
            .map_err(|e: toml::de::Error| format!("[recipe]: {}", e.message()))?;
        let matching: MatchTable = match t.get("match") {
            Some(v) => v.clone().try_into().map_err(|e: toml::de::Error| format!("[match]: {}", e.message()))?,
            None => MatchTable::default(),
        };
        let slots = entries::<SlotTable>(&t, "slots")?
            .into_iter()
            .map(|(k, s)| {
                let spec = InputSpec::from_str(&s.ty).map_err(|e| format!("[slots.{k}] type: {e}"))?;
                Ok((k, Slot { ty: spec.ty, optional: spec.optional, label: s.label, tip: s.tip }))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let outputs = entries::<OutputTable>(&t, "outputs")?
            .into_iter()
            .map(|(k, o)| {
                let ty = PortType::from_str(&o.ty).map_err(|e| format!("[outputs.{k}] type: {e}"))?;
                Ok((k, Output { ty, from: Port::parse(&o.from) }))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let knobs = entries::<RecipeKnob>(&t, "knobs")?;
        let looks = entries::<LookTable>(&t, "looks")?
            .into_iter()
            .map(|(k, l)| {
                let set =
                    l.set.iter().map(|(n, v)| toml_plain(v).map(|p| (n.clone(), p))).collect::<Result<Vec<_>, _>>()?;
                Ok((k, RecipeLook { label: l.label, set }))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let stages: Vec<Stage> = match t.get("stages") {
            Some(v) => v.clone().try_into().map_err(|e: toml::de::Error| format!("[[stages]]: {}", e.message()))?,
            None => Vec::new(),
        };

        let g: GraphFile = serde_json::from_str(&files.graph).map_err(|e| format!("graph.json: {e}"))?;
        if g.format != "protostar.recipe-graph" || g.version != 1 {
            return Err(format!(
                "graph.json is {} version {}; this build reads protostar.recipe-graph 1.",
                g.format, g.version
            ));
        }
        let mut nodes = BTreeMap::new();
        for (key, v) in g.nodes {
            let e: NodeEntry = serde_json::from_value(v).map_err(|e| format!("graph.json node {key}: {e}"))?;
            let ty = TypeRef::from_str(&e.ty).map_err(|e| format!("graph.json node {key}: {e}"))?;
            let inputs = e.inputs.into_iter().map(|(i, s)| (i, s.as_deref().map(Feed::parse))).collect();
            nodes.insert(key, RecipeNode { name: e.name, ty, pos: e.pos, inputs, params: e.params });
        }

        let checks = match &files.checks {
            Some(text) => {
                let c: ChecksFile = toml::from_str(text).map_err(|e| format!("checks.toml: {}", e.message()))?;
                c.check
            }
            None => Vec::new(),
        };
        let requires = head
            .requires
            .iter()
            .map(|r| TypeRef::from_str(r).map_err(|e| format!("[recipe] requires {r}: {e}")))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            id: head.id,
            version: head.version,
            label: head.label,
            summary: head.summary,
            tags: head.tags,
            authors: head.authors,
            licence: head.licence,
            requires,
            max_fix_rounds: head.max_fix_rounds.unwrap_or(5),
            shot_types: matching.shot_types,
            needs_slots: matching.needs_slots,
            hint: matching.hint,
            slots,
            outputs,
            knobs,
            looks,
            stages,
            nodes,
            checks,
            guide: files.guide.clone(),
        })
    }

    /// Reads and checks a recipe against the node types of `reg`.
    pub fn load(files: &Files, reg: &Registry) -> Result<Self, Vec<String>> {
        let r = Self::parse(files).map_err(|e| vec![e])?;
        let problems = r.validate(reg);
        if problems.is_empty() { Ok(r) } else { Err(problems) }
    }

    pub fn slot(&self, name: &str) -> Option<&Slot> {
        self.slots.iter().find(|(n, _)| n == name).map(|(_, s)| s)
    }

    pub fn knob(&self, name: &str) -> Option<&RecipeKnob> {
        self.knobs.iter().find(|(n, _)| n == name).map(|(_, k)| k)
    }

    /// The type of a recipe node's output, if the node and port exist.
    pub fn output_type(&self, reg: &Registry, port: &Port) -> Option<PortType> {
        self.output_type_depth(reg, port, 0)
    }

    fn output_type_depth(&self, reg: &Registry, port: &Port, depth: usize) -> Option<PortType> {
        let node = self.nodes.get(&port.key)?;
        let m = reg.get(&node.ty)?;
        match m.output(&port.port)? {
            OutputSpec::Fixed(t) => Some(*t),
            OutputSpec::Same(input) if depth < 64 => match node.inputs.get(input).cloned().flatten() {
                Some(Feed::Node(p)) => self.output_type_depth(reg, &p, depth + 1),
                Some(Feed::Slot(s)) => self.slot(&s).map(|s| s.ty),
                None => m.input(input).map(|i| i.ty),
            },
            OutputSpec::Same(_) => None,
        }
    }

    /// Everything wrong with the recipe against the node types of `reg`,
    /// as the recipe format's Validation lists it; empty when it is sound.
    pub fn validate(&self, reg: &Registry) -> Vec<String> {
        let mut out = Vec::new();
        let mut p = |s: String| out.push(s);
        if !crate::manifest::is_type_id(&self.id) {
            p(format!("{:?} isn't a recipe id: use namespace.name, such as protostar.green-screen-key.", self.id));
        }
        if self.max_fix_rounds > 10 {
            p(format!("max_fix_rounds is {}; it is 0 to 10.", self.max_fix_rounds));
        }
        for r in &self.requires {
            if reg.get(r).is_none() {
                p(format!("It needs the node type {r}, which isn't installed."));
            }
        }
        for s in &self.needs_slots {
            if self.slot(s).is_none() {
                p(format!("[match] needs_slots names {s}, which isn't a slot."));
            }
        }
        if self.nodes.is_empty() {
            p("graph.json has no nodes.".into());
        }
        let mut names = BTreeSet::new();
        for (key, node) in &self.nodes {
            if let Err(e) = name::check(&node.name) {
                p(format!("{key}'s name: {}", e.message));
            }
            if !names.insert(node.name.clone()) {
                p(format!("Two nodes are called {}.", node.name));
            }
            let Some(m) = reg.get(&node.ty) else {
                p(format!("{key} is a {}, which isn't installed.", node.ty));
                continue;
            };
            if !self.requires.contains(&node.ty) && !self.requires.is_empty() {
                p(format!("{key} is a {}, which [recipe] requires doesn't list.", node.ty));
            }
            for (input, feed) in &node.inputs {
                let Some(spec) = m.input(input) else {
                    p(format!("{key} has no input called {input}."));
                    continue;
                };
                let from = match feed {
                    None => continue,
                    Some(Feed::Slot(s)) => match self.slot(s) {
                        Some(slot) => Some(slot.ty),
                        None => {
                            p(format!("{key}.{input} reads the slot {s}, which the recipe doesn't have."));
                            continue;
                        }
                    },
                    Some(Feed::Node(port)) => {
                        if !self.nodes.contains_key(&port.key) {
                            p(format!("{key}.{input} reads {port}, but there is no node {}.", port.key));
                            continue;
                        }
                        let t = self.output_type(reg, port);
                        if t.is_none() {
                            p(format!("{key}.{input} reads {port}, which has no such output."));
                            continue;
                        }
                        t
                    }
                };
                if let Some(from) = from
                    && !spec.ty.accepts(from)
                {
                    p(format!(
                        "{key}.{input} takes {}; {} is {}.",
                        spec.ty.accepted_in_words(),
                        feed.clone().unwrap(),
                        from.with_article()
                    ));
                }
            }
            for (param, value) in &node.params {
                match m.param(param) {
                    None => p(format!("{key} has no parameter called {param}.")),
                    Some(spec) => {
                        if let Err(e) = spec.check_value(value) {
                            p(format!("{key}.{param}: {}", e.0));
                        }
                    }
                }
            }
        }
        if let Some(k) = self.cycle() {
            p(format!("The graph loops through {k}."));
        }
        self.expression_problems(reg).into_iter().for_each(&mut p);
        let mut staged: BTreeMap<&str, usize> = BTreeMap::new();
        for s in &self.stages {
            for n in &s.nodes {
                *staged.entry(n.as_str()).or_default() += 1;
                if !self.nodes.contains_key(n) {
                    p(format!("Stage {} lists {n}, which isn't a node.", s.id));
                }
            }
        }
        if !self.stages.is_empty() {
            for key in self.nodes.keys() {
                match staged.get(key.as_str()) {
                    None => p(format!("{key} isn't in a stage.")),
                    Some(n) if *n > 1 => p(format!("{key} is in {n} stages; a node is in one.")),
                    _ => {}
                }
            }
        }
        for (name, o) in &self.outputs {
            match self.output_type(reg, &o.from) {
                None => p(format!("[outputs.{name}] comes from {}, which doesn't exist.", o.from)),
                Some(t) if !o.ty.accepts(t) => {
                    p(format!("[outputs.{name}] is {}, but {} is {}.", o.ty.with_article(), o.from, t.with_article()))
                }
                _ => {}
            }
        }
        if !self.outputs.iter().any(|(n, _)| n == "out") && !self.outputs.is_empty() {
            p("A recipe's main output is called out.".into());
        }
        for (name, k) in &self.knobs {
            if k.targets.is_empty() {
                p(format!("[knobs.{name}] has no targets."));
            }
            for t in &k.targets {
                let spec = self.nodes.get(&t.node).and_then(|n| reg.get(&n.ty)).and_then(|m| m.param(&t.param));
                match spec {
                    None => p(format!("[knobs.{name}] targets {}.{}, which doesn't exist.", t.node, t.param)),
                    Some(s) if !knob_fits(k.ty, s.ty) => {
                        p(format!("[knobs.{name}] is a {}, but {}.{} is a {}.", k.ty, t.node, t.param, s.ty));
                    }
                    _ => {}
                }
            }
        }
        for (name, l) in &self.looks {
            for (knob, _) in &l.set {
                if self.knob(knob).is_none() {
                    p(format!("[looks.{name}] sets {knob}, which isn't a knob."));
                }
            }
        }
        let mut ids = BTreeSet::new();
        for c in &self.checks {
            if !ids.insert(c.id.as_str()) {
                p(format!("Two checks are called {}.", c.id));
            }
            if !MEASURES.contains(&c.measure.as_str()) {
                p(format!("Check {} measures {}, which isn't a built-in measure.", c.id, c.measure));
            }
            if c.on != "out" && self.output_type(reg, &Port::parse(&c.on)).is_none() {
                p(format!("Check {} is on {}, which doesn't exist.", c.id, c.on));
            }
            for region in c.inside.iter().chain(c.compare.iter().flatten()) {
                let ok = REGIONS.contains(&region.as_str())
                    || region.strip_prefix("matte:").is_some_and(|m| self.output_type(reg, &Port::parse(m)).is_some())
                    || region.strip_prefix("screen:").is_some_and(|s| self.slot(s).is_some());
                if !ok {
                    p(format!(
                        "Check {} names the region {region}: use core, edge, outside, matte:<key:port> or screen:<slot>.",
                        c.id
                    ));
                }
            }
            if let Some(f) = &c.fix
                && self.knob(&f.knob).is_none()
            {
                p(format!("Check {} fixes with the knob {}, which isn't a knob.", c.id, f.knob));
            }
        }
        out
    }

    /// What is wrong with the nodes' expressions: they are worked out in a
    /// comp that holds only this recipe's group, so one that reads anything
    /// outside it is found too.
    fn expression_problems(&self, reg: &Registry) -> Vec<String> {
        if !self.nodes.values().any(|n| n.params.values().any(ParamValue::has_expr)) {
            return Vec::new();
        }
        let mut comp = Comp::with_seed(0);
        let build = |comp: &mut Comp| -> crate::error::Result<(Id, BTreeMap<&str, Id>)> {
            let g = comp.add_node(reg, Level::Root, &TypeRef::new(GROUP, 1), None)?;
            let mut ids = BTreeMap::new();
            for (key, n) in &self.nodes {
                ids.insert(key.as_str(), comp.add_node(reg, Level::In(g), &n.ty, Some(&n.name))?);
            }
            for (name, k) in &self.knobs {
                let target =
                    |t: &KnobTarget| ids.get(t.node.as_str()).map(|id| Target { node: *id, param: t.param.clone() });
                let targets = k.targets.iter().filter_map(target).collect();
                comp.add_knob(reg, g, Knob { name: name.clone(), label: k.label.clone(), ty: k.ty, targets })?;
            }
            Ok((g, ids))
        };
        // What stops it being built is a problem already listed.
        let Ok((g, ids)) = build(&mut comp) else { return Vec::new() };
        let mut out = Vec::new();
        for (key, n) in &self.nodes {
            // What else is wrong with the parameters is listed already.
            let known = |p: &str| reg.get(&n.ty).is_some_and(|m| m.param(p).is_some());
            for (param, v) in n.params.iter().filter(|(p, v)| v.has_expr() && known(p)) {
                if let Err(e) = comp.set_param(reg, ids[key.as_str()], param, v.clone()) {
                    out.push(format!("{key}.{param}: {}", e.message));
                }
            }
        }
        if out.is_empty() {
            for (id, param) in comp.expressions(Some(g)) {
                if let Err(e) = comp.check_expr(reg, id, &param) {
                    out.push(format!("An expression in graph.json: {}", e.message));
                }
            }
        }
        out
    }

    /// A node on a loop in the graph, if there is one.
    fn cycle(&self) -> Option<String> {
        let mut pending: BTreeMap<&str, usize> = self
            .nodes
            .iter()
            .map(|(k, n)| {
                let deps = n
                    .inputs
                    .values()
                    .flatten()
                    .filter(|f| matches!(f, Feed::Node(p) if self.nodes.contains_key(&p.key)));
                (k.as_str(), deps.count())
            })
            .collect();
        let mut ready: Vec<&str> = pending.iter().filter(|(_, n)| **n == 0).map(|(k, _)| *k).collect();
        while let Some(done) = ready.pop() {
            pending.remove(done);
            for (k, n) in &self.nodes {
                let uses = n.inputs.values().flatten().filter(|f| matches!(f, Feed::Node(p) if p.key == done)).count();
                if uses > 0
                    && let Some(c) = pending.get_mut(k.as_str())
                {
                    *c -= uses;
                    if *c == 0 {
                        ready.push(k);
                    }
                }
            }
        }
        pending.keys().next().map(|k| (*k).to_string())
    }

    /// The guide's section for `anchor` (`before`, `handoff` or a stage
    /// id), or the introduction for `None`: the markdown under a heading
    /// ending `{#anchor}`, up to the next `##`.
    pub fn guide_section(&self, anchor: Option<&str>) -> Option<String> {
        let guide = self.guide.as_ref()?;
        let lines: Vec<&str> = guide.lines().collect();
        let start = match anchor {
            None => 0,
            Some(a) => {
                let tag = format!("{{#{a}}}");
                lines.iter().position(|l| l.starts_with("## ") && l.trim_end().ends_with(&tag))?
            }
        };
        let end =
            lines.iter().skip(start + 1).position(|l| l.starts_with("## ")).map_or(lines.len(), |n| start + 1 + n);
        Some(lines[start..end].join("\n").trim().to_string())
    }
}
