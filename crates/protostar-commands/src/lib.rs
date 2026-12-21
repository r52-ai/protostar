// SPDX-License-Identifier: MIT OR Apache-2.0
//! ProtoStar's command layer (`design/specs/command-api.md`): the one way a
//! comp changes. Requests arrive as JSON from the UI, the CLI, MCP or Python;
//! commands are validated, applied whole or not at all, logged for undo and
//! answered with a JSON Patch against the comp file's document.

pub mod analysis;
pub mod apply;
mod build;
pub mod checks;
pub mod examples;
pub mod first_pass;
mod friendly;
pub use friendly::brief;
pub mod keep;
mod learning;
pub mod lessons;
pub mod library;
pub mod query;
pub mod recipes;
pub mod render;
pub mod request;
pub mod session;

pub use render::Device;
pub use request::{CATALOG, Entry, Kind, Request, entry};
use serde_json::{Value as Json, json};
pub use session::{ChangesetView, LogEntry, Reader, Session, error_json};

/// The JSON Schema of every request, keyed by name, as the surfaces are
/// generated from it. Each carries its kind and one-line description.
pub fn schema() -> Json {
    let mut requests = serde_json::Map::new();
    for e in CATALOG {
        let mut s = serde_json::to_value((e.schema)()).unwrap_or(Json::Null);
        if let Some(o) = s.as_object_mut() {
            o.insert("description".into(), json!(e.doc));
            o.insert("x-kind".into(), json!(e.kind));
            if let Some(w) = request::writes(e.name) {
                o.insert("x-writes".into(), json!(w));
            }
        }
        requests.insert(e.name.to_string(), s);
    }
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "ProtoStar command API",
        "envelope": {
            "base_rev": "Optional: refuse the command if the comp has moved past this revision.",
            "changeset": "Optional: apply to this change set's staged copy.",
        },
        "requests": requests,
    })
}
