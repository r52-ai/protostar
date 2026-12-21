// SPDX-License-Identifier: MIT OR Apache-2.0
//! Which value is being animated (ui-design.md, The animated value; ADR
//! 0066). The one place that says whether a setting can have keys, and
//! which setting K, the timeline's head, the curves and Properties'
//! animation mean.
//!
//! The setting last focused is another thing ([`Fields::focused`]): help
//! follows it whatever it is. A setting that can't change over time never
//! becomes the animated one; the one before it stays.
//!
//! [`Fields::focused`]: crate::fields::Fields::focused

use protostar_graph::manifest::ParamSpec;
use protostar_graph::value::SAME_FRAME;
use protostar_graph::{Comp, Id, ParamValue, Registry, Target};
use serde_json::{Value as Json, json};

use crate::ask::Ask;

/// Why a setting takes no keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The node, or the setting, isn't there.
    Gone,
    /// It has one value for the whole comp.
    Still,
    /// An expression gives it.
    Expression,
}

impl Why {
    /// The reason, in a sentence.
    #[must_use]
    pub fn says(self, name: &str) -> String {
        match self {
            Why::Gone => format!("{name} isn't there any more."),
            Why::Still => format!("{name} can't change over time, so it takes no keys."),
            Why::Expression => format!("An expression gives {name}. Remove it to set keys."),
        }
    }
}

/// Whether a value of `spec`, stored as `stored`, takes keys.
pub(crate) fn takes_keys(spec: &ParamSpec, stored: &ParamValue) -> Result<(), Why> {
    if !spec.animatable {
        Err(Why::Still)
    } else if matches!(stored, ParamValue::Expr(_)) {
        Err(Why::Expression)
    } else {
        Ok(())
    }
}

/// The parameters that hold a setting's value: itself, or a knob's targets.
#[must_use]
pub fn holders(comp: &Comp, node: Id, param: &str) -> Vec<Target> {
    let Some(n) = comp.node(node) else { return Vec::new() };
    match n.knobs.iter().find(|k| k.name == param) {
        Some(k) => k.targets.clone(),
        None => vec![Target { node, param: param.to_owned() }],
    }
}

/// Whether a setting can have keys now.
///
/// # Errors
/// Why it can't.
pub fn may(comp: &Comp, registry: &Registry, node: Id, param: &str) -> Result<(), Why> {
    let held = holders(comp, node, param);
    if held.is_empty() {
        return Err(Why::Gone);
    }
    for t in held {
        let n = comp.node(t.node).ok_or(Why::Gone)?;
        let m = registry.get(&n.ty).ok_or(Why::Gone)?;
        let spec = m.param(&t.param).ok_or(Why::Gone)?;
        takes_keys(spec, n.params.get(&t.param).ok_or(Why::Gone)?)?;
    }
    Ok(())
}

/// A setting's frames with keys, in order, each once.
#[must_use]
pub fn key_frames(comp: &Comp, node: Id, param: &str) -> Vec<f64> {
    let held = holders(comp, node, param);
    let first = held.first().and_then(|t| comp.node(t.node)?.params.get(&t.param));
    first.map(frames).unwrap_or_default()
}

/// A value's frames with keys, in order, each once.
#[must_use]
pub fn frames(v: &ParamValue) -> Vec<f64> {
    let mut f: Vec<f64> = v.keys().iter().map(|k| k.frame).collect();
    f.sort_by(f64::total_cmp);
    f.dedup_by(|a, b| (*a - *b).abs() < SAME_FRAME);
    f
}

/// The animated value: the one touched last, where it takes keys, or the
/// first with keys of the node `shown` in Properties.
#[must_use]
pub fn target(
    comp: &Comp,
    registry: &Registry,
    touched: Option<&(Id, String)>,
    shown: Option<Id>,
) -> Option<(Id, String)> {
    let touched = touched.filter(|(n, p)| may(comp, registry, *n, p).is_ok());
    touched.cloned().or_else(|| keyed(comp, registry, None, shown?))
}

/// The value of `node` whose keys Properties draws: the one touched last,
/// or the first with keys, those used most before the rest.
#[must_use]
pub fn keyed(comp: &Comp, registry: &Registry, touched: Option<&(Id, String)>, node: Id) -> Option<(Id, String)> {
    let n = comp.node(node)?;
    let has = |p: &str| !key_frames(comp, node, p).is_empty() && may(comp, registry, node, p).is_ok();
    if let Some((_, p)) = touched.filter(|(at, p)| *at == node && has(p)) {
        return Some((node, p.clone()));
    }
    let m = registry.get(&n.ty)?;
    let mut all = n.knobs.iter().map(|k| &k.name).chain(&m.quick).chain(n.params.keys());
    all.find(|p| has(p)).map(|p| (node, p.clone()))
}

/// The settings of `node` that take keys, with their labels: what there is
/// to choose from.
#[must_use]
pub fn choices(comp: &Comp, registry: &Registry, node: Id) -> Vec<(String, String)> {
    let Some(n) = comp.node(node) else { return Vec::new() };
    let Some(m) = registry.get(&n.ty) else { return Vec::new() };
    let knobs = n.knobs.iter().map(|k| (k.name.clone(), k.label.clone()));
    let label = |p: &str, s: &ParamSpec| s.label.clone().unwrap_or_else(|| crate::props::humanize(p));
    let own = m.params.iter().map(|(p, s)| (p.clone(), label(p, s)));
    knobs.chain(own).filter(|(p, _)| may(comp, registry, node, p).is_ok()).collect()
}

/// A setting's name as Properties has it.
#[must_use]
pub fn label(comp: &Comp, registry: &Registry, node: Id, param: &str) -> String {
    let n = comp.node(node);
    let knob = n.and_then(|n| n.knobs.iter().find(|k| k.name == param)).map(|k| k.label.clone());
    let own = || registry.get(&n?.ty)?.param(param)?.label.clone();
    knob.or_else(own).unwrap_or_else(|| crate::props::humanize(param))
}

/// Adds a key at `frame` to a setting, or removes the one there, as one
/// undo step. Nothing where it takes no keys.
#[must_use]
pub fn toggle(comp: &Comp, registry: &Registry, node: Id, param: &str, frame: f64) -> Option<Ask> {
    may(comp, registry, node, param).ok()?;
    let held = holders(comp, node, param);
    let mut requests: Vec<Json> = held.iter().filter_map(|t| toggle_one(comp, t.node, &t.param, frame)).collect();
    Some(if requests.len() == 1 {
        Ask::send(requests.remove(0))
    } else {
        Ask::Together { label: format!("Key {}.{param}", comp.label(node)), requests, at: None }
    })
}

/// What adds a key to one parameter at `frame`, or removes the one there.
fn toggle_one(comp: &Comp, node: Id, param: &str, frame: f64) -> Option<Json> {
    let keys = comp.node(node)?.params.get(param)?.keys();
    let here: Vec<Id> = keys.iter().filter(|k| (k.frame - frame).abs() < SAME_FRAME).map(|k| k.id).collect();
    Some(if here.is_empty() {
        json!({"cmd": "param.animate", "node": node, "param": param, "frame": frame})
    } else if here.len() == keys.len() {
        json!({"cmd": "param.remove_animation", "node": node, "param": param, "frame": frame})
    } else {
        json!({"cmd": "key.remove", "keys": here})
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use protostar_commands::Session;

    #[test]
    fn only_what_changes_over_time_is_animated() {
        let (reg, _) = protostar_nodes::standard();
        let mut s = Session::new(reg);
        s.journal = false;
        let r = s.handle(json!({"cmd": "node.add", "type": "protostar.merge@1", "name": "Merge"}), "cli");
        let m: Id = serde_json::from_value(r["result"]["id"].clone()).unwrap();
        let at = |s: &Session, p: &str| may(s.comp(), s.registry(), m, p);
        assert_eq!(at(&s, "mix"), Ok(()));
        for p in ["output", "a_layer", "b_layer", "operation"] {
            assert_eq!(at(&s, p), Err(Why::Still), "{p}");
            assert_eq!(toggle(s.comp(), s.registry(), m, p, 1.0), None, "{p} takes no key");
            let touched = (m, p.to_owned());
            assert_eq!(target(s.comp(), s.registry(), Some(&touched), Some(m)), None, "{p}");
        }
        assert_eq!(at(&s, "nothing"), Err(Why::Gone));
        assert_eq!(choices(s.comp(), s.registry(), m), [("mix".to_owned(), "Mix".to_owned())]);

        // With keys on Mix, a setting that can't be animated gives way to it.
        s.handle(json!({"cmd": "param.animate", "node": m, "param": "mix", "frame": 1001}), "cli");
        let touched = (m, "output".to_owned());
        assert_eq!(target(s.comp(), s.registry(), Some(&touched), Some(m)), Some((m, "mix".into())));

        let r = s.handle(json!({"cmd": "param.set_expr", "node": m, "param": "mix", "expr": "frame / 10"}), "cli");
        assert_eq!(r["ok"], json!(true), "{r}");
        assert_eq!(at(&s, "mix"), Err(Why::Expression));
        assert_eq!(target(s.comp(), s.registry(), Some(&(m, "mix".into())), Some(m)), None);
    }
}
