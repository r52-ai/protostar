// SPDX-License-Identifier: MIT OR Apache-2.0
//! A lesson's start from a comp that is open, and its answer from what was
//! changed since. Only what a lesson can hold is taken: the rest is named,
//! so nothing travels that the author didn't see.

use std::collections::BTreeMap;

use protostar_graph::registry::DOT;
use protostar_graph::{Comp, Id, ParamValue, Plain, Source};
use serde_json::{Map, Value as Json, json};

use super::package::{
    Allowed, MAX_FRAMES, MAX_NODES, MAX_NOTES, MAX_SIZE, MIN_SIZE, NODES, Step, Trouble, is_node_name,
};

/// What was taken from a comp.
#[derive(Clone, Debug, PartialEq)]
pub struct Captured {
    /// The comp, as a draft holds it.
    pub comp: Json,
    /// The words anyone who gets the lesson can read: nodes' names, notes
    /// and what Text nodes say.
    pub words: Vec<String>,
    /// What was left out, harmlessly.
    pub left: Vec<String>,
}

/// Follows Dots up to what they carry.
fn through_dots(comp: &Comp, mut s: Source) -> Option<Source> {
    for _ in 0..comp.graph.nodes.len() {
        match comp.graph.nodes.get(&s.node) {
            Some(n) if n.ty.id == DOT => s = n.inputs.get("in").cloned().flatten()?,
            Some(_) => return Some(s),
            None => return None,
        }
    }
    None
}

/// Takes the open comp as a lesson's start, looked at from `frame`.
///
/// # Errors
/// Everything in it a lesson can't hold.
pub fn capture(comp: &Comp, frame: f64) -> Result<Captured, Vec<Trouble>> {
    let mut found = Vec::new();
    let mut bad = |at: &str, text: String, hint: &str| found.push(Trouble::new(at, text, Some(hint)));
    let g = &comp.graph;
    let mut left = Vec::new();
    let kept: Vec<(&Id, &protostar_graph::Node)> = g.nodes.iter().filter(|(_, n)| n.ty.id != DOT).collect();
    if g.nodes.len() > kept.len() {
        left.push("Dots: their wires go straight.".to_owned());
    }
    if kept.is_empty() {
        bad("comp", "The comp has no nodes.".into(), "Add the nodes the learner begins with.");
    }
    if kept.len() > MAX_NODES {
        let text = format!("The comp has {} nodes, and a lesson has {MAX_NODES} at most.", kept.len());
        bad("comp", text, "Teach with a smaller one.");
    }
    let s = &comp.settings;
    let f = s.format;
    if f.width > MAX_SIZE[0] || f.height > MAX_SIZE[1] || f.width < MIN_SIZE || f.height < MIN_SIZE {
        let text = format!("The comp is {} by {}.", f.width, f.height);
        bad("comp.format", text, &format!("A lesson's picture is at most {} by {}.", MAX_SIZE[0], MAX_SIZE[1]));
    }
    if s.frames.last - s.frames.first >= MAX_FRAMES {
        let text = format!("The comp runs {} frames.", s.frames.last - s.frames.first + 1);
        bad("comp.frames", text, &format!("A lesson has {MAX_FRAMES} at most: shorten the comp's range."));
    }
    if s.colour != protostar_graph::comp::ColourSettings::default() {
        bad("comp.colour", "The comp uses colours of its own.".into(), "Lessons use ProtoStar's own colour settings.");
    }
    let can = NODES.iter().map(|n| n.manifest().label.as_str()).collect::<Vec<_>>().join(", ");
    let (mut nodes, mut words) = (Vec::new(), Vec::new());
    for (_, n) in &kept {
        let at = format!("comp.{}", n.name);
        if !is_node_name(&n.name) {
            let hint = "Rename it: letters and digits only, beginning with a letter.";
            bad(&at, format!("Guides can't speak of a node called {:?}.", n.name), hint);
        }
        let Some(allowed) = Allowed::of(&n.ty) else {
            let label = super::package::builtins().get(&n.ty).map_or("", |m| m.label.as_str());
            let what = if n.graph.is_some() {
                format!("{} is a group.", n.name)
            } else if label.is_empty() || label == n.name {
                format!("{} is a node lessons can't use.", n.name)
            } else {
                format!("{} is a {label}, which lessons can't use.", n.name)
            };
            bad(&at, what, &format!("They can use {can}."));
            continue;
        };
        if n.disabled {
            bad(&at, format!("{} is off.", n.name), "Turn it on, or take it out.");
        }
        if n.time.is_some() {
            bad(&at, format!("{} has a time range.", n.name), "Lessons can't hold one: take it off.");
        }
        let mut params = Map::new();
        for (k, spec) in &allowed.manifest().params {
            let Some(v) = n.params.get(k) else { continue };
            let at = format!("{at}.{k}");
            let label = spec.label.as_deref().unwrap_or(k);
            let plain = match v {
                ParamValue::Const(p) => p.clone(),
                ParamValue::Split(parts) if parts.iter().all(|p| matches!(p, ParamValue::Const(_))) => Plain::List(
                    parts
                        .iter()
                        .filter_map(|p| if let ParamValue::Const(p) = p { Some(p.clone()) } else { None })
                        .collect(),
                ),
                _ => {
                    let text = format!("{} of {} is animated or has an expression.", label, n.name);
                    bad(&at, text, "Lessons can't hold keys or expressions yet: give it one value.");
                    continue;
                }
            };
            // What it would be anyway needn't travel.
            if spec.check_plain(&spec.default).is_ok_and(|d| d == plain) {
                continue;
            }
            match allowed.value(k, &plain) {
                Ok(v) => {
                    if let Plain::Str(t) = &v
                        && allowed.name == "text"
                        && k == "text"
                    {
                        words.push(t.clone());
                    }
                    params.insert(k.clone(), json!(v));
                }
                Err(why) => bad(&at, format!("{label} of {} {why}.", n.name), "Change it, or put it back."),
            }
        }
        let mut inputs = BTreeMap::new();
        for (k, s) in &n.inputs {
            let Some(s) = s.clone().and_then(|s| through_dots(comp, s)) else { continue };
            if let Some(from) = g.nodes.get(&s.node) {
                inputs.insert(k.clone(), from.name.clone());
            }
        }
        words.push(n.name.clone());
        let mut node = json!({ "name": n.name, "type": allowed.name, "pos": n.pos.map(f64::round) });
        if !params.is_empty() {
            node["params"] = Json::Object(params);
        }
        if !inputs.is_empty() {
            node["inputs"] = json!(inputs);
        }
        nodes.push(node);
    }
    let mut notes = Vec::new();
    for b in g.backdrops.values() {
        let [x, y, w, h] = b.rect;
        let on: Vec<&str> = kept
            .iter()
            .filter(|(_, n)| (x..=x + w).contains(&n.pos[0]) && (y..=y + h).contains(&n.pos[1]))
            .map(|(_, n)| n.name.as_str())
            .collect();
        if on.is_empty() || b.label.trim().is_empty() || notes.len() == MAX_NOTES {
            left.push(format!("The backdrop {:?}, with no node or name.", b.label));
            continue;
        }
        let label: String = b.label.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect();
        words.push(label.clone());
        notes.push(json!({ "label": label, "nodes": on, "colour": b.colour }));
    }
    // The nodes in the viewer, in their slots' order, or else the last one.
    let name = |id: &Id| kept.iter().find(|(i, _)| *i == id).map(|(_, n)| n.name.clone());
    let mut view: Vec<String> = Vec::new();
    for n in comp.viewer.slots.values().filter_map(name) {
        if !view.contains(&n) && view.len() < 9 {
            view.push(n);
        }
    }
    if view.is_empty() {
        let fed: Vec<Id> = kept.iter().flat_map(|(_, n)| n.inputs.values().flatten()).map(|s| s.node).collect();
        view.extend(kept.iter().rfind(|(id, _)| !fed.contains(id)).map(|(_, n)| n.name.clone()));
    }
    if !s.variables.is_empty() {
        left.push("The comp's variables.".into());
    }
    if !found.is_empty() {
        return Err(found);
    }
    let first = s.frames.first;
    #[expect(clippy::cast_possible_truncation, reason = "a frame's number")]
    let frame = (frame.round() as i64).clamp(first, s.frames.last);
    let comp = json!({
        "settings": {
            "format": { "width": f.width, "height": f.height, "aspect": f.aspect },
            "frames": { "first": first, "last": s.frames.last },
            "fps": s.fps,
        },
        "nodes": nodes, "notes": notes, "view": view, "frame": frame,
    });
    Ok(Captured { comp, words, left })
}

/// What was done to get from a start to the comp that is open.
///
/// # Errors
/// What was changed that an answer can't hold: anything but settings.
pub fn answer(start: &Json, comp: &Comp) -> Result<Vec<Step>, Vec<Trouble>> {
    let now = capture(comp, 0.0)?.comp;
    let mut found = Vec::new();
    let mut bad = |text: String| {
        let hint = "An answer only changes settings. Undo it here, or change the start instead.";
        found.push(Trouble::new("answer", text, Some(hint)));
    };
    let list = |v: &Json| v["nodes"].as_array().cloned().unwrap_or_default();
    let (before, after) = (list(start), list(&now));
    let named = |l: &[Json], name: &Json| l.iter().find(|n| n["name"] == *name).cloned();
    let show = |n: &Json| n["name"].as_str().unwrap_or_default().to_owned();
    for n in after.iter().filter(|n| named(&before, &n["name"]).is_none()) {
        bad(format!("{} isn't in the start.", show(n)));
    }
    if ["format", "frames"].iter().any(|k| now["settings"][k] != start["settings"][k]) {
        bad("The comp's format or frames were changed.".into());
    }
    let mut steps = Vec::new();
    for a in &before {
        let name = show(a);
        let Some(b) = named(&after, &a["name"]) else {
            bad(format!("{name} was taken out, or renamed."));
            continue;
        };
        if a["type"] != b["type"] {
            bad(format!("{name} is another kind of node."));
            continue;
        }
        let wires = |n: &Json| n["inputs"].as_object().cloned().unwrap_or_default();
        if wires(a) != wires(&b) {
            bad(format!("{name} is wired another way."));
        }
        let Some(allowed) = a["type"].as_str().and_then(Allowed::named) else { continue };
        for (k, spec) in &allowed.manifest().params {
            let value = |n: &Json| -> Option<Plain> {
                let set = n["params"].get(k).and_then(|v| serde_json::from_value::<Plain>(v.clone()).ok());
                spec.check_plain(&set.unwrap_or_else(|| spec.default.clone())).ok()
            };
            if let (Some(was), Some(is)) = (value(a), value(&b))
                && was != is
            {
                steps.push(Step { node: name.clone(), param: k.clone(), value: is });
            }
        }
    }
    if found.is_empty() { Ok(steps) } else { Err(found) }
}
