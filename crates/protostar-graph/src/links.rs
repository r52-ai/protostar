// SPDX-License-Identifier: MIT OR Apache-2.0
//! Expressions in a comp (ADR 0049; data-model.md, Expressions): what their
//! references mean, what a parameter's value is at a frame, and keeping the
//! references pointing at the same parameters when nodes are renamed,
//! grouped, taken out of a group or copied.
//!
//! A reference is read from the graph that holds the node with the
//! expression: `Grade1.gain` is a node beside it, `self.` the node itself,
//! `parent.` the group around it, and `Group1.Blur1.size` a node inside a
//! group. A group answers with its knobs as well as its parameters.

use std::collections::{HashMap, HashSet};

use crate::comp::{Comp, Level, missing};
use crate::error::{ErrorCode, ModelError, Result, err};
use crate::expr::{self, Env, Fault, FaultKind, Ref, Val};
use crate::graph::{Graph, Node};
use crate::id::Id;
use crate::manifest::{ParamSpec, ParamType};
use crate::registry::Registry;
use crate::value::{ParamValue, Plain};

/// The words that stand for a node by where it is.
const SELF: &str = "self";
const PARENT: &str = "parent";

/// The names that are values, with what they are, for help.
pub const VARIABLES: [(&str, &str); 8] = [
    ("frame", "the frame"),
    ("time", "seconds since the comp's first frame"),
    ("fps", "frames a second"),
    ("first", "the comp's first frame"),
    ("last", "the comp's last frame"),
    ("width", "the comp's width in pixels"),
    ("height", "the comp's height in pixels"),
    ("pi", "3.14159…"),
];

/// The most parameters one evaluation may read.
const MAX_READS: usize = 20_000;

/// What following a reference into another expression counts against
/// [`expr::MAX_DEPTH`]: it takes more of the stack than a step inside one.
const HOP: usize = 4;

/// What a reference names: a parameter of a node, or a knob of a group, and
/// perhaps one component of it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Named {
    pub node: Id,
    pub name: String,
    pub component: Option<String>,
}

/// A reference in an expression, and what it named.
#[derive(Clone, Debug)]
pub(crate) struct Link {
    /// The node with the expression, its parameter, and the dimension when
    /// the parameter is split.
    pub holder: Id,
    pub param: String,
    part: Option<usize>,
    /// Which of the expression's references it is.
    index: usize,
    pub named: Named,
    /// The parameter behind a knob, for when the knob goes.
    pub behind: Named,
}

fn component(s: &str) -> Option<usize> {
    match s {
        "x" | "r" => Some(0),
        "y" | "g" => Some(1),
        "z" | "b" => Some(2),
        "w" | "a" => Some(3),
        _ => None,
    }
}

/// Every expression in `v`, with its dimension when `v` is split.
fn texts(v: &ParamValue) -> Vec<(Option<usize>, &str)> {
    let items: Vec<(Option<usize>, &ParamValue)> = match v {
        ParamValue::Split(parts) => parts.iter().enumerate().map(|(i, p)| (Some(i), p)).collect(),
        v => vec![(None, v)],
    };
    items
        .into_iter()
        .filter_map(|(part, v)| if let ParamValue::Expr(t) = v { Some((part, t.as_str())) } else { None })
        .collect()
}

fn text_mut(v: &mut ParamValue, part: Option<usize>) -> Option<&mut String> {
    let v = match (v, part) {
        (ParamValue::Split(parts), Some(i)) => parts.get_mut(i)?,
        (v, _) => v,
    };
    if let ParamValue::Expr(t) = v { Some(t) } else { None }
}

/// `text` with its reference `r` replaced by `path`.
fn replaced(text: &str, r: &Ref, path: &str) -> String {
    let head = text.chars().take(r.start);
    head.chain(path.chars()).chain(text.chars().skip(r.start + r.len)).collect()
}

/// `text` with the node name that begins each reference changed as `to`
/// says. Text that doesn't parse is left alone.
#[must_use]
pub fn renamed(text: &str, to: &dyn Fn(&str) -> Option<String>) -> String {
    let Ok(e) = expr::parse(text) else { return text.to_owned() };
    let mut out = text.to_owned();
    for r in e.refs.iter().rev() {
        let by_place = r.path[0] == SELF || r.path[0] == PARENT;
        if r.path.len() > 1
            && !by_place
            && let Some(new) = to(&r.path[0])
        {
            let mut path = r.path.clone();
            path[0] = new;
            out = replaced(&out, r, &path.join("."));
        }
    }
    out
}

/// What is wrong with the writing of the expressions in `v`, the value of
/// `label`, at `pointer`.
pub(crate) fn check_text(v: &ParamValue, label: &str, pointer: &str) -> Result<()> {
    for (part, text) in texts(v) {
        let at = part.map_or_else(|| pointer.to_owned(), |i| format!("{pointer}/split/{i}"));
        expr::parse(text).map_err(|f| error(&f, label, &at))?;
    }
    Ok(())
}

/// `f` as the model's error about the parameter `label` at `pointer`. The
/// path ends with the character, counted from 1, when `f` knows it.
fn error(f: &Fault, label: &str, pointer: &str) -> ModelError {
    let code = match f.kind {
        FaultKind::Parse => ErrorCode::ExprParse,
        FaultKind::Node => ErrorCode::UnknownNode,
        FaultKind::Param => ErrorCode::UnknownParam,
        FaultKind::Cycle => ErrorCode::Cycle,
        FaultKind::Type => ErrorCode::InvalidValue,
        FaultKind::Finite => ErrorCode::RenderError,
    };
    let path = match f.at {
        Some(at) => format!("{pointer}/expr/{at}"),
        None => pointer.to_owned(),
    };
    err(code, format!("{label}: {f}.")).at(path)
}

/// What an expression gave, as `spec`'s parameter takes it: whole numbers
/// rounded, one number spread over a vector, and held to the hard limits.
fn fit(spec: &ParamSpec, v: &Val) -> Result<Plain, Fault> {
    let wrong = |hint: &str| {
        Fault::new(FaultKind::Type, format!("it gives {}, and this takes a {}{hint}", v.describe(), spec.ty))
    };
    let number = |x: f64| {
        if !x.is_finite() {
            return Err(Fault::new(FaultKind::Finite, "it gives no finite number here, as when dividing by 0"));
        }
        Ok(x.max(spec.min.unwrap_or(f64::MIN)).min(spec.max.unwrap_or(f64::MAX)))
    };
    let list = |l: &[f64]| l.iter().map(|x| number(*x)).collect::<Result<Vec<f64>, _>>().map(Plain::floats);
    match (spec.ty, v) {
        (ParamType::Float, Val::Num(n)) => number(*n).map(Plain::Float),
        (ParamType::Int, Val::Num(n)) => Ok(Plain::Int(number(*n)?.round() as i64)),
        (ParamType::Bool, Val::Num(n)) => Ok(Plain::Bool(*n != 0.0)),
        (ParamType::Float | ParamType::Int, Val::List(_)) => {
            Err(wrong(": take one, as in Grade1.gain.r, or their mean()"))
        }
        (ParamType::Enum, Val::Text(t)) if !spec.options.contains(t) => Err(Fault::new(
            FaultKind::Type,
            format!("there is no choice {t:?}; the choices are {}", spec.options.join(", ")),
        )),
        (ParamType::Enum | ParamType::String | ParamType::Path, Val::Text(t)) => Ok(Plain::Str(t.clone())),
        (ParamType::Enum, _) => Err(wrong(&format!(": give \"{}\"", spec.options.join("\" or \"")))),
        (ParamType::Vec2 | ParamType::Vec3 | ParamType::Vec4, Val::Num(n)) => {
            list(&vec![*n; spec.ty.components().unwrap_or(1)])
        }
        (ParamType::Colour, Val::Num(_)) => Err(wrong(": give [red, green, blue, alpha]")),
        (ParamType::Colour, Val::List(l)) if l.len() == 3 => list(&[l[0], l[1], l[2], 1.0]),
        (ty, Val::List(l)) if l.len() > 1 && ty.components() == Some(l.len()) => list(l),
        _ => Err(wrong("")),
    }
}

/// A stored value as an expression reads it.
fn read(v: &Plain) -> Option<Val> {
    match v {
        Plain::Bool(b) => Some(Val::Num(f64::from(*b))),
        Plain::Int(i) => Some(Val::Num(*i as f64)),
        Plain::Float(f) => Some(Val::Num(*f)),
        Plain::Str(s) => Some(Val::Text(s.clone())),
        Plain::List(_) => v.numbers().map(Val::List),
        Plain::Map(_) => None,
    }
}

fn no_param(n: &Node, param: &str) -> Fault {
    Fault::new(FaultKind::Param, format!("{} has no parameter called {param}", n.name))
}

/// Whether a node keeps a parameter or a knob called `name`.
fn has(n: &Node, name: &str) -> bool {
    n.params.contains_key(name) || n.knobs.iter().any(|k| k.name == name)
}

/// One evaluation: what it is in the middle of, and what it has worked out.
struct Working<'a> {
    comp: &'a Comp,
    reg: &'a Registry,
    doing: Vec<(Id, String)>,
    done: HashMap<(Id, String, u64), Plain>,
    depth: usize,
}

/// The names as the expression on `holder` means them, at `frame`.
struct Scope<'w, 'a> {
    working: &'w mut Working<'a>,
    holder: Id,
    frame: f64,
}

impl Working<'_> {
    fn param(&mut self, node: Id, param: &str, frame: f64) -> Result<Plain, Fault> {
        let key = (node, param.to_owned(), frame.to_bits());
        if let Some(v) = self.done.get(&key) {
            return Ok(v.clone());
        }
        if self.done.len() >= MAX_READS {
            return Err(Fault::new(FaultKind::Cycle, "it reads too many values"));
        }
        let comp = self.comp;
        let n = comp.node(node).ok_or_else(|| Fault::new(FaultKind::Node, format!("there is no node {node}")))?;
        let spec = comp.manifest(self.reg, node).ok().and_then(|m| m.param(param)).ok_or_else(|| no_param(n, param))?;
        let v = match n.params.get(param) {
            None => spec.default.clone(),
            Some(v) => self.stored((node, param), spec, v, frame)?,
        };
        self.done.insert(key, v.clone());
        Ok(v)
    }

    fn stored(&mut self, of: (Id, &str), spec: &ParamSpec, v: &ParamValue, frame: f64) -> Result<Plain, Fault> {
        match v {
            ParamValue::Expr(text) => {
                let here = (of.0, of.1.to_owned());
                if self.doing.contains(&here) {
                    let label = format!("{}.{}", self.comp.label(of.0), of.1);
                    return Err(Fault::new(FaultKind::Cycle, format!("{label} depends on itself")));
                }
                self.doing.push(here);
                self.depth += HOP;
                let got = expr::parse(text)?.eval(&mut Scope { working: self, holder: of.0, frame })?;
                self.depth -= HOP;
                self.doing.pop();
                fit(spec, &got)
            }
            ParamValue::Split(parts) => {
                let one = ParamSpec { ty: ParamType::Float, ..spec.clone() };
                let mut out = Vec::with_capacity(parts.len());
                for p in parts {
                    let x = self.stored(of, &one, p, frame)?;
                    out.push(x.as_f64().ok_or_else(|| Fault::new(FaultKind::Type, "a dimension holds no number"))?);
                }
                Ok(Plain::floats(out))
            }
            v => v.at(frame).ok_or_else(|| Fault::new(FaultKind::Type, "it has no value")),
        }
    }
}

impl Env for Scope<'_, '_> {
    fn value(&mut self, r: &Ref, frame: Option<f64>) -> Result<Val, Fault> {
        let comp = self.working.comp;
        let now = frame.unwrap_or(self.frame);
        if let [name] = &r.path[..] {
            let s = &comp.settings;
            let fps = f64::from(s.fps[0]) / f64::from(s.fps[1]);
            let n = match name.as_str() {
                "frame" => now,
                "time" => (now - s.frames.first as f64) / fps,
                "fps" => fps,
                "first" => s.frames.first as f64,
                "last" => s.frames.last as f64,
                "width" => f64::from(s.format.width),
                "height" => f64::from(s.format.height),
                "pi" => std::f64::consts::PI,
                _ => return Err(not_a_name(comp, self.holder, name)),
            };
            return Ok(Val::Num(n));
        }
        let named = comp.named(self.holder, &r.path)?;
        let (node, param, first) = comp.behind(self.working.reg, named.node, &named.name)?;
        let plain = self.working.param(node, &param, now).map_err(|f| {
            // The character is in the other parameter's expression.
            let further = comp.node(node).and_then(|n| n.params.get(&param)).is_some_and(|v| !texts(v).is_empty());
            if further && f.kind != FaultKind::Cycle {
                Fault::new(f.kind, format!("{}.{param}: {f}", comp.label(node)))
            } else {
                Fault { at: None, ..f }
            }
        })?;
        let v = read(&plain).ok_or_else(|| {
            Fault::new(FaultKind::Type, format!("{} isn't something an expression can read", r.path.join(".")))
        })?;
        let v = match v {
            Val::List(l) if first => Val::Num(l.first().copied().unwrap_or(0.0)),
            v => v,
        };
        let Some(c) = named.component else { return Ok(v) };
        match (&v, component(&c)) {
            (Val::List(l), Some(i)) if i < l.len() => Ok(Val::Num(l[i])),
            (Val::List(l), _) => {
                let has = ["x", "y", "z", "w"][..l.len().min(4)].join(" .");
                Err(Fault::new(FaultKind::Param, format!("{} has no .{c}, only .{has}", named.name)))
            }
            _ => Err(Fault::new(FaultKind::Param, format!("{} is {} and has no .{c}", named.name, v.describe()))),
        }
    }

    fn keys(&mut self, r: &Ref) -> Result<Vec<f64>, Fault> {
        let comp = self.working.comp;
        if let [name] = &r.path[..] {
            return Err(Fault::new(FaultKind::Type, format!("{name} isn't a parameter, so it has no keys")));
        }
        let named = comp.named(self.holder, &r.path)?;
        let (node, param, _) = comp.behind(self.working.reg, named.node, &named.name)?;
        let value = comp.node(node).and_then(|n| n.params.get(&param));
        let mut out: Vec<f64> = value.map_or(Vec::new(), |v| v.keys().iter().map(|k| k.frame).collect());
        out.sort_by(f64::total_cmp);
        Ok(out)
    }

    fn frame(&self) -> f64 {
        self.frame
    }

    fn call(&mut self, name: &str, _: &[Val]) -> Result<Val, Fault> {
        Err(Fault::new(FaultKind::Parse, format!("{name} isn't a function here")))
    }

    fn depth(&mut self) -> &mut usize {
        &mut self.working.depth
    }
}

/// What to say of a lone name that is no variable.
fn not_a_name(comp: &Comp, holder: Id, name: &str) -> Fault {
    let own = comp.node(holder).is_some_and(|n| n.params.contains_key(name));
    let near = comp.level_of(holder).and_then(|l| comp.find_by_name(l, name)).is_some();
    let hint = if own {
        format!(": for this node's own parameter write self.{name}")
    } else if near {
        format!(": it's a node, so name its parameter too, as in {name}.mix")
    } else {
        format!("; the names are {}", VARIABLES.map(|v| v.0).join(", "))
    };
    Fault::new(FaultKind::Param, format!("{name} isn't a value{hint}"))
}

impl Comp {
    /// Parameter `param` of `node`, or a group's knob, at `frame`: keys
    /// followed and expressions worked out.
    ///
    /// # Errors
    /// When there is no such parameter, or its expression fails; the message
    /// names the parameter and says why.
    pub fn value_at(&self, reg: &Registry, node: Id, param: &str, frame: f64) -> Result<Plain> {
        let mut w = Working { comp: self, reg, doing: Vec::new(), done: HashMap::new(), depth: 0 };
        let mut get = || {
            let (n, p, first) = self.behind(reg, node, param)?;
            let v = w.param(n, &p, frame)?;
            Ok(match v.as_list().filter(|_| first) {
                Some(l) => l.first().cloned().unwrap_or(Plain::Float(0.0)),
                None => v,
            })
        };
        get().map_err(|f| self.fault(&f, node, param))
    }

    fn fault(&self, f: &Fault, node: Id, param: &str) -> ModelError {
        error(f, &format!("{}.{param}", self.label(node)), &format!("{}/params/{param}", self.pointer(node)))
    }

    /// Where a name on `node` keeps its value: the parameter itself, or a
    /// knob's first target, and whether only its first component is read.
    fn behind(&self, reg: &Registry, node: Id, name: &str) -> Result<(Id, String, bool), Fault> {
        let n = self.node(node).ok_or_else(|| Fault::new(FaultKind::Node, format!("there is no node {node}")))?;
        let Some(k) = n.knobs.iter().find(|k| k.name == name) else { return Ok((node, name.to_owned(), false)) };
        let t = k.targets.first().ok_or_else(|| {
            Fault::new(FaultKind::Param, format!("the knob {}.{name} no longer sets anything", n.name))
        })?;
        let ty = self.manifest(reg, t.node).ok().and_then(|m| m.param(&t.param)).map(|s| s.ty);
        let first = k.ty == ParamType::Float && ty.is_some_and(|t| t != ParamType::Float);
        Ok((t.node, t.param.clone(), first))
    }

    /// What `path` names, read from beside `holder`.
    ///
    /// # Errors
    /// When a node in it isn't there. Whether the node has the parameter is
    /// for whoever reads it.
    pub fn named(&self, holder: Id, path: &[String]) -> Result<Named, Fault> {
        let gone = || Fault::new(FaultKind::Node, format!("there is no node {holder}"));
        let holds = |id: Id, name: &str| self.node(id).is_some_and(|n| has(n, name));
        let word = |i: usize, w: &str| path.get(i).is_some_and(|p| p == w);
        let mut level = self.level_of(holder).ok_or_else(gone)?;
        // The node reached, and how much of the path that took.
        let (mut at, mut i): (Option<Id>, usize) = (None, 0);
        if word(0, SELF) {
            (at, i) = (Some(holder), 1);
        } else {
            while word(i, PARENT) {
                let Level::In(g) = level else {
                    return Err(Fault::new(FaultKind::Node, "there is no parent here: this node isn't in a group"));
                };
                level = self.level_of(g).ok_or_else(gone)?;
                (at, i) = (Some(g), i + 1);
            }
            // `parent.Blur1.size` is beside the group; `parent.size` its own.
            let own = at.is_some_and(|g| path.get(i).is_none_or(|p| holds(g, p)));
            if !own && let Some(name) = path.get(i) {
                match self.find_by_name(level, name) {
                    Some(id) => (at, i) = (Some(id), i + 1),
                    None if at.is_some() && path.len() == i + 1 => {}
                    None => return Err(self.no_node(level, name)),
                }
            }
        }
        let mut node = at.ok_or_else(gone)?;
        while let Some(name) = path.get(i).filter(|p| !holds(node, p)) {
            let Some(inside) = self.find_by_name(Level::In(node), name) else { break };
            (node, i) = (inside, i + 1);
        }
        let Some(name) = path.get(i) else {
            let n = self.label(node);
            return Err(Fault::new(FaultKind::Param, format!("{n} is a node: name its parameter too, as in {n}.mix")));
        };
        if path.len() > i + 2 {
            return Err(match self.node(node) {
                Some(g) if g.is_group() => self.no_node(Level::In(node), name),
                _ => Fault::new(
                    FaultKind::Node,
                    format!("{} isn't a group, so it has no {name} inside", self.label(node)),
                ),
            });
        }
        Ok(Named { node, name: name.clone(), component: path.get(i + 1).cloned() })
    }

    fn no_node(&self, level: Level, name: &str) -> Fault {
        let place = match level {
            Level::Root => "at the top of the comp".to_owned(),
            Level::In(g) => format!("in {}", self.label(g)),
        };
        Fault::new(FaultKind::Node, format!("there is no node called {name} {place}"))
    }

    /// The groups around `id`, outermost first.
    fn around(&self, id: Id) -> Vec<Id> {
        let mut out = Vec::new();
        let mut at = id;
        while let Some(Level::In(g)) = self.level_of(at) {
            out.push(g);
            at = g;
        }
        out.reverse();
        out
    }

    /// How an expression on `holder` names this, such as
    /// `parent.Blur1.size.x`.
    #[must_use]
    pub fn path_to(&self, holder: Id, to: &Named) -> String {
        let mut path: Vec<String> = Vec::new();
        let (from, there) = (self.around(holder), self.around(to.node));
        if to.node == holder {
            path.push(SELF.into());
        } else if let Some(i) = from.iter().position(|g| *g == to.node) {
            path.extend(vec![PARENT.to_owned(); from.len() - i]);
        } else {
            let shared = from.iter().zip(&there).take_while(|(a, b)| a == b).count();
            path.extend(vec![PARENT.to_owned(); from.len() - shared]);
            path.extend(there[shared..].iter().map(|g| self.label(*g)));
            path.push(self.label(to.node));
        }
        path.push(to.name.clone());
        path.extend(to.component.clone());
        path.join(".")
    }

    /// Every reference in the comp that names something, and what.
    pub(crate) fn links(&self) -> Vec<Link> {
        let mut out = Vec::new();
        for (holder, param) in self.expressions(None) {
            let Some(v) = self.node(holder).and_then(|n| n.params.get(&param)) else { continue };
            for (part, text) in texts(v) {
                let Ok(e) = expr::parse(text) else { continue };
                for (index, r) in e.refs.iter().enumerate().filter(|(_, r)| r.path.len() > 1) {
                    let Ok(named) = self.named(holder, &r.path) else { continue };
                    let behind = self.behind_knob(&named);
                    out.push(Link { holder, param: param.clone(), part, index, named, behind });
                }
            }
        }
        out
    }

    /// `named`, or what its knob sets first.
    fn behind_knob(&self, named: &Named) -> Named {
        let knob = self.node(named.node).and_then(|n| n.knobs.iter().find(|k| k.name == named.name));
        let Some((ty, t)) = knob.and_then(|k| Some((k.ty, k.targets.first()?))) else { return named.clone() };
        // A float knob reads a vector's first component.
        let vector = self.node(t.node).and_then(|n| n.params.get(&t.param)).is_some_and(many);
        let first = (ty == ParamType::Float && vector).then(|| "x".to_owned());
        Named { node: t.node, name: t.param.clone(), component: first.or_else(|| named.component.clone()) }
    }

    /// Points the expressions at what `links` says they named, after the
    /// graph has changed around them. A reference that still names the same
    /// thing keeps its text. Gives a line for each that lost its value.
    pub(crate) fn relink(&mut self, links: &[Link]) -> Vec<String> {
        let mut lost = Vec::new();
        for l in links {
            let value = self.node(l.holder).and_then(|n| n.params.get(&l.param));
            let found = value.and_then(|v| texts(v).into_iter().find(|(p, _)| *p == l.part));
            let Some(text) = found.map(|(_, t)| t.to_owned()) else { continue };
            let want = [&l.named, &l.behind].into_iter().find(|n| self.node(n.node).is_some_and(|x| has(x, &n.name)));
            let Some(want) = want else {
                lost.push(format!("{}.{} reads something that is gone: {text}", self.label(l.holder), l.param));
                continue;
            };
            let Ok(e) = expr::parse(&text) else { continue };
            let Some(r) = e.refs.get(l.index) else { continue };
            if self.named(l.holder, &r.path).as_ref() == Ok(want) {
                continue;
            }
            let new = replaced(&text, r, &self.path_to(l.holder, want));
            if let Some(t) = self.node_mut(l.holder).and_then(|n| text_mut(n.params.get_mut(&l.param)?, l.part)) {
                *t = new;
            }
        }
        lost.dedup();
        lost
    }

    /// `text`, written for `param` of `from`, as `to` would write it: what a
    /// knob's expression becomes on the parameters inside its group.
    ///
    /// # Errors
    /// When it doesn't parse or names a node that isn't there.
    pub fn rebased(&self, text: &str, from: Id, param: &str, to: Id) -> Result<String> {
        let e = expr::parse(text).map_err(|f| self.fault(&f, from, param))?;
        let mut out = text.to_owned();
        for r in e.refs.iter().rev().filter(|r| r.path.len() > 1) {
            let named = self.named(from, &r.path).map_err(|f| self.fault(&at(f, r), from, param))?;
            out = replaced(&out, r, &self.path_to(to, &named));
        }
        Ok(out)
    }

    /// Whether the expressions `param` of `node` holds work: every name is
    /// there, none depends on itself, and they give what the parameter takes
    /// at the comp's first frame.
    ///
    /// # Errors
    /// Saying what is wrong and at which character.
    pub fn check_expr(&self, reg: &Registry, node: Id, param: &str) -> Result<()> {
        let n = self.node(node).ok_or_else(|| missing(node))?;
        let Some(v) = n.params.get(param).filter(|v| !texts(v).is_empty()) else { return Ok(()) };
        // Every reference, also in the branch not taken at the first frame.
        for (_, text) in texts(v) {
            let e = expr::parse(text).map_err(|f| self.fault(&f, node, param))?;
            for r in &e.refs {
                self.check_ref(reg, (node, param), r).map_err(|f| self.fault(&at(f, r), node, param))?;
            }
        }
        match self.value_at(reg, node, param, self.settings.frames.first as f64) {
            // Dividing by 0 on one frame isn't a mistake in the writing.
            Err(e) if e.code != ErrorCode::RenderError => Err(e),
            _ => Ok(()),
        }
    }

    fn check_ref(&self, reg: &Registry, of: (Id, &str), r: &Ref) -> Result<(), Fault> {
        if let [name] = &r.path[..] {
            return match VARIABLES.iter().any(|(v, _)| v == name) {
                true => Ok(()),
                false => Err(not_a_name(self, of.0, name)),
            };
        }
        let named = self.named(of.0, &r.path)?;
        let (id, p, _) = self.behind(reg, named.node, &named.name)?;
        if let Some(n) = self.node(id)
            && self.manifest(reg, id).ok().and_then(|m| m.param(&p)).is_none()
        {
            return Err(no_param(n, &p));
        }
        if self.reaches(reg, (id, p), of) {
            let text = format!("this would loop: {} depends on {}.{}", r.path.join("."), self.label(of.0), of.1);
            return Err(Fault::new(FaultKind::Cycle, text));
        }
        Ok(())
    }

    /// Whether the value of `from` depends on `to`, through expressions.
    fn reaches(&self, reg: &Registry, from: (Id, String), to: (Id, &str)) -> bool {
        let mut seen = HashSet::new();
        let mut left = vec![from];
        while let Some((id, p)) = left.pop() {
            if (id, p.as_str()) == to {
                return true;
            }
            if !seen.insert((id, p.clone())) {
                continue;
            }
            let Some(v) = self.node(id).and_then(|n| n.params.get(&p)) else { continue };
            for e in texts(v).into_iter().filter_map(|(_, t)| expr::parse(t).ok()) {
                let named = e.refs.iter().filter(|r| r.path.len() > 1).filter_map(|r| self.named(id, &r.path).ok());
                let found = named.filter_map(|n| self.behind(reg, n.node, &n.name).ok());
                left.extend(found.map(|(id, p, _)| (id, p)));
            }
        }
        false
    }

    /// Every parameter that holds an expression, in group `g` and the groups
    /// in it, or in the whole comp.
    #[must_use]
    pub fn expressions(&self, g: Option<Id>) -> Vec<(Id, String)> {
        fn walk(graph: &Graph, out: &mut Vec<(Id, String)>) {
            for (id, n) in &graph.nodes {
                out.extend(n.params.iter().filter(|(_, v)| !texts(v).is_empty()).map(|(p, _)| (*id, p.clone())));
                if let Some(g) = &n.graph {
                    walk(g, out);
                }
            }
        }
        let mut out = Vec::new();
        if let Ok(graph) = self.graph_at(g.map_or(Level::Root, Level::In)) {
            walk(graph, &mut out);
        }
        out
    }
}

/// `f`, at reference `r` unless it says where already.
fn at(mut f: Fault, r: &Ref) -> Fault {
    f.at.get_or_insert(r.start + 1);
    f
}

/// Whether a value has several components.
fn many(v: &ParamValue) -> bool {
    match v {
        ParamValue::Const(p) => p.as_list().is_some(),
        ParamValue::Keys(k) => k.first().is_some_and(|k| k.value.as_list().is_some()),
        ParamValue::Split(_) => true,
        ParamValue::Expr(_) => false,
    }
}
