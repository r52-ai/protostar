// SPDX-License-Identifier: MIT OR Apache-2.0
//! What makes the API easy to write by hand, or by an agent: node types by
//! their everyday names, nodes by name where an id is asked for, and the
//! short list of types. A request is rewritten to its exact form before it
//! is read, so the log and journal hold only exact requests.

use protostar_graph::{Comp, ErrorCode, Id, Manifest, ModelError, Registry, Result, TypeRef};
use serde_json::{Map, Value as Json, json};

/// How to build a comp, for whoever is new to it: `guide.get` of
/// `compositing`.
pub const PLAYBOOK: &str = include_str!("../../../docs/compositing-playbook.md");

/// The type `said` means: `protostar.grade@1`, `protostar.grade`, `grade`,
/// or `Grade`; otherwise what another app calls it, when only one type is
/// called that.
pub fn find_type(reg: &Registry, said: &str) -> Option<TypeRef> {
    if let Ok(t) = said.parse::<TypeRef>() {
        return Some(t);
    }
    if let Some(m) = reg.latest(said) {
        return Some(m.type_ref());
    }
    let key = plain(said);
    let only = |test: &dyn Fn(&Manifest) -> bool| {
        let mut found = reg.latest_all().filter(|m| test(m));
        match (found.next(), found.next()) {
            (Some(m), None) => Some(m.type_ref()),
            _ => None,
        }
    };
    only(&|m| plain(m.id.rsplit('.').next().unwrap_or(&m.id)) == key || plain(&m.label) == key)
        .or_else(|| only(&|m| m.aka.iter().any(|a| plain(a) == key)))
}

/// Letters and digits only, in lower case: `Edge Blur` is `edge-blur`.
fn plain(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Whether the type is called anything like `words`.
pub fn matches(m: &Manifest, words: &str) -> bool {
    let all = std::iter::once(m.id.as_str())
        .chain([m.label.as_str(), m.category.as_str()])
        .chain(m.aka.iter().map(String::as_str))
        .map(plain)
        .collect::<Vec<_>>();
    words.split_whitespace().map(plain).any(|w| !w.is_empty() && all.iter().any(|a| a.contains(&w)))
}

/// A type in a few words: what it is for, and what it connects and sets.
pub fn brief(m: &Manifest) -> Json {
    let about = protostar_nodes::BUILTINS
        .iter()
        .find(|b| format!("protostar.{}", b.folder) == m.id)
        .and_then(|b| about(b.lesson))
        // A built-in type with no lesson, as the Dot, says it in its summary.
        .or_else(|| m.summary.clone().filter(|s| !s.contains('{')));
    json!({
        "type": m.type_ref(),
        "label": m.label,
        "category": m.category,
        "about": about,
        "aka": m.aka,
        "inputs": m.inputs.iter().map(|(n, s)| if s.optional { format!("{n}?") } else { n.clone() }).collect::<Vec<_>>(),
        "outputs": m.outputs.iter().map(|(n, _)| n).collect::<Vec<_>>(),
        "params": m.params.iter().map(|(n, _)| n).collect::<Vec<_>>(),
    })
}

/// The first sentence of a lesson's first paragraph, after its title. The
/// text may have come out of a Windows checkout with CRLF line endings.
fn about(lesson: &str) -> Option<String> {
    let mut paragraphs = lesson.split("\n\n").flat_map(|p| p.split("\r\n\r\n"));
    paragraphs.nth(1).map(first_sentence)
}

fn first_sentence(p: &str) -> String {
    let p = p.split_whitespace().collect::<Vec<_>>().join(" ");
    p.find(". ").map_or(p.clone(), |i| p[..=i].to_owned())
}

/// Rewrites request `name`'s fields to their exact forms.
///
/// # Errors
/// When a node type isn't one this build has.
pub fn normalise(obj: &mut Map<String, Json>, name: &str, comp: &Comp, reg: &Registry) -> Result<()> {
    if name == "node.add" {
        exact_type(obj, reg)?;
    }
    if name == "graph.build" {
        if let Some(nodes) = obj.get_mut("nodes").and_then(Json::as_array_mut) {
            for n in nodes.iter_mut().filter_map(Json::as_object_mut) {
                exact_type(n, reg)?;
            }
        }
        // Its inputs are names already, and it makes the names itself.
        return id_at(obj, "graph", comp);
    }
    for key in ["node", "source", "group", "graph"] {
        id_at(obj, key, comp)?;
    }
    if let Some(list) = obj.get_mut("nodes").and_then(Json::as_array_mut) {
        for v in list {
            if let Some(id) = v.as_str().and_then(|s| id_of(s, comp)) {
                *v = json!(id);
            }
        }
    }
    if name == "node.add"
        && let Some(inputs) = obj.get_mut("inputs").and_then(Json::as_object_mut)
    {
        for v in inputs.values_mut() {
            let Some(s) = v.as_str() else {
                if let Some(o) = v.as_object_mut() {
                    id_at(o, "node", comp)?;
                }
                continue;
            };
            if let Some(id) = id_of(s, comp) {
                *v = json!({ "node": id });
            } else if let Some((n, port)) = s.rsplit_once(':')
                && let Some(id) = id_of(n, comp)
            {
                *v = json!({ "node": id, "port": port });
            }
        }
    }
    Ok(())
}

fn exact_type(obj: &mut Map<String, Json>, reg: &Registry) -> Result<()> {
    let Some(said) = obj.get("type").and_then(Json::as_str) else { return Ok(()) };
    match find_type(reg, said) {
        Some(t) => {
            obj.insert("type".into(), json!(t));
            Ok(())
        }
        None => {
            let near: Vec<String> =
                reg.latest_all().filter(|m| matches(m, said)).map(|m| m.type_ref().to_string()).take(5).collect();
            let hint = if near.is_empty() {
                "node.types with brief lists every type.".to_owned()
            } else {
                format!("Did you mean {}?", near.join(" or "))
            };
            Err(ModelError::new(ErrorCode::UnknownType, format!("There is no node type called {said}.")).hint(hint))
        }
    }
}

fn id_at(obj: &mut Map<String, Json>, key: &str, comp: &Comp) -> Result<()> {
    let Some(said) = obj.get(key).and_then(Json::as_str) else { return Ok(()) };
    let Some(id) = id_of(said, comp) else {
        return Err(ModelError::new(ErrorCode::UnknownNode, format!("There is no node called {said}."))
            .hint("graph.describe lists the nodes. Two groups may each have one by that name: then give its id."));
    };
    obj.insert(key.into(), json!(id));
    Ok(())
}

/// The node `said` names: an id as it is, or a node's name, in the comp's
/// own graph first, then in a group when only one node is called that.
fn id_of(said: &str, comp: &Comp) -> Option<Id> {
    if let Ok(id) = said.parse() {
        return Some(id);
    }
    if let Some((id, _)) = comp.graph.nodes.iter().find(|(_, n)| n.name == said) {
        return Some(*id);
    }
    let mut inside = comp
        .graph
        .groups()
        .into_iter()
        .flat_map(|(_, g)| g.nodes.iter().filter(|(_, n)| n.name == said).map(|(id, _)| *id).collect::<Vec<_>>());
    match (inside.next(), inside.next()) {
        (Some(id), None) => Some(id),
        _ => None,
    }
}

#[cfg(test)]
mod about_tests {
    use super::about;

    #[test]
    fn a_lessons_first_sentence_whatever_its_line_endings() {
        let lf = "# Pin\n\nPin puts corners where you say, as a card\nturned. More here.\n\n## Using it\n";
        assert_eq!(about(lf).as_deref(), Some("Pin puts corners where you say, as a card turned."));
        assert_eq!(about(&lf.replace('\n', "\r\n")), about(lf));
    }
}
