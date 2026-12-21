// SPDX-License-Identifier: MIT OR Apache-2.0
//! Node types: `id@version` references and the registry of manifests.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::manifest::{Manifest, is_type_id};

/// The group type: a node that holds a graph.
pub const GROUP: &str = "protostar.group";
/// Inside a group, one of its inputs. The node's name is the input's name.
pub const INPUT: &str = "protostar.input";
/// Inside a group, its output.
pub const OUTPUT: &str = "protostar.output";
/// A joint in a wire, as Nuke's Dot: it bends a wire and branches it, and
/// passes what it is given through. Its input takes any type.
pub const DOT: &str = "protostar.dot";

/// A node type as a comp records it: `protostar.blur@2`.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TypeRef {
    pub id: String,
    pub version: u32,
}

impl TypeRef {
    pub fn new(id: &str, version: u32) -> Self {
        Self { id: id.to_string(), version }
    }

    pub fn is(&self, id: &str) -> bool {
        self.id == id
    }
}

impl fmt::Display for TypeRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}", self.id, self.version)
    }
}

impl fmt::Debug for TypeRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl FromStr for TypeRef {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let bad = || format!("{s:?} is not a node type: write it as id@version, such as protostar.blur@2");
        let (id, version) = s.split_once('@').ok_or_else(bad)?;
        let version: u32 = version.parse().map_err(|_| bad())?;
        if !is_type_id(id) || version == 0 || s.ends_with("@0") {
            return Err(bad());
        }
        // Only the plain form reads back as itself: no leading zeros or signs.
        let tr = TypeRef::new(id, version);
        if tr.to_string() != s {
            return Err(bad());
        }
        Ok(tr)
    }
}

impl Serialize for TypeRef {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl schemars::JsonSchema for TypeRef {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "TypeRef".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "pattern": "^[a-z][a-z0-9-]*\\.[a-z][a-z0-9-]*@[1-9][0-9]*$",
            "description": "A node type and version, such as protostar.grade@1."
        })
    }
}

impl<'de> Deserialize<'de> for TypeRef {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// The node types this build knows, every version of each.
#[derive(Clone, Debug, Default)]
pub struct Registry {
    types: BTreeMap<String, BTreeMap<u32, Arc<Manifest>>>,
}

impl Registry {
    /// A registry with no types at all.
    pub fn empty() -> Self {
        Self::default()
    }

    /// A registry with the group types, which every comp may use.
    pub fn new() -> Self {
        let mut r = Self::empty();
        for text in [GROUP_TOML, INPUT_TOML, OUTPUT_TOML, DOT_TOML] {
            match Manifest::parse(text) {
                Ok(m) => {
                    let _ = r.register(m);
                }
                Err(e) => unreachable!("a built-in manifest doesn't read: {e}"),
            }
        }
        r
    }

    /// Adds a type. The same id and version twice is refused.
    pub fn register(&mut self, manifest: Manifest) -> Result<Arc<Manifest>, String> {
        let versions = self.types.entry(manifest.id.clone()).or_default();
        if versions.contains_key(&manifest.version) {
            return Err(format!("{} is registered already", manifest.type_ref()));
        }
        let m = Arc::new(manifest);
        versions.insert(m.version, m.clone());
        Ok(m)
    }

    /// Reads a `node.toml` and adds its type.
    pub fn register_toml(&mut self, text: &str) -> Result<Arc<Manifest>, String> {
        self.register(Manifest::parse(text)?)
    }

    /// Registers every `node.toml` in the folders directly inside `dir`, as
    /// in `nodes/<name>/node.toml`. Returns how many were added.
    pub fn register_dir(&mut self, dir: &std::path::Path) -> Result<usize, String> {
        let entries = std::fs::read_dir(dir).map_err(|e| format!("can't read {}: {e}", dir.display()))?;
        let mut paths: Vec<std::path::PathBuf> =
            entries.flatten().map(|e| e.path().join("node.toml")).filter(|p| p.is_file()).collect();
        paths.sort();
        for path in &paths {
            let text = std::fs::read_to_string(path).map_err(|e| format!("can't read {}: {e}", path.display()))?;
            self.register_toml(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        Ok(paths.len())
    }

    pub fn get(&self, ty: &TypeRef) -> Option<&Arc<Manifest>> {
        self.types.get(&ty.id)?.get(&ty.version)
    }

    /// The newest version of a type.
    pub fn latest(&self, id: &str) -> Option<&Arc<Manifest>> {
        self.types.get(id)?.values().next_back()
    }

    /// Every type, newest version of each, by id.
    pub fn latest_all(&self) -> impl Iterator<Item = &Arc<Manifest>> {
        self.types.values().filter_map(|v| v.values().next_back())
    }
}

/// A group: its ports come from the Input and Output nodes inside it, and it
/// has the shared controls around its whole result (data model, Decided 4).
const GROUP_TOML: &str = r#"
[node]
id = "protostar.group"
version = 1
category = "group"
label = "Group"
summary = "A graph in one node"

[shared]
scope = true
"#;

/// A Dot: one input of any type, given out unchanged.
const DOT_TOML: &str = r#"
[node]
id = "protostar.dot"
version = 1
category = "other"
label = "Dot"
summary = "Bends or branches a wire, and passes what it is given through unchanged"
aka = ["Dot", "Elbow", "Reroute", "Knot", "Pipe joint"]

[ports.inputs]
in = "image?"

[ports.outputs]
out = "same:in"
"#;

/// One of a group's inputs. Its name is the input's name; `type` is the
/// input's type.
const INPUT_TOML: &str = r#"
[node]
id = "protostar.input"
version = 1
category = "group"
label = "Input"

[params.type]
type = "enum"
options = ["image", "mask", "matte", "deep", "camera", "geometry", "data"]
default = "image"
animatable = false
label = "Type"
tip = "What this input of the group takes."

[params.optional]
type = "bool"
default = false
animatable = false
label = "Optional"
tip = "Whether the group works with nothing connected here."
"#;

/// One of a group's outputs: `port` is its name, `out` for the main one;
/// `type` is its type.
const OUTPUT_TOML: &str = r#"
[node]
id = "protostar.output"
version = 1
category = "group"
label = "Output"

[params.port]
type = "string"
default = "out"
animatable = false
label = "Port"
tip = "Which of the group's outputs this is: out for the main one, or another name, such as matte."

[params.type]
type = "enum"
options = ["image", "mask", "matte", "deep", "camera", "geometry", "data"]
default = "image"
animatable = false
label = "Type"
tip = "What the group gives out."
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_refs_read_and_print() {
        let t: TypeRef = "protostar.blur@2".parse().unwrap();
        assert_eq!((t.id.as_str(), t.version), ("protostar.blur", 2));
        assert_eq!(t.to_string(), "protostar.blur@2");
        for bad in ["protostar.blur", "protostar.blur@", "protostar.blur@0", "protostar.blur@02", "blur@1", "@1"] {
            assert!(bad.parse::<TypeRef>().is_err(), "{bad}");
        }
    }

    #[test]
    fn the_registry_keeps_every_version() {
        let mut r = Registry::new();
        assert!(r.latest(GROUP).is_some());
        let v1 = crate::manifest::tests::BLUR.replace("version = 2", "version = 1");
        r.register_toml(&v1).unwrap();
        r.register_toml(crate::manifest::tests::BLUR).unwrap();
        assert_eq!(r.latest("protostar.blur").unwrap().version, 2);
        assert!(r.get(&"protostar.blur@1".parse().unwrap()).is_some());
        assert!(r.register_toml(crate::manifest::tests::BLUR).is_err());
    }
}
