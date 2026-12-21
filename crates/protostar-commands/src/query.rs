// SPDX-License-Identifier: MIT OR Apache-2.0
//! Queries: they read the comp and never change it. `log.list` reads the
//! session and is answered there.

use protostar_graph::{Comp, ErrorCode, Id, Level, Manifest, ModelError, OutputSpec, Plain, Registry, Result};
use serde_json::{Map, Value as Json, json};

use crate::request::Request;

/// Answers query `req` about `comp`.
pub fn query(comp: &Comp, reg: &Registry, req: &Request) -> Result<Json> {
    match req {
        Request::GraphDescribe(a) => {
            let level = match a.graph {
                None => Level::Root,
                Some(g) if comp.node(g).is_some_and(|n| n.is_group()) => Level::In(g),
                Some(g) => {
                    return Err(ModelError::new(ErrorCode::UnknownId, format!("There is no group {g} in this comp.")));
                }
            };
            describe(comp, level)
        }
        Request::NodeGet(a) => {
            let node = comp.node(a.node).ok_or_else(|| unknown_node(a.node))?;
            let frame = a.frame.unwrap_or(comp.settings.frames.first as f64);
            let mut params = Map::new();
            let mut errors = Vec::new();
            for (name, value) in &node.params {
                params.insert(
                    name.clone(),
                    json!({ "value": value, "at": at_of(comp, reg, a.node, name, frame, &mut errors) }),
                );
            }
            let ports = comp.ports(reg, a.node).ok().map(|p| {
                json!({
                    "inputs": p.inputs.iter().map(|(n, s)| json!({ "name": n, "type": s.ty, "optional": s.optional })).collect::<Vec<_>>(),
                    "outputs": p.outputs.iter().map(|(n, t)| json!({ "name": n, "type": t })).collect::<Vec<_>>(),
                })
            });
            let mut out = json!({
                "id": a.node,
                "name": node.name,
                "type": node.ty,
                "known": comp.manifest(reg, a.node).is_ok(),
                "pos": node.pos,
                "disabled": node.disabled,
                "time": node.time,
                "inputs": inputs(comp, &node.inputs),
                "frame": frame,
                "params": params,
                "ports": ports,
                "group": node.is_group(),
            });
            if !errors.is_empty() {
                out["errors"] = json!(errors);
            }
            Ok(out)
        }
        Request::NodeTypes(a) => {
            let types: Vec<Json> = reg
                .latest_all()
                .filter(|m| a.category.as_ref().is_none_or(|c| m.category.eq_ignore_ascii_case(c)))
                // The parts of a group are made by group.create, not by hand.
                .filter(|m| !a.brief || m.category != "group")
                .filter(|m| a.find.as_ref().is_none_or(|f| crate::friendly::matches(m, f)))
                .map(|m| if a.brief { crate::friendly::brief(m) } else { manifest_json(m) })
                .collect();
            Ok(json!({ "types": types }))
        }
        Request::ParamGet(a) => {
            let node = comp.node(a.node).ok_or_else(|| unknown_node(a.node))?;
            // A knob reads its first target; a float knob over a vector, its
            // first component.
            if let Some(knob) = node.knobs.iter().find(|k| k.name == a.param) {
                let t = &knob.targets[0];
                let inner = comp.node(t.node).ok_or_else(|| unknown_node(t.node))?;
                let value = inner.params.get(&t.param).ok_or_else(|| {
                    ModelError::new(
                        ErrorCode::UnknownParam,
                        format!("{} has no parameter called {}.", inner.name, t.param),
                    )
                })?;
                let frame = a.frame.unwrap_or(comp.settings.frames.first as f64);
                let mut errors = Vec::new();
                let at = at_of(comp, reg, a.node, &a.param, frame, &mut errors);
                let mut out = json!({
                    "node": a.node,
                    "param": a.param,
                    "knob": true,
                    "target": t,
                    "frame": frame,
                    "at": at,
                    "expr": value.has_expr(),
                    "animated": !value.keys().is_empty(),
                });
                add_errors(&mut out, errors);
                return Ok(out);
            }
            let value = node.params.get(&a.param).ok_or_else(|| {
                ModelError::new(ErrorCode::UnknownParam, format!("{} has no parameter called {}.", node.name, a.param))
            })?;
            let frame = a.frame.unwrap_or(comp.settings.frames.first as f64);
            let mut errors = Vec::new();
            let mut out = json!({
                "node": a.node,
                "param": a.param,
                "value": value,
                "frame": frame,
                "at": at_of(comp, reg, a.node, &a.param, frame, &mut errors),
                "animated": !value.keys().is_empty(),
            });
            add_errors(&mut out, errors);
            Ok(out)
        }
        other => Err(ModelError::new(ErrorCode::InvalidValue, format!("{} is not a query.", other.name()))),
    }
}

/// A parameter's value at `frame`, or null with the reason in `errors`. A
/// node of a type this build doesn't know still gives what is stored.
fn at_of(comp: &Comp, reg: &Registry, node: Id, name: &str, frame: f64, errors: &mut Vec<String>) -> Option<Plain> {
    if comp.manifest(reg, node).is_err() {
        return comp.node(node)?.params.get(name)?.at(frame);
    }
    comp.value_at(reg, node, name, frame).map_err(|e| errors.push(e.message)).ok()
}

/// Says why a value is null, when one is.
fn add_errors(out: &mut Json, errors: Vec<String>) {
    if !errors.is_empty() {
        out["errors"] = json!(errors);
    }
}

fn unknown_node(id: Id) -> ModelError {
    ModelError::new(ErrorCode::UnknownNode, format!("There is no node {id} in this comp."))
}

/// Inputs with the source's name beside its id.
fn inputs(comp: &Comp, inputs: &std::collections::BTreeMap<String, Option<protostar_graph::Source>>) -> Json {
    let mut out = Map::new();
    for (input, src) in inputs {
        let v = match src {
            Some(s) => json!({
                "node": s.node,
                "name": comp.node(s.node).map(|n| n.name.as_str()),
                "port": s.port,
            }),
            None => Json::Null,
        };
        out.insert(input.clone(), v);
    }
    Json::Object(out)
}

fn describe(comp: &Comp, level: Level) -> Result<Json> {
    let graph = comp.graph_at(level)?;
    let mut nodes = Vec::new();
    for (id, node) in &graph.nodes {
        let mut n = json!({
            "id": id,
            "name": node.name,
            "type": node.ty,
            "pos": node.pos,
            "inputs": inputs(comp, &node.inputs),
        });
        if node.disabled {
            n["disabled"] = json!(true);
        }
        if node.is_group() {
            n["graph"] = describe(comp, Level::In(*id))?;
        }
        nodes.push(n);
    }
    let backdrops: Vec<Json> = graph
        .backdrops
        .iter()
        .map(|(id, b)| json!({ "id": id, "label": b.label, "rect": b.rect, "colour": b.colour }))
        .collect();
    Ok(json!({ "nodes": nodes, "backdrops": backdrops }))
}

/// A manifest as `node.types` gives it.
pub fn manifest_json(m: &Manifest) -> Json {
    let params: Vec<Json> = m
        .params
        .iter()
        .map(|(name, p)| {
            let mut j = json!({ "name": name, "type": p.ty, "default": p.default, "animatable": p.animatable });
            let fields =
                [("label", &p.label), ("tip", &p.tip), ("term", &p.term), ("unit", &p.unit), ("section", &p.section)];
            for (key, value) in fields {
                if let Some(v) = value {
                    j[key] = json!(v);
                }
            }
            if let Some(r) = p.range {
                j["range"] = json!(r);
            }
            if let Some(v) = p.min {
                j["min"] = json!(v);
            }
            if let Some(v) = p.max {
                j["max"] = json!(v);
            }
            if !p.options.is_empty() {
                j["options"] = json!(p.options);
            }
            if !p.option_tips.is_empty() {
                j["option_tips"] = json!(p.option_tips);
            }
            if let Some(l) = &p.layers {
                j["layers_of"] = json!(l.inputs);
                if l.new {
                    j["new_layer"] = json!(true);
                }
            }
            j
        })
        .collect();
    let outputs: Vec<Json> = m
        .outputs
        .iter()
        .map(|(name, spec)| match spec {
            OutputSpec::Fixed(t) => json!({ "name": name, "type": t }),
            OutputSpec::Same(input) => json!({ "name": name, "type": format!("same:{input}") }),
        })
        .collect();
    json!({
        "type": m.type_ref(),
        "label": m.label,
        "category": m.category,
        "summary": m.summary,
        "inputs": m.inputs.iter().map(|(n, s)| json!({ "name": n, "type": s.ty, "optional": s.optional })).collect::<Vec<_>>(),
        "outputs": outputs,
        "params": params,
    })
}
