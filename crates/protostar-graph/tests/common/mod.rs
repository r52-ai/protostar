// SPDX-License-Identifier: MIT OR Apache-2.0
//! Node types for the tests: small manifests shaped like shot 1's nodes, and
//! a source and a sink for every port type.

#![allow(dead_code)]

use protostar_graph::{PortType, Registry, TypeRef};

pub const READ: &str = r#"
[node]
id = "test.read"
version = 1
category = "input"
label = "Read"

[ports.outputs]
out = "image"

[params.path]
type = "path"
default = ""
animatable = false

[params.first]
type = "int"
default = 1001
animatable = false
"#;

pub const GRADE: &str = r#"
[node]
id = "test.grade"
version = 1
category = "colour"
label = "Grade"

[ports.inputs]
in = "image"

[ports.outputs]
out = "image"

[params.gain]
type = "colour"
default = [1.0, 1.0, 1.0, 1.0]
range = [0.0, 4.0]

[params.gamma]
type = "float"
default = 1.0
min = 0.0

[params.position]
type = "vec2"
default = [0.0, 0.0]

[shared]
scope = true
"#;

pub const KEYER: &str = r#"
[node]
id = "test.keyer"
version = 1
category = "keyer"
label = "Keyer"

[ports.inputs]
in = "image"
clean_plate = "image?"

[ports.outputs]
out = "image"
matte = "matte"

[params.screen_colour]
type = "colour"
default = [0.0, 1.0, 0.0, 1.0]

[params.strength]
type = "float"
default = 0.6
min = 0.0
max = 1.0
"#;

pub const COPY_MATTE: &str = r#"
[node]
id = "test.copy-matte"
version = 1
category = "matte"
label = "Copy Matte"

[ports.inputs]
in = "image"
matte = "matte"

[ports.outputs]
out = "image"

[params.premultiply]
type = "bool"
default = true
animatable = false
"#;

/// A pass-through node: its output takes its type from `in`, which takes
/// whatever a mask input takes.
pub const DOT: &str = r#"
[node]
id = "test.dot"
version = 1
category = "other"
label = "Dot"

[ports.inputs]
in = "mask"

[ports.outputs]
out = "same:in"
"#;

/// A node of each kind of port: `test.src-<type>` gives one, and
/// `test.sink-<type>` takes one.
pub fn ends(ty: PortType) -> (String, String) {
    let src = format!(
        "[node]\nid = \"test.src-{ty}\"\nversion = 1\ncategory = \"other\"\nlabel = \"Src {ty}\"\n\n[ports.outputs]\nout = \"{ty}\"\n"
    );
    let sink = format!(
        "[node]\nid = \"test.sink-{ty}\"\nversion = 1\ncategory = \"other\"\nlabel = \"Sink {ty}\"\n\n[ports.inputs]\nin = \"{ty}\"\n"
    );
    (src, sink)
}

/// A registry with the group types, the test nodes and every source and sink.
pub fn registry() -> Registry {
    let mut r = Registry::new();
    for text in [READ, GRADE, KEYER, COPY_MATTE, DOT] {
        r.register_toml(text).unwrap();
    }
    for ty in PortType::ALL {
        let (src, sink) = ends(ty);
        r.register_toml(&src).unwrap();
        r.register_toml(&sink).unwrap();
    }
    r
}

pub fn ty(s: &str) -> TypeRef {
    s.parse().unwrap()
}
