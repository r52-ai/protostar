// SPDX-License-Identifier: MIT OR Apache-2.0
//! What each command does to a comp. The session runs a command on a copy
//! of the comp and keeps the copy only if the command succeeds, so a command
//! made of several edits still succeeds or fails whole.

use std::collections::BTreeMap;

use protostar_graph::value::SAME_FRAME;
use protostar_graph::{
    Backdrop, Comp, ErrorCode, Id, IdKind, Interp, Key, Knob, Level, ModelError, ParamSpec, ParamType, ParamValue,
    Plain, Registry, Result, Source, TimeRange,
};
use serde_json::{Value as Json, json};

use crate::request::{Request, SetValue};

/// What a command gives back beside its diff.
#[derive(Debug, Default)]
pub struct Applied {
    /// The command's own result, such as a new node's id.
    pub result: Option<Json>,
    pub warnings: Vec<String>,
}

fn err(code: ErrorCode, message: impl Into<String>) -> ModelError {
    ModelError::new(code, message)
}

fn done() -> Result<Applied> {
    Ok(Applied::default())
}

fn level(comp: &Comp, graph: Option<Id>) -> Result<Level> {
    match graph {
        None => Ok(Level::Root),
        Some(g) => match comp.node(g) {
            Some(n) if n.is_group() => Ok(Level::In(g)),
            _ => Err(err(ErrorCode::UnknownId, format!("There is no group {g} in this comp."))),
        },
    }
}

/// Runs command `req` on `comp`.
pub fn apply(comp: &mut Comp, reg: &Registry, req: &Request) -> Result<Applied> {
    match req {
        Request::CompSetSettings(a) => {
            let s = &mut comp.settings;
            if let Some(fps) = a.fps {
                if fps[0] == 0 || fps[1] == 0 {
                    return Err(err(ErrorCode::InvalidValue, "fps is two whole numbers above 0, such as [24, 1]."));
                }
                s.fps = fps;
            }
            if let Some(f) = a.frames {
                if f.first > f.last {
                    return Err(err(ErrorCode::InvalidValue, "The frame range can't end before it starts."));
                }
                s.frames = f;
            }
            if let Some(f) = a.format {
                if f.width == 0 || f.height == 0 || !(f.aspect.is_finite() && f.aspect > 0.0) {
                    return Err(err(
                        ErrorCode::InvalidValue,
                        "A format has a width and height above 0 and a pixel aspect above 0.",
                    ));
                }
                s.format = f;
            }
            if let Some(c) = &a.colour {
                if c.config.trim().is_empty() || c.working.trim().is_empty() {
                    return Err(err(ErrorCode::InvalidValue, "The colour settings need a config and a working space."));
                }
                if let Some(lut) = &c.display_lut
                    && (lut.path.trim().is_empty() || !lut.path.to_ascii_lowercase().ends_with(".cube"))
                {
                    return Err(err(ErrorCode::InvalidValue, "Choose a .cube file for the display LUT."));
                }
                s.colour = c.clone();
            }
            done()
        }
        Request::CompSetVariable(a) => {
            let ok = a.name.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                && a.name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
            if !ok {
                return Err(err(
                    ErrorCode::InvalidValue,
                    format!("{:?} can't be a variable: use capitals, digits and _, such as PLATES.", a.name),
                ));
            }
            match &a.value {
                Some(v) => comp.settings.variables.insert(a.name.clone(), v.clone()),
                None => comp.settings.variables.remove(&a.name),
            };
            done()
        }
        Request::NodeAdd(a) => {
            let at = level(comp, a.graph)?;
            let id = comp.add_node(reg, at, &a.ty, a.name.as_deref())?;
            if let Some(pos) = a.pos {
                comp.move_node(id, pos)?;
            }
            for (param, value) in &a.params {
                let v = resolve(comp, reg, id, param, value.clone(), None)?;
                comp.set_param(reg, id, param, v)?;
            }
            for param in a.params.keys() {
                comp.check_expr(reg, id, param)?;
            }
            for (input, src) in &a.inputs {
                let port = src.port.clone().unwrap_or_else(|| "out".into());
                comp.connect(reg, id, input, Source { node: src.node, port })?;
            }
            for f in &a.feeds {
                let port = f.port.clone().unwrap_or_else(|| "out".into());
                comp.connect(reg, f.node, &f.input, Source { node: id, port })?;
            }
            Ok(Applied { result: Some(json!({ "id": id })), warnings: Vec::new() })
        }
        Request::GraphBuild(a) => crate::build::build(comp, reg, level(comp, a.graph)?, &a.nodes),
        Request::NodeRemove(a) => {
            let warnings = comp.remove_nodes(reg, &a.nodes, a.bridge)?;
            Ok(Applied { result: None, warnings })
        }
        Request::NodeRename(a) => {
            comp.rename(a.node, &a.name)?;
            done()
        }
        Request::NodeConnect(a) => {
            let port = a.port.clone().unwrap_or_else(|| "out".into());
            comp.connect(reg, a.node, &a.input, Source { node: a.source, port })?;
            done()
        }
        Request::NodeDisconnect(a) => {
            comp.disconnect(a.node, &a.input)?;
            done()
        }
        Request::NodeSwapInputs(a) => {
            for &id in &a.nodes {
                let [x, y] = match &a.inputs {
                    Some(two) => two.clone(),
                    None => {
                        let ports = comp.ports(reg, id)?;
                        let mut names = ports.inputs.iter().map(|(n, _)| n.clone());
                        match (names.next(), names.next()) {
                            (Some(x), Some(y)) => [x, y],
                            _ => {
                                let name = comp.node(id).map_or_else(String::new, |n| n.name.clone());
                                return Err(err(
                                    ErrorCode::InvalidValue,
                                    format!("{name} has fewer than two inputs to swap."),
                                ));
                            }
                        }
                    }
                };
                let node = comp.node(id).ok_or_else(|| unknown_node(id))?;
                let from = |input: &str| node.inputs.get(input).cloned().flatten();
                let (fx, fy) = (from(&x), from(&y));
                comp.disconnect(id, &x)?;
                comp.disconnect(id, &y)?;
                if let Some(s) = fy {
                    comp.connect(reg, id, &x, s)?;
                }
                if let Some(s) = fx {
                    comp.connect(reg, id, &y, s)?;
                }
            }
            done()
        }
        Request::NodeMove(a) => {
            match (a.delta, a.pos) {
                (Some(d), None) => {
                    for id in &a.nodes {
                        let p = comp.node(*id).map(|n| n.pos).ok_or_else(|| unknown_node(*id))?;
                        comp.move_node(*id, [p[0] + d[0], p[1] + d[1]])?;
                    }
                }
                (None, Some(pos)) if a.nodes.len() == 1 => comp.move_node(a.nodes[0], pos)?,
                (None, Some(_)) => {
                    return Err(err(ErrorCode::InvalidValue, "pos moves one node; use delta to move several."));
                }
                _ => return Err(err(ErrorCode::InvalidValue, "Give either delta or pos.")),
            }
            done()
        }
        Request::NodeSetDisabled(a) => {
            for id in &a.nodes {
                comp.set_disabled(*id, a.disabled)?;
            }
            done()
        }
        Request::NodeSetTime(a) => {
            if a.clear {
                if a.first.is_some() || a.last.is_some() || a.offset.is_some() {
                    return Err(err(
                        ErrorCode::InvalidValue,
                        "Clear timing or set in, out and offset in a separate command.",
                    ));
                }
                comp.set_time(a.node, None)?;
                return done();
            }
            let node = comp.node(a.node).ok_or_else(|| unknown_node(a.node))?;
            let f = comp.settings.frames;
            let t = node.time.unwrap_or(TimeRange { first: f.first, last: f.last, offset: 0 });
            let t = TimeRange {
                first: a.first.unwrap_or(t.first),
                last: a.last.unwrap_or(t.last),
                offset: a.offset.unwrap_or(t.offset),
            };
            comp.set_time(a.node, Some(t))?;
            done()
        }
        Request::NodeDuplicate(a) => {
            let copies = comp.duplicate(reg, &a.nodes, a.delta.unwrap_or([0.0, 100.0]))?;
            let map: BTreeMap<String, Id> = copies.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
            Ok(Applied { result: Some(json!({ "copies": map })), warnings: Vec::new() })
        }
        Request::GroupCreate(a) => {
            let id = comp.group_nodes(reg, &a.nodes, a.name.as_deref())?;
            Ok(Applied { result: Some(json!({ "id": id })), warnings: Vec::new() })
        }
        Request::GroupUngroup(a) => {
            let moved = comp.ungroup(reg, a.group)?;
            Ok(Applied { result: Some(json!({ "nodes": moved })), warnings: Vec::new() })
        }
        Request::GroupAddKnob(a) => {
            let first =
                a.targets.first().ok_or_else(|| err(ErrorCode::InvalidValue, "A knob needs at least one target."))?;
            let ty = spec(comp, reg, first.node, &first.param)?.ty;
            let label = a.label.clone().unwrap_or_else(|| humanize(&a.name));
            comp.add_knob(reg, a.group, Knob { name: a.name.clone(), label, ty, targets: a.targets.clone() })?;
            done()
        }
        Request::GroupApplyLook(a) => {
            comp.apply_look(reg, a.group, &a.look)?;
            done()
        }
        Request::BackdropAdd(a) => {
            let at = level(comp, a.graph)?;
            let b = Backdrop { label: a.label.clone(), rect: a.rect, colour: a.colour.clone() };
            let id = comp.add_backdrop(at, b)?;
            Ok(Applied { result: Some(json!({ "id": id })), warnings: Vec::new() })
        }
        Request::BackdropSet(a) => {
            let at = comp.level_of(a.backdrop).ok_or_else(|| no_backdrop(a.backdrop))?;
            let current =
                comp.graph_at(at)?.backdrops.get(&a.backdrop).cloned().ok_or_else(|| no_backdrop(a.backdrop))?;
            let b = Backdrop {
                label: a.label.clone().unwrap_or(current.label),
                rect: a.rect.unwrap_or(current.rect),
                colour: a.colour.clone().unwrap_or(current.colour),
            };
            comp.set_backdrop(a.backdrop, b)?;
            done()
        }
        Request::BackdropRemove(a) => {
            comp.remove_backdrop(a.backdrop)?;
            done()
        }
        Request::ParamSet(a) => set(comp, reg, (a.node, &a.param), a.value.clone(), a.frame),
        Request::ParamSetExpr(a) => {
            let value = SetValue::Full(ParamValue::Expr(a.expr.clone()));
            set(comp, reg, (a.node, &a.param), value, None)
        }
        Request::ParamAnimate(a) => {
            let current = stored(comp, a.node, &a.param)?;
            let v = with_key_at(comp, &current, a.frame)?;
            comp.set_param(reg, a.node, &a.param, v)?;
            done()
        }
        Request::ParamRemoveAnimation(a) => {
            stored(comp, a.node, &a.param)?;
            let at = comp.value_at(reg, a.node, &a.param, a.frame)?;
            comp.set_param(reg, a.node, &a.param, ParamValue::Const(at))?;
            done()
        }
        Request::ParamSplitDimensions(a) => {
            let s = spec(comp, reg, a.node, &a.param)?.clone();
            if !s.ty.is_multi() {
                return Err(err(ErrorCode::InvalidValue, format!("{} is a {} and has one dimension.", a.param, s.ty)));
            }
            let current = stored(comp, a.node, &a.param)?;
            let v =
                if a.split { split(comp, &current, s.ty.components().unwrap_or(1))? } else { join(comp, &current)? };
            comp.set_param(reg, a.node, &a.param, v)?;
            done()
        }
        Request::KeySet(a) => {
            let current = stored(comp, a.node, &a.param)?;
            let mut v = match current {
                ParamValue::Const(_) | ParamValue::Expr(_) => ParamValue::Keys(Vec::new()),
                other => other,
            };
            let ids = upsert(comp, &mut v, a.frame, &a.value)?;
            edit_keys(&mut v, |k| {
                if ids.contains(&k.id) {
                    if let Some(i) = a.in_interp {
                        k.in_interp = i;
                    }
                    if let Some(o) = a.out_interp {
                        k.out_interp = o;
                    }
                }
            });
            comp.set_param(reg, a.node, &a.param, v)?;
            let result = if ids.len() == 1 { json!({ "key": ids[0] }) } else { json!({ "keys": ids }) };
            Ok(Applied { result: Some(result), warnings: Vec::new() })
        }
        Request::KeyRemove(a) => {
            for (node, param, ids) in by_param(comp, &a.keys)? {
                let mut v = stored(comp, node, &param)?;
                remove_keys(&mut v, &ids);
                comp.set_param(reg, node, &param, v)?;
            }
            done()
        }
        Request::KeyMove(a) => {
            if !a.delta.is_finite() {
                return Err(err(ErrorCode::InvalidValue, "delta is a finite number of frames."));
            }
            retime(comp, reg, &a.keys, |f| f + a.delta)
        }
        Request::KeyScale(a) => {
            if !(a.factor.is_finite() && a.factor > 0.0 && a.pivot.is_finite()) {
                return Err(err(ErrorCode::InvalidValue, "factor is a number above 0, and pivot a finite frame."));
            }
            retime(comp, reg, &a.keys, |f| a.pivot + (f - a.pivot) * a.factor)
        }
        Request::KeySetInterp(a) => {
            for (node, param, ids) in by_param(comp, &a.keys)? {
                let mut v = stored(comp, node, &param)?;
                edit_keys(&mut v, |k| {
                    if !ids.contains(&k.id) {
                        return;
                    }
                    if let Some(i) = a.in_interp {
                        k.in_interp = i;
                    }
                    if let Some(o) = a.out_interp {
                        k.out_interp = o;
                    }
                    if let Some(e) = a.ease {
                        if k.in_interp == Interp::Ease {
                            k.ease_in = Some(e);
                        }
                        if k.out_interp == Interp::Ease {
                            k.ease_out = Some(e);
                        }
                    }
                });
                comp.set_param(reg, node, &param, v)?;
            }
            done()
        }
        Request::ViewerSetSlot(a) => {
            comp.set_slot(&a.slot, a.node)?;
            done()
        }
        Request::ViewerSetWipe(a) => {
            comp.set_wipe(&a.a, &a.b, a.on, a.position.unwrap_or(comp.viewer.wipe.position))?;
            done()
        }
        Request::ViewerSetUpdate(a) => {
            comp.set_update(a.mode);
            done()
        }
        Request::RecipeApply(a) => {
            Err(err(ErrorCode::InvalidValue, format!("recipe.apply of {} needs a session's recipes.", a.recipe)))
        }
        other => Err(err(ErrorCode::InvalidValue, format!("{} is not a command.", other.name()))),
    }
}

fn unknown_node(id: Id) -> ModelError {
    err(ErrorCode::UnknownNode, format!("There is no node {id} in this comp."))
}

fn no_backdrop(id: Id) -> ModelError {
    err(ErrorCode::UnknownId, format!("There is no backdrop {id} in this comp."))
}

/// `screen_colour` as `Screen colour`.
fn humanize(name: &str) -> String {
    let words = name.replace('_', " ");
    let mut chars = words.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => words,
    }
}

fn spec<'r>(comp: &Comp, reg: &'r Registry, node: Id, param: &str) -> Result<&'r ParamSpec> {
    let m = comp.manifest(reg, node)?;
    m.param(param).ok_or_else(|| {
        let name = comp.node(node).map(|n| n.name.clone()).unwrap_or_default();
        err(ErrorCode::UnknownParam, format!("{name} has no parameter called {param}."))
    })
}

fn stored(comp: &Comp, node: Id, param: &str) -> Result<ParamValue> {
    let n = comp.node(node).ok_or_else(|| unknown_node(node))?;
    n.params
        .get(param)
        .cloned()
        .ok_or_else(|| err(ErrorCode::UnknownParam, format!("{} has no parameter called {param}.", n.name)))
}

/// Group `node`'s knob called `name`, if it has one.
pub(crate) fn knob_of(comp: &Comp, node: Id, name: &str) -> Option<Knob> {
    comp.node(node).filter(|n| n.is_group()).and_then(|n| n.knobs.iter().find(|k| k.name == name).cloned())
}

/// `param.set` and `param.set_expr`, on a parameter or a group's knob.
fn set(
    comp: &mut Comp,
    reg: &Registry,
    (node, param): (Id, &str),
    value: SetValue,
    frame: Option<f64>,
) -> Result<Applied> {
    if let Some(knob) = knob_of(comp, node, param) {
        set_knob(comp, reg, (node, &knob), &value, frame)?;
        return done();
    }
    let v = resolve(comp, reg, node, param, value, frame)?;
    comp.set_param(reg, node, param, v)?;
    comp.check_expr(reg, node, param)?;
    done()
}

/// Sets every target of `group`'s `knob` to `value`. A float knob over a
/// vector parameter sets every component. An expression is written for the
/// group, and rewritten for each target to read the same things.
pub(crate) fn set_knob(
    comp: &mut Comp,
    reg: &Registry,
    (group, knob): (Id, &Knob),
    value: &SetValue,
    frame: Option<f64>,
) -> Result<()> {
    for t in &knob.targets {
        let ty = spec(comp, reg, t.node, &t.param)?.ty;
        let value = match value {
            SetValue::Full(v) if v.has_expr() && (matches!(v, ParamValue::Expr(_)) || ty == knob.ty) => {
                SetValue::Full(rebase(comp, v, (group, &knob.name), t.node)?)
            }
            v => widen(v, knob.ty, ty)?,
        };
        let v = resolve(comp, reg, t.node, &t.param, value, frame)?;
        comp.set_param(reg, t.node, &t.param, v)?;
    }
    for t in &knob.targets {
        comp.check_expr(reg, t.node, &t.param)?;
    }
    Ok(())
}

/// `v`, whose expressions are written for a knob, as node `to` writes them.
fn rebase(comp: &Comp, v: &ParamValue, (group, knob): (Id, &str), to: Id) -> Result<ParamValue> {
    Ok(match v {
        ParamValue::Expr(text) => ParamValue::Expr(comp.rebased(text, group, knob, to)?),
        ParamValue::Split(parts) => {
            ParamValue::Split(parts.iter().map(|p| rebase(comp, p, (group, knob), to)).collect::<Result<_>>()?)
        }
        v => v.clone(),
    })
}

/// A float knob's value spread over a vector parameter's components.
fn widen(value: &SetValue, knob: ParamType, param: ParamType) -> Result<SetValue> {
    if knob == param {
        return Ok(value.clone());
    }
    let n = param.components().unwrap_or(1);
    let spread = |p: &Plain| Plain::List(vec![p.clone(); n]);
    match value {
        SetValue::Plain(p) => Ok(SetValue::Plain(spread(p))),
        SetValue::Full(ParamValue::Const(p)) => Ok(SetValue::Full(ParamValue::Const(spread(p)))),
        SetValue::Full(_) | SetValue::NewKeys { .. } => Err(err(
            ErrorCode::InvalidValue,
            format!("This knob sets a {param} from one number: give it a number or an expression, not keys."),
        )),
    }
}

/// The value `param.set` stores: a full value as given; a plain value as a
/// constant, or as the key at `frame` when the parameter is animated.
pub(crate) fn resolve(
    comp: &mut Comp,
    reg: &Registry,
    node: Id,
    param: &str,
    value: SetValue,
    frame: Option<f64>,
) -> Result<ParamValue> {
    spec(comp, reg, node, param)?;
    let plain = match value {
        SetValue::Full(v) => return Ok(v),
        SetValue::NewKeys { mut keys } => {
            keys.sort_by(|a, b| a.frame.total_cmp(&b.frame));
            let made = keys.into_iter().map(|k| Key {
                in_interp: k.in_interp,
                out_interp: k.out_interp,
                ..Key::new(comp.new_id(IdKind::Key), k.frame, k.value)
            });
            return Ok(ParamValue::Keys(made.collect()));
        }
        SetValue::Plain(p) => p,
    };
    let mut current = stored(comp, node, param)?;
    // A dimension given the value its expression has there keeps it, so
    // setting X leaves Y's expression alone.
    let kept = match &current {
        ParamValue::Split(parts) if current.has_expr() => {
            let frame = frame.unwrap_or(comp.settings.frames.first as f64);
            let now = comp.value_at(reg, node, param, frame).ok().and_then(|v| v.numbers()).unwrap_or_default();
            let given = plain.numbers().unwrap_or_default();
            let same = now.iter().zip(&given).map(|(a, b)| (a - b).abs() <= 1e-9 * a.abs().max(1.0));
            parts.iter().cloned().zip(same).map(|(p, same)| (same && p.has_expr()).then_some(p)).collect()
        }
        _ => Vec::new(),
    };
    let keep = |mut v: ParamValue| {
        if let ParamValue::Split(parts) = &mut v {
            for (part, old) in parts.iter_mut().zip(kept) {
                *part = old.unwrap_or_else(|| part.clone());
            }
        }
        v
    };
    if current.keys().is_empty() {
        // Not animated: the frame is ignored. A split value takes one
        // constant per component.
        return match current {
            ParamValue::Split(_) => split_plain(&current, &plain).map(keep),
            _ => Ok(ParamValue::Const(plain)),
        };
    }
    let Some(frame) = frame else {
        return Err(err(
            ErrorCode::InvalidValue,
            format!("{param} is animated: give the frame to set a key at, or a full value such as {{\"const\": …}}."),
        ));
    };
    upsert(comp, &mut current, frame, &plain)?;
    Ok(keep(current))
}

fn split_plain(current: &ParamValue, plain: &Plain) -> Result<ParamValue> {
    let n = match current {
        ParamValue::Split(parts) => parts.len(),
        _ => 1,
    };
    match plain {
        Plain::List(items) if items.len() == n => {
            Ok(ParamValue::Split(items.iter().cloned().map(ParamValue::Const).collect()))
        }
        _ => {
            Err(err(ErrorCode::InvalidValue, format!("This parameter is split into {n} dimensions: give {n} numbers.")))
        }
    }
}

/// Sets the key at `frame` to `value` in `v`, which holds keys or is split,
/// adding a key where there is none. Returns the keys' ids.
fn upsert(comp: &mut Comp, v: &mut ParamValue, frame: f64, value: &Plain) -> Result<Vec<Id>> {
    match v {
        ParamValue::Keys(keys) => Ok(vec![upsert_key(comp, keys, frame, value.clone())]),
        ParamValue::Split(parts) => {
            let items = match value {
                Plain::List(items) if items.len() == parts.len() => items.clone(),
                _ => {
                    return Err(err(
                        ErrorCode::InvalidValue,
                        format!(
                            "This parameter is split into {} dimensions: give {} numbers.",
                            parts.len(),
                            parts.len()
                        ),
                    ));
                }
            };
            let mut ids = Vec::new();
            for (part, item) in parts.iter_mut().zip(items) {
                match part {
                    ParamValue::Keys(keys) => ids.push(upsert_key(comp, keys, frame, item)),
                    other => *other = ParamValue::Const(item),
                }
            }
            Ok(ids)
        }
        ParamValue::Const(_) | ParamValue::Expr(_) => {
            *v = ParamValue::Keys(Vec::new());
            upsert(comp, v, frame, value)
        }
    }
}

fn upsert_key(comp: &mut Comp, keys: &mut Vec<Key>, frame: f64, value: Plain) -> Id {
    if let Some(k) = keys.iter_mut().find(|k| (k.frame - frame).abs() < SAME_FRAME) {
        k.value = value;
        return k.id;
    }
    let id = comp.new_id(IdKind::Key);
    keys.push(Key::new(id, frame, value));
    keys.sort_by(|a, b| a.frame.total_cmp(&b.frame));
    id
}

/// `current` with a key at `frame` holding its value there.
fn with_key_at(comp: &mut Comp, current: &ParamValue, frame: f64) -> Result<ParamValue> {
    if !frame.is_finite() {
        return Err(err(ErrorCode::InvalidValue, "frame is a finite number."));
    }
    let mut v = current.clone();
    match current {
        ParamValue::Expr(_) => {
            return Err(err(ErrorCode::InvalidValue, "An expression can't be animated with keys.")
                .hint("Make it a constant with param.remove_animation first."));
        }
        ParamValue::Split(parts) => {
            let mut new_parts = Vec::new();
            for part in parts {
                // A dimension with an expression keeps it.
                new_parts.push(match part {
                    ParamValue::Expr(_) => part.clone(),
                    part => with_key_at(comp, part, frame)?,
                });
            }
            v = ParamValue::Split(new_parts);
        }
        _ => {
            let at = current
                .at(frame)
                .ok_or_else(|| err(ErrorCode::InvalidValue, "This parameter has no value to animate."))?;
            upsert(comp, &mut v, frame, &at)?;
        }
    }
    Ok(v)
}

/// One value per component, keys following the joined keys.
fn split(comp: &mut Comp, current: &ParamValue, n: usize) -> Result<ParamValue> {
    match current {
        ParamValue::Split(_) => Ok(current.clone()),
        ParamValue::Expr(_) => Err(err(ErrorCode::InvalidValue, "An expression can't be split into dimensions.")),
        ParamValue::Const(p) => {
            let xs = p
                .numbers()
                .filter(|x| x.len() == n)
                .ok_or_else(|| err(ErrorCode::InvalidValue, "This value can't be split."))?;
            Ok(ParamValue::Split(xs.into_iter().map(|x| ParamValue::Const(Plain::Float(x))).collect()))
        }
        ParamValue::Keys(keys) => {
            let mut parts = Vec::with_capacity(n);
            for c in 0..n {
                let mut ks = Vec::with_capacity(keys.len());
                for k in keys {
                    let x = k
                        .value
                        .numbers()
                        .and_then(|v| v.get(c).copied())
                        .ok_or_else(|| err(ErrorCode::InvalidValue, "A key's value can't be split."))?;
                    ks.push(Key { id: comp.new_id(IdKind::Key), value: Plain::Float(x), ..k.clone() });
                }
                parts.push(ParamValue::Keys(ks));
            }
            Ok(ParamValue::Split(parts))
        }
    }
}

/// One value for all components: constants joined, or keys on every frame
/// any component had one, each holding the value there.
fn join(comp: &mut Comp, current: &ParamValue) -> Result<ParamValue> {
    let ParamValue::Split(parts) = current else { return Ok(current.clone()) };
    let mut frames: Vec<f64> = parts.iter().flat_map(|p| p.keys().into_iter().map(|k| k.frame)).collect();
    if frames.is_empty() {
        let at = current
            .at(0.0)
            .ok_or_else(|| err(ErrorCode::InvalidValue, "These dimensions can't be joined: one has an expression."))?;
        return Ok(ParamValue::Const(at));
    }
    frames.sort_by(f64::total_cmp);
    frames.dedup_by(|a, b| (*a - *b).abs() < SAME_FRAME);
    let mut keys = Vec::with_capacity(frames.len());
    for f in frames {
        let value = current
            .at(f)
            .ok_or_else(|| err(ErrorCode::InvalidValue, "These dimensions can't be joined: one has an expression."))?;
        let like = parts.iter().flat_map(|p| p.keys()).find(|k| (k.frame - f).abs() < SAME_FRAME).cloned();
        let mut key = Key::new(comp.new_id(IdKind::Key), f, value);
        if let Some(l) = like {
            key = key.with_interp(l.in_interp, l.out_interp);
            key.ease_in = l.ease_in;
            key.ease_out = l.ease_out;
        }
        keys.push(key);
    }
    Ok(ParamValue::Keys(keys))
}

fn edit_keys(v: &mut ParamValue, mut f: impl FnMut(&mut Key)) {
    fn walk(v: &mut ParamValue, f: &mut dyn FnMut(&mut Key)) {
        match v {
            ParamValue::Keys(keys) => keys.iter_mut().for_each(f),
            ParamValue::Split(parts) => parts.iter_mut().for_each(|p| walk(p, f)),
            ParamValue::Const(_) | ParamValue::Expr(_) => {}
        }
    }
    walk(v, &mut f);
}

/// Removes `ids`; keys left empty become the constant the last of them held.
fn remove_keys(v: &mut ParamValue, ids: &[Id]) {
    match v {
        ParamValue::Keys(keys) => {
            let last = keys.iter().rev().find(|k| ids.contains(&k.id)).map(|k| k.value.clone());
            keys.retain(|k| !ids.contains(&k.id));
            if keys.is_empty()
                && let Some(value) = last
            {
                *v = ParamValue::Const(value);
            }
        }
        ParamValue::Split(parts) => parts.iter_mut().for_each(|p| remove_keys(p, ids)),
        ParamValue::Const(_) | ParamValue::Expr(_) => {}
    }
}

/// The keys grouped by the parameter that holds them.
fn by_param(comp: &Comp, keys: &[Id]) -> Result<Vec<(Id, String, Vec<Id>)>> {
    if keys.is_empty() {
        return Err(err(ErrorCode::InvalidValue, "Give at least one key."));
    }
    let mut groups: Vec<(Id, String, Vec<Id>)> = Vec::new();
    for id in keys {
        let (node, param) = comp
            .find_key(*id)
            .ok_or_else(|| err(ErrorCode::UnknownId, format!("There is no key {id} in this comp.")))?;
        match groups.iter_mut().find(|(n, p, _)| *n == node && *p == param) {
            Some((_, _, ids)) => ids.push(*id),
            None => groups.push((node, param, vec![*id])),
        }
    }
    Ok(groups)
}

/// Moves keys to the frames `to` gives; keys that land on another key's
/// frame are refused.
fn retime(comp: &mut Comp, reg: &Registry, keys: &[Id], to: impl Fn(f64) -> f64) -> Result<Applied> {
    for (node, param, ids) in by_param(comp, keys)? {
        let mut v = stored(comp, node, &param)?;
        edit_keys(&mut v, |k| {
            if ids.contains(&k.id) {
                k.frame = to(k.frame);
            }
        });
        comp.set_param(reg, node, &param, v)?;
    }
    done()
}
