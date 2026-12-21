// SPDX-License-Identifier: MIT OR Apache-2.0
//! The recipes a session can apply, and laying one out in a comp
//! (recipe-format.md, Applying a recipe; Where recipes live).
//!
//! Recipes come from three places, a later one winning for the same id:
//! the built-in recipes compiled in from `ProtoStar/recipes`, the user's
//! recipes folder, and folders named on `PROTOSTAR_RECIPE_PATH` or by the
//! session (a project's `recipes` folder among them). A recipe that fails
//! validation is listed with its problems and can't be applied.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use protostar_graph::recipe::{Feed, Files, Recipe};
use protostar_graph::registry::{GROUP, INPUT, OUTPUT};
use protostar_graph::{
    Comp, ErrorCode, Id, Knob, Level, Look, LookValue, ModelError, ParamValue, Plain, RecipeRef, Registry, Result,
    Source, Target, TypeRef, knob_fits,
};
use serde_json::{Value as Json, json};

use crate::analysis::Ask;
use crate::apply::{Applied, set_knob};
use crate::request::{RecipeApply, SetValue};

fn err(code: ErrorCode, message: impl Into<String>) -> ModelError {
    ModelError::new(code, message)
}

/// A built-in recipe's files, compiled in.
struct Builtin {
    folder: &'static str,
    files: fn() -> Files,
}

macro_rules! builtin {
    ($folder:literal) => {
        Builtin {
            folder: $folder,
            files: || Files {
                recipe: include_str!(concat!("../../../recipes/", $folder, "/recipe.toml")).into(),
                graph: include_str!(concat!("../../../recipes/", $folder, "/graph.json")).into(),
                checks: Some(include_str!(concat!("../../../recipes/", $folder, "/checks.toml")).into()),
                guide: Some(include_str!(concat!("../../../recipes/", $folder, "/guide.md")).into()),
            },
        }
    };
}

const BUILTINS: &[Builtin] = &[builtin!("green-screen-key"), builtin!("cg-over-plate"), builtin!("finishing-look")];

/// Where a recipe came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Builtin,
    User,
    Path,
}

impl Origin {
    fn as_str(self) -> &'static str {
        match self {
            Origin::Builtin => "built-in",
            Origin::User => "user",
            Origin::Path => "path",
        }
    }
}

/// One recipe the session knows, or one that failed to load.
#[derive(Clone, Debug)]
pub struct Listed {
    pub id: String,
    pub from: Origin,
    pub folder: Option<PathBuf>,
    pub recipe: std::result::Result<Recipe, Vec<String>>,
}

/// Every recipe a session can see.
#[derive(Clone, Debug, Default)]
pub struct Library {
    pub recipes: Vec<Listed>,
}

/// The user's recipes folder: `%APPDATA%\protostar\recipes`, or
/// `~/.config/protostar/recipes` elsewhere.
fn user_folder() -> Option<PathBuf> {
    if let Some(a) = std::env::var_os("APPDATA") {
        return Some(PathBuf::from(a).join("protostar").join("recipes"));
    }
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config").join("protostar").join("recipes"))
}

/// The built-in recipe folder in the source tree, for its examples.
#[must_use]
pub fn builtin_folder(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../recipes").join(name)
}

impl Library {
    /// The built-in recipes, the user's, and those in `extra` folders and
    /// on `PROTOSTAR_RECIPE_PATH`, each folder of recipes searched one deep.
    pub fn load(reg: &Registry, extra: &[PathBuf]) -> Self {
        let mut lib = Library::default();
        for b in BUILTINS {
            let files = (b.files)();
            lib.add(reg, &files, Origin::Builtin, Some(builtin_folder(b.folder)));
        }
        if let Some(u) = user_folder() {
            lib.add_folder(reg, &u, Origin::User);
        }
        let mut dirs: Vec<PathBuf> = extra.to_vec();
        if let Some(p) = std::env::var_os("PROTOSTAR_RECIPE_PATH") {
            dirs.extend(std::env::split_paths(&p));
        }
        for d in dirs {
            lib.add_folder(reg, &d, Origin::Path);
        }
        lib
    }

    /// Adds every recipe folder in `dir`, or `dir` itself if it is one.
    pub fn add_folder(&mut self, reg: &Registry, dir: &Path, from: Origin) {
        if dir.join("recipe.toml").is_file() {
            self.add_dir(reg, dir, from);
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let mut dirs: Vec<PathBuf> =
            entries.flatten().map(|e| e.path()).filter(|p| p.join("recipe.toml").is_file()).collect();
        dirs.sort();
        for d in dirs {
            self.add_dir(reg, &d, from);
        }
    }

    fn add_dir(&mut self, reg: &Registry, dir: &Path, from: Origin) {
        let checked = protostar_graph::recipe::check_folder(dir).and_then(|()| Files::read(dir));
        match checked {
            Ok(files) => self.add(reg, &files, from, Some(dir.to_path_buf())),
            Err(e) => self.recipes.push(Listed {
                id: dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                from,
                folder: Some(dir.to_path_buf()),
                recipe: Err(vec![e]),
            }),
        }
    }

    fn add(&mut self, reg: &Registry, files: &Files, from: Origin, folder: Option<PathBuf>) {
        let recipe = Recipe::load(files, reg).and_then(|r| {
            let problems = check_first_passes(&r);
            if problems.is_empty() { Ok(r) } else { Err(problems) }
        });
        let id = match &recipe {
            Ok(r) => r.id.clone(),
            Err(_) => Recipe::parse(files).map(|r| r.id).unwrap_or_else(|_| {
                folder
                    .as_ref()
                    .and_then(|f| f.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            }),
        };
        // A later place wins for the same id.
        self.recipes.retain(|l| l.id != id);
        self.recipes.push(Listed { id, from, folder, recipe });
    }

    /// The recipes that loaded, in order.
    pub fn usable(&self) -> impl Iterator<Item = &Recipe> {
        self.recipes.iter().filter_map(|l| l.recipe.as_ref().ok())
    }

    /// The recipe `id`, ready to apply.
    pub fn get(&self, id: &str) -> Result<(&Recipe, Option<&Path>)> {
        let l = self.recipes.iter().find(|l| l.id == id).ok_or_else(|| {
            err(ErrorCode::UnknownId, format!("There is no recipe {id}.")).hint("recipe.list lists them.")
        })?;
        match &l.recipe {
            Ok(r) => Ok((r, l.folder.as_deref())),
            Err(problems) => {
                Err(err(ErrorCode::InvalidValue, format!("The recipe {id} can't be applied: {}", problems.join(" "))))
            }
        }
    }

    /// What `recipe.list` returns.
    pub fn list_json(&self) -> Json {
        let items: Vec<Json> = self
            .recipes
            .iter()
            .map(|l| match &l.recipe {
                Ok(r) => json!({
                    "id": r.id, "version": r.version, "label": r.label, "summary": r.summary,
                    "tags": r.tags, "shot_types": r.shot_types, "hint": r.hint,
                    "from": l.from.as_str(), "reviewed": l.from == Origin::Builtin,
                    "slots": r.slots.iter().map(|(n, s)| json!({
                        "name": n, "type": s.ty.as_str(), "optional": s.optional, "label": s.label, "tip": s.tip,
                    })).collect::<Vec<_>>(),
                    "outputs": r.outputs.iter().map(|(n, o)| json!({ "name": n, "type": o.ty.as_str() })).collect::<Vec<_>>(),
                    "knobs": r.knobs.iter().map(|(n, k)| json!({
                        "name": n, "label": k.label, "term": k.term, "type": k.ty.as_str(), "range": k.range,
                        "unit": k.unit, "first_pass": k.first_pass,
                    })).collect::<Vec<_>>(),
                    "looks": r.looks.iter().map(|(n, l)| json!({ "name": n, "label": l.label })).collect::<Vec<_>>(),
                    "stages": r.stages.iter().map(|s| json!({ "id": s.id, "label": s.label })).collect::<Vec<_>>(),
                    "checks": r.checks.iter().map(|c| json!({ "id": c.id, "label": c.label, "severity": c.severity.as_str() })).collect::<Vec<_>>(),
                }),
                Err(problems) => json!({
                    "id": l.id, "from": l.from.as_str(), "reviewed": false, "problems": problems,
                    "folder": l.folder.as_ref().map(|f| f.to_string_lossy().replace('\\', "/")),
                }),
            })
            .collect();
        json!({ "recipes": items })
    }
}

/// A recipe ready to lay out: the recipe, the request, and the knob values
/// the first pass measured.
#[derive(Debug)]
pub struct Plan<'a> {
    pub recipe: &'a Recipe,
    pub args: &'a RecipeApply,
    pub first_pass: BTreeMap<String, Plain>,
}

/// The group's name from the recipe's id: `green-screen-key` becomes
/// `GreenScreenKey`.
fn group_name(id: &str) -> String {
    let last = id.rsplit('.').next().unwrap_or(id);
    last.split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
        })
        .collect()
}

/// A free name at `level` from `stem`: the stem itself, then `stem2`, …
fn free_name(comp: &Comp, level: Level, stem: &str) -> Result<String> {
    let g = comp.graph_at(level)?;
    let taken = |n: &str| g.nodes.values().any(|x| x.name == n);
    Ok(std::iter::once(stem.to_string())
        .chain((2u32..).map(|i| format!("{stem}{i}")))
        .find(|n| !taken(n))
        .unwrap_or_default())
}

/// Lays `plan` out in `comp` as one change (recipe-format.md, Applying a
/// recipe).
pub fn apply(comp: &mut Comp, reg: &Registry, plan: &Plan<'_>) -> Result<Applied> {
    let (r, a) = (plan.recipe, plan.args);
    // 1. Every required node type and slot is there, and each slot's source
    //    is a node at the top of the comp with an output of a fitting type.
    for t in &r.requires {
        if reg.get(t).is_none() {
            return Err(err(
                ErrorCode::UnknownType,
                format!("{} needs the node type {t}, which isn't installed.", r.id),
            ));
        }
    }
    for name in a.slots.keys() {
        if r.slot(name).is_none() {
            let names: Vec<&str> = r.slots.iter().map(|(n, _)| n.as_str()).collect();
            return Err(err(
                ErrorCode::InvalidValue,
                format!("{} has no slot {name}; its slots are {}.", r.id, names.join(", ")),
            ));
        }
    }
    for (name, slot) in &r.slots {
        let Some(src) = a.slots.get(name) else {
            if slot.optional {
                continue;
            }
            return Err(err(ErrorCode::InvalidValue, format!("{} needs its {name} slot ({}).", r.id, slot.label))
                .hint(format!("Give slots.{name} the id of the node that gives it.")));
        };
        let node = src.node();
        if comp.level_of(node) != Some(Level::Root) {
            return Err(err(
                ErrorCode::UnknownNode,
                format!("The {name} slot's source {node} isn't a node at the top of the comp."),
            ));
        }
        let ty = comp.ports(reg, node)?.output(src.port()).ok_or_else(|| {
            err(ErrorCode::InvalidValue, format!("{} has no output called {}.", comp.label(node), src.port()))
        })?;
        if !slot.ty.accepts(ty) {
            return Err(err(
                ErrorCode::PortTypeMismatch,
                format!(
                    "The {name} slot takes {}; {}.{} is {}.",
                    slot.ty.accepted_in_words(),
                    comp.label(node),
                    src.port(),
                    ty.with_article()
                ),
            ));
        }
    }
    for k in a.knobs.iter().flat_map(|k| k.keys()).chain(plan.first_pass.keys()) {
        if r.knob(k).is_none() {
            return Err(err(ErrorCode::InvalidValue, format!("{} has no knob {k}.", r.id)));
        }
    }
    if let Some(l) = &a.look
        && !r.looks.iter().any(|(n, _)| n == l)
    {
        return Err(err(ErrorCode::InvalidValue, format!("{} has no look {l}.", r.id)));
    }

    let as_group = a.as_group.unwrap_or(true);
    let pos = a.pos.unwrap_or_else(|| {
        let right = a.slots.values().filter_map(|s| comp.node(s.node())).map(|n| n.pos[0]).fold(f64::MIN, f64::max);
        let top = a.slots.values().filter_map(|s| comp.node(s.node())).map(|n| n.pos[1]).fold(f64::MAX, f64::min);
        if right == f64::MIN { [0.0, 0.0] } else { [right + 240.0, top] }
    });

    // 2. The group, with an Input for each slot and an Output for each output.
    let (level, group) = if as_group {
        let name = free_name(comp, Level::Root, &group_name(&r.id))?;
        let g = comp.add_node(reg, Level::Root, &TypeRef::new(GROUP, 1), Some(&name))?;
        comp.move_node(g, pos)?;
        (Level::In(g), Some(g))
    } else {
        (Level::Root, None)
    };
    let origin = if as_group { [0.0, 0.0] } else { pos };
    let mut slot_nodes: BTreeMap<String, Source> = BTreeMap::new();
    for (i, (name, slot)) in r.slots.iter().enumerate() {
        match group {
            Some(_) => {
                if slot.optional && !a.slots.contains_key(name) {
                    // An optional slot left empty is still an input of the
                    // group, for connecting later.
                }
                let id = comp.add_node(reg, level, &TypeRef::new(INPUT, 1), Some(name))?;
                comp.set_param(reg, id, "type", ParamValue::Const(Plain::Str(slot.ty.as_str().into())))?;
                comp.set_param(reg, id, "optional", ParamValue::Const(Plain::Bool(slot.optional)))?;
                comp.move_node(id, [-240.0, 160.0 * i as f64])?;
                if let Some(n) = comp.node_mut(id) {
                    n.recipe_key = Some(name.clone());
                }
                slot_nodes.insert(name.clone(), Source::out(id));
            }
            None => {
                if let Some(src) = a.slots.get(name) {
                    slot_nodes.insert(name.clone(), Source { node: src.node(), port: src.port().into() });
                }
            }
        }
    }

    // 3. The nodes, with new ids, each keeping its recipe key.
    let mut ids: BTreeMap<String, Id> = BTreeMap::new();
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    for (key, n) in &r.nodes {
        let name = free_name(comp, level, &n.name)?;
        names.insert(n.name.clone(), name.clone());
        let id = comp.add_node(reg, level, &n.ty, Some(&name))?;
        comp.move_node(id, [origin[0] + n.pos[0], origin[1] + n.pos[1]])?;
        if let Some(node) = comp.node_mut(id) {
            node.recipe_key = Some(key.clone());
        }
        ids.insert(key.clone(), id);
    }
    // Expressions name nodes by the recipe's names, which may be taken here.
    for (key, n) in &r.nodes {
        for (p, v) in &n.params {
            let v = v.with_text(&|t| protostar_graph::links::renamed(t, &|name| names.get(name).cloned()));
            comp.set_param(reg, ids[key], p, v)?;
        }
    }
    for (key, n) in &r.nodes {
        for (input, feed) in &n.inputs {
            let src = match feed {
                None => continue,
                Some(Feed::Node(p)) => Source { node: ids[&p.key], port: p.port.clone() },
                Some(Feed::Slot(s)) => match slot_nodes.get(s) {
                    Some(src) => src.clone(),
                    None => continue,
                },
            };
            comp.connect(reg, ids[key], input, src)?;
        }
    }
    let Some(g) = group else {
        for (key, n) in &r.nodes {
            for p in n.params.keys() {
                comp.check_expr(reg, ids[key], p).map_err(|e| {
                    e.hint("Apply it as a group: without one, its expressions have no knobs or slots to read.")
                })?;
            }
        }
        return Ok(Applied { result: Some(json!({ "group": null, "nodes": ids })), warnings: Vec::new() });
    };

    let right = r.nodes.values().map(|n| n.pos[0]).fold(0.0, f64::max) + 240.0;
    for (i, (name, o)) in r.outputs.iter().enumerate() {
        let id = comp.add_node(
            reg,
            level,
            &TypeRef::new(OUTPUT, 1),
            Some(&free_name(comp, level, &format!("Output_{name}"))?),
        )?;
        comp.set_param(reg, id, "port", ParamValue::Const(Plain::Str(name.clone())))?;
        comp.set_param(reg, id, "type", ParamValue::Const(Plain::Str(o.ty.as_str().into())))?;
        comp.move_node(id, [right, 160.0 * i as f64])?;
        comp.connect(reg, id, "in", Source { node: ids[&o.from.key], port: o.from.port.clone() })?;
    }
    for (name, src) in &a.slots {
        comp.connect(reg, g, name, Source { node: src.node(), port: src.port().into() })?;
    }

    // 4. Knobs and looks on the group, by node id, and the recipe it came from.
    for (name, k) in &r.knobs {
        let targets = k.targets.iter().map(|t| Target { node: ids[&t.node], param: t.param.clone() }).collect();
        comp.add_knob(reg, g, Knob { name: name.clone(), label: k.label.clone(), ty: k.ty, targets })?;
    }
    for (name, l) in &r.looks {
        let mut set = Vec::new();
        for (knob, v) in &l.set {
            let k = r.knob(knob).ok_or_else(|| err(ErrorCode::InvalidValue, format!("No knob {knob}.")))?;
            for t in &k.targets {
                let id = ids[&t.node];
                let ty = comp.manifest(reg, id)?.param(&t.param).map(|s| s.ty).unwrap_or(k.ty);
                let value = if knob_fits(k.ty, ty) && k.ty != ty {
                    Plain::List(vec![v.clone(); ty.components().unwrap_or(1)])
                } else {
                    v.clone()
                };
                set.push(LookValue { node: id, param: t.param.clone(), value: ParamValue::Const(value) });
            }
        }
        comp.add_look(reg, g, Look { name: name.clone(), set })?;
    }
    if let Some(n) = comp.node_mut(g) {
        n.recipe = Some(RecipeRef { id: r.id.clone(), version: r.version });
    }

    // 5. The look, then the first pass, then the knobs given.
    if let Some(l) = &a.look {
        comp.apply_look(reg, g, l)?;
    }
    let knob = |comp: &Comp, name: &str| -> Result<Knob> {
        crate::apply::knob_of(comp, g, name).ok_or_else(|| err(ErrorCode::InvalidValue, format!("No knob {name}.")))
    };
    let given = a.knobs.clone().unwrap_or_default();
    for (name, v) in plan.first_pass.iter().filter(|(n, _)| !given.contains_key(*n)).chain(given.iter()) {
        let k = knob(comp, name)?;
        set_knob(comp, reg, (g, &k), &SetValue::Plain(v.clone()), None)?;
    }
    for (id, param) in comp.expressions(Some(g)) {
        comp.check_expr(reg, id, &param)?;
    }
    Ok(Applied {
        result: Some(json!({ "group": g, "nodes": ids, "first_pass": plan.first_pass })),
        warnings: Vec::new(),
    })
}

/// A first-pass result as a knob of type `ty` takes it.
pub fn knob_value(v: &crate::first_pass::Val, ty: protostar_graph::ParamType, knob: &str) -> Result<Plain> {
    use crate::first_pass::Val;
    use protostar_graph::ParamType as T;
    let bad = |what: &str| {
        err(ErrorCode::InvalidValue, format!("The first pass of {knob} gave {what}, but {knob} is a {ty}."))
    };
    match (v, ty) {
        (Val::Num(n), T::Float) => Ok(Plain::Float(*n)),
        (Val::Num(n), T::Int) => Ok(Plain::Int(n.round() as i64)),
        (Val::List(l), T::Colour) if l.len() == 3 || l.len() == 4 => {
            let mut c = l.clone();
            c.resize(4, 1.0);
            Ok(Plain::List(c.into_iter().map(Plain::Float).collect()))
        }
        (Val::List(l), t) if t.components() == Some(l.len()) => {
            Ok(Plain::List(l.iter().map(|x| Plain::Float(*x)).collect()))
        }
        (Val::Text(t), T::String) => Ok(Plain::Str(t.clone())),
        (Val::Num(_), _) => Err(bad("a number")),
        (Val::List(l), _) => Err(bad(&format!("a list of {}", l.len()))),
        (v @ (Val::Slot(_) | Val::Text(_)), _) => Err(bad(&v.describe())),
    }
}

/// The first-pass values of `recipe`'s knobs, from its expressions;
/// `measure` answers analysis functions for a slot. A knob whose expression
/// gives no text, as `layers` does when no layer fits, keeps its default.
pub fn first_pass(
    recipe: &Recipe,
    measure: &mut dyn FnMut(&str, &str, &Ask) -> std::result::Result<crate::first_pass::Val, String>,
) -> Result<BTreeMap<String, Plain>> {
    let mut out = BTreeMap::new();
    for (name, k) in &recipe.knobs {
        let Some(expr) = &k.first_pass else { continue };
        let v = crate::first_pass::eval(expr, &mut |f, args| {
            let (slot, ask) = Ask::of(f, args)?;
            measure(f, &slot, &ask)
        })
        .map_err(|e| err(ErrorCode::InvalidValue, format!("The first pass of {name} ({expr}) failed: {e}.")))?;
        if v == crate::first_pass::Val::Text(String::new()) {
            continue;
        }
        let mut p = knob_value(&v, k.ty, name)?;
        if let (Some([lo, hi]), Plain::Float(x)) = (k.range, &p) {
            p = Plain::Float(x.clamp(lo, hi));
        }
        out.insert(name.clone(), p);
    }
    Ok(out)
}

/// Each knob's `first_pass`, run with stand-in measurements: it must parse,
/// call only built-in functions, and give them the recipe's slots.
pub fn check_first_passes(recipe: &Recipe) -> Vec<String> {
    use crate::first_pass::Val;
    let mut problems = Vec::new();
    for (name, k) in &recipe.knobs {
        let Some(expr) = &k.first_pass else { continue };
        let checked = crate::first_pass::eval(expr, &mut |f, args| {
            let (slot, ask) = Ask::of(f, args)?;
            if recipe.slot(&slot).is_none() {
                return Err(format!("{slot} isn't a slot of this recipe"));
            }
            Ok(match (f, ask) {
                ("screen_colour", _) => Val::List(vec![0.5; 4]),
                ("noise_level", _) => Val::List(vec![0.5; 3]),
                ("layers", Ask::Word(w)) => Val::Text(w),
                ("frame_range", Ask::Word(w)) => crate::analysis::frame_range(None, [1001, 1100], &w),
                _ => Val::Num(0.5),
            })
        });
        let fits = checked.and_then(|v| knob_value(&v, k.ty, name).map_err(|e| e.message));
        if let Err(e) = fits {
            problems.push(format!("[knobs.{name}] first_pass ({expr}): {}.", e.trim_end_matches('.')));
        }
    }
    problems
}

/// A recipe key from a node name: `KeyCore` becomes `key_core`.
fn key_of(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 && !out.ends_with('_') {
            out.push('_');
        }
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    out.trim_matches('_').to_string()
}

fn toml_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

/// `recipe.save`: writes a recipe folder from group `g` (recipe-format.md,
/// Save as recipe). Keys come from the nodes' recipe keys or names; every
/// node goes in one stage; `checks.toml` and `guide.md` start as stubs.
pub fn save(comp: &Comp, reg: &Registry, g: Id, id: &str, label: &str, folder: &Path) -> Result<Json> {
    let group = comp
        .node(g)
        .filter(|n| n.is_group())
        .ok_or_else(|| err(ErrorCode::UnknownNode, format!("{g} is not a group.")))?;
    if !protostar_graph::manifest::is_type_id(id) {
        return Err(err(
            ErrorCode::InvalidValue,
            format!("{id:?} isn't a recipe id: use namespace.name, such as studio.hair-key."),
        ));
    }
    if folder.exists() && std::fs::read_dir(folder).map(|mut d| d.next().is_some()).unwrap_or(true) {
        return Err(err(
            ErrorCode::IoError,
            format!("{} isn't empty; recipe.save writes a new folder.", folder.display()),
        ));
    }
    let inner = group.graph.as_ref().ok_or_else(|| err(ErrorCode::UnknownNode, "Not a group."))?;
    let is_input = |n: &protostar_graph::Node| n.ty.is(INPUT);
    let mut keys: BTreeMap<Id, String> = BTreeMap::new();
    for (nid, n) in &inner.nodes {
        if n.ty.is(OUTPUT) || is_input(n) {
            continue;
        }
        let mut k = n.recipe_key.clone().unwrap_or_else(|| key_of(&n.name));
        while keys.values().any(|v| *v == k) {
            k.push('_');
        }
        keys.insert(*nid, k);
    }
    let feed = |s: &Source| -> Option<String> {
        let src = inner.nodes.get(&s.node)?;
        if is_input(src) {
            Some(format!("@slot:{}", src.name))
        } else {
            keys.get(&s.node).map(|k| if s.port == "out" { k.clone() } else { format!("{k}:{}", s.port) })
        }
    };
    let mut nodes = serde_json::Map::new();
    for (nid, k) in &keys {
        let n = &inner.nodes[nid];
        let inputs: serde_json::Map<String, Json> = n
            .inputs
            .iter()
            .map(|(i, s)| (i.clone(), s.as_ref().and_then(&feed).map_or(Json::Null, Json::String)))
            .collect();
        nodes.insert(
            k.clone(),
            json!({
                "name": n.name, "type": n.ty.to_string(), "pos": n.pos, "inputs": inputs, "params": n.params,
            }),
        );
    }
    let graph = json!({ "format": "protostar.recipe-graph", "version": 1, "nodes": nodes });

    let mut t = String::new();
    let requires: std::collections::BTreeSet<String> = keys.keys().map(|n| inner.nodes[n].ty.to_string()).collect();
    t += &format!(
        "[recipe]\nid = {}\nversion = 1\nlabel = {}\nsummary = \"\"\nrequires = [{}]\n",
        toml_str(id),
        toml_str(label),
        requires.iter().map(|r| toml_str(r)).collect::<Vec<_>>().join(", ")
    );
    for (_, n) in inner.nodes.iter().filter(|(_, n)| is_input(n)) {
        let ty = match n.params.get("type") {
            Some(ParamValue::Const(Plain::Str(s))) => s.clone(),
            _ => "image".into(),
        };
        let optional = matches!(n.params.get("optional"), Some(ParamValue::Const(Plain::Bool(true))));
        t += &format!(
            "\n[slots.{}]\ntype = {}\nlabel = {}\n",
            n.name,
            toml_str(&format!("{ty}{}", if optional { "?" } else { "" })),
            toml_str(&n.name)
        );
    }
    for (_, n) in inner.nodes.iter().filter(|(_, n)| n.ty.is(OUTPUT)) {
        let Some(Some(src)) = n.inputs.get("in") else { continue };
        let Some(from) = feed(src) else { continue };
        let ty = match n.params.get("type") {
            Some(ParamValue::Const(Plain::Str(s))) => s.clone(),
            _ => "image".into(),
        };
        t += &format!(
            "\n[outputs.{}]\ntype = {}\nfrom = {}\n",
            protostar_graph::output_port(n),
            toml_str(&ty),
            toml_str(&from)
        );
    }
    let mut warnings = Vec::new();
    for k in &group.knobs {
        let targets: Vec<String> = k
            .targets
            .iter()
            .filter_map(|tg| {
                keys.get(&tg.node).map(|key| format!("{{ node = {}, param = {} }}", toml_str(key), toml_str(&tg.param)))
            })
            .collect();
        t += &format!(
            "\n[knobs.{}]\nlabel = {}\ntype = {}\ntargets = [{}]\n",
            k.name,
            toml_str(&k.label),
            toml_str(k.ty.as_str()),
            targets.join(", ")
        );
    }
    for l in &group.looks {
        let mut set = Vec::new();
        for v in &l.set {
            let knob = group
                .knobs
                .iter()
                .find(|k| k.targets.first().is_some_and(|tg| tg.node == v.node && tg.param == v.param));
            match (knob, &v.value) {
                (Some(k), ParamValue::Const(p)) => {
                    let p = match (p, k.ty) {
                        (Plain::List(items), protostar_graph::ParamType::Float) => {
                            items.first().cloned().unwrap_or(Plain::Float(0.0))
                        }
                        (p, _) => p.clone(),
                    };
                    set.push(format!("{} = {}", k.name, serde_json::to_string(&p).unwrap_or_default()));
                }
                _ => warnings.push(format!(
                    "The look {} sets {}.{}, which no knob reads first, so the recipe's look leaves it out.",
                    l.name,
                    comp.label(v.node),
                    v.param
                )),
            }
        }
        let name = key_of(&l.name).replace('_', "-");
        t += &format!("\n[looks.{name}]\nlabel = {}\nset = {{ {} }}\n", toml_str(&l.name), set.join(", "));
    }
    t += &format!(
        "\n[[stages]]\nid = \"all\"\nlabel = {}\nnodes = [{}]\n",
        toml_str(label),
        keys.values().map(|k| toml_str(k)).collect::<Vec<_>>().join(", ")
    );

    // What's written must read back as a recipe.
    let files = Files {
        recipe: t,
        graph: serde_json::to_string_pretty(&graph).unwrap_or_default(),
        checks: Some("# Checks for this recipe: see recipe-format.md, checks.toml.\n".into()),
        guide: Some(format!(
            "# {label}\n\nWhat this recipe does and when to use it.\n\n## Before you start {{#before}}\n\n## {label} {{#all}}\n\n## What to check before you hand it off {{#handoff}}\n"
        )),
    };
    if let Err(problems) = Recipe::load(&files, reg) {
        return Err(err(
            ErrorCode::InvalidValue,
            format!("The group doesn't make a sound recipe: {}", problems.join(" ")),
        ));
    }
    std::fs::create_dir_all(folder)
        .map_err(|e| err(ErrorCode::IoError, format!("Can't make {}: {e}.", folder.display())))?;
    let write = |name: &str, text: &str| {
        std::fs::write(folder.join(name), text)
            .map_err(|e| err(ErrorCode::IoError, format!("Can't write {name}: {e}.")))
    };
    write("recipe.toml", &files.recipe)?;
    write("graph.json", &(files.graph.clone() + "\n"))?;
    write("checks.toml", files.checks.as_deref().unwrap_or_default())?;
    write("guide.md", files.guide.as_deref().unwrap_or_default())?;
    Ok(
        json!({ "folder": folder.to_string_lossy().replace('\\', "/"), "id": id, "nodes": keys.len(), "warnings": warnings }),
    )
}
