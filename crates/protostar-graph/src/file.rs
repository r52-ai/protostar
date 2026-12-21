// SPDX-License-Identifier: MIT OR Apache-2.0
//! The comp file: JSON, written in a fixed layout so git diffs stay small,
//! and saved safely (data model, Files; r52 ADR 0036).
//!
//! The layout: objects that hold other things (the comp, its settings, each
//! graph, each node, a node's parameters, keys) open over several lines; the
//! small values inside them (a constant, an input's source, a key, a point)
//! sit on one line each. Ids and parameters are in sorted order, so the same
//! comp always gives the same bytes. Reading a file this module wrote and
//! writing it again gives the same bytes.
//!
//! Saving writes the previous file to `.bak`, then replaces the comp through
//! craft-atomic: the new file is written beside it, flushed and renamed over
//! it, so a failed save never leaves half a comp.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json};

use crate::comp::{Comp, Settings, Viewer};
use crate::error::{ErrorCode, Result, err};
use crate::graph::Graph;
use crate::id::IdGen;

/// The `format` field of every comp file.
pub const FORMAT: &str = "protostar.comp";
/// The newest file version this build reads and the one it writes.
pub const VERSION: u64 = 1;
/// A comp file's extension.
pub const EXTENSION: &str = "comp";

#[derive(Serialize)]
struct FileOut<'a> {
    format: &'a str,
    version: u64,
    settings: &'a Settings,
    graph: &'a Graph,
    viewer: &'a Viewer,
    #[serde(flatten)]
    extra: &'a Map<String, Json>,
}

#[derive(Deserialize)]
struct FileIn {
    #[allow(dead_code)]
    format: String,
    #[allow(dead_code)]
    version: u64,
    settings: Settings,
    #[serde(default)]
    graph: Graph,
    #[serde(default)]
    viewer: Viewer,
    #[serde(flatten)]
    extra: Map<String, Json>,
}

impl Comp {
    /// The comp as the JSON document its file holds. Command results are
    /// diffs against this document (command API, principle 3).
    pub fn document(&self) -> Json {
        let file = FileOut {
            format: FORMAT,
            version: VERSION,
            settings: &self.settings,
            graph: &self.graph,
            viewer: &self.viewer,
            extra: &self.extra,
        };
        match serde_json::to_value(&file) {
            Ok(v) => v,
            // Every field is plain data with string keys; this can't fail.
            Err(e) => unreachable!("a comp didn't convert to JSON: {e}"),
        }
    }

    /// Replaces the comp's contents with `doc`, a document as
    /// [`Comp::document`] gives it, such as one with a diff applied. The
    /// comp keeps its id generator, so ids it has given out are still never
    /// given out again. A broken document is refused and nothing changes.
    pub fn set_document(&mut self, doc: Json) -> Result<()> {
        let ids = self.ids.clone();
        *self = Self::from_document(doc, ids)?;
        Ok(())
    }

    /// The comp as the text of a comp file.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        write_value(&mut out, &self.document(), &mut Vec::new(), 0);
        out.push('\n');
        out
    }

    /// Reads the text of a comp file. Node types this build doesn't know are
    /// kept unchanged; a file whose structure is broken is refused.
    pub fn from_text(text: &str) -> Result<Comp> {
        Self::from_text_with(text, IdGen::new())
    }

    /// As [`Comp::from_text`], with new ids from `seed`, for tests.
    pub fn from_text_seeded(text: &str, seed: u64) -> Result<Comp> {
        Self::from_text_with(text, IdGen::with_seed(seed))
    }

    fn from_text_with(text: &str, ids: IdGen) -> Result<Comp> {
        let value: Json = serde_json::from_str(text)
            .map_err(|e| err(ErrorCode::IoError, format!("This isn't a comp file: it isn't valid JSON ({e}).")))?;
        Self::from_document(value, ids)
    }

    fn from_document(value: Json, ids: IdGen) -> Result<Comp> {
        match value.get("format").and_then(Json::as_str) {
            Some(FORMAT) => {}
            _ => return Err(err(ErrorCode::IoError, format!("This isn't a comp file: its format isn't {FORMAT}."))),
        }
        match value.get("version").and_then(Json::as_u64) {
            Some(v) if (1..=VERSION).contains(&v) => {}
            Some(v) if v > VERSION => {
                return Err(err(
                    ErrorCode::IoError,
                    format!(
                        "This comp was saved by a newer ProtoStar (file version {v}); this one reads up to {VERSION}."
                    ),
                )
                .hint("Open it in a newer ProtoStar."));
            }
            _ => return Err(err(ErrorCode::IoError, "This comp file has no valid version.")),
        }
        let file: FileIn = serde_json::from_value(value)
            .map_err(|e| err(ErrorCode::IoError, format!("This comp file can't be read: {e}.")))?;
        let mut comp = Comp::with_ids(ids);
        comp.settings = file.settings;
        comp.graph = file.graph;
        comp.viewer = file.viewer;
        comp.extra = file.extra;
        comp.check_structure()?;
        comp.mark_ids();
        Ok(comp)
    }

    /// Opens the comp file at `path`.
    pub fn open(path: &Path) -> Result<Comp> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| err(ErrorCode::IoError, format!("Can't read {}: {e}.", path.display())))?;
        Self::from_text(&text).map_err(|mut e| {
            e.message = format!("{}: {}", path.display(), e.message);
            e
        })
    }

    /// Saves the comp to `path`. A file already there is kept as `.bak`
    /// first; the comp file is then replaced atomically.
    pub fn save(&self, path: &Path) -> Result<()> {
        write_safely(path, self.to_text().as_bytes(), true)
    }
}

/// Writes `bytes` to `path` atomically, never leaving half a file. With
/// `backup`, the file there before is first kept as `path.bak`.
pub fn write_safely(path: &Path, bytes: &[u8], backup: bool) -> Result<()> {
    let io = |what: &str, p: &Path, e: std::io::Error| {
        err(ErrorCode::IoError, format!("Can't {what} {}: {e}.", p.display()))
    };
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| io("make the folder", dir, e))?;
    }
    if backup && path.is_file() {
        let old = std::fs::read(path).map_err(|e| io("read", path, e))?;
        let bak = bak_path(path);
        craft_atomic::atomic_write(&bak, &old).map_err(|e| io("keep a backup at", &bak, e))?;
    }
    craft_atomic::atomic_write(path, bytes).map_err(|e| io("save", path, e))
}

/// `path` with `suffix` after its extension: `a.comp` gives `a.comp.bak`.
pub fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut s: OsString = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// The previous save: `<comp>.bak`.
pub fn bak_path(path: &Path) -> PathBuf {
    with_suffix(path, ".bak")
}

/// Where the comp autosaves: `<comp>.autosave`.
pub fn autosave_path(path: &Path) -> PathBuf {
    with_suffix(path, ".autosave")
}

/// The command log since the last save: `<comp>.journal`.
pub fn journal_path(path: &Path) -> PathBuf {
    with_suffix(path, ".journal")
}

/// The version in a comp's name, from `_v` and digits at the end of its
/// stem: the name before them, the number, and how many digits it had.
pub fn version_of(path: &Path) -> Option<(String, u32, usize)> {
    let stem = path.file_stem()?.to_str()?;
    let digits = stem.chars().rev().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 {
        return None;
    }
    let head = &stem[..stem.len() - digits];
    let base = head.strip_suffix("_v").or_else(|| head.strip_suffix("_V"))?;
    Some((base.to_string(), stem[stem.len() - digits..].parse().ok()?, digits))
}

/// The next version of the comp at `path` that doesn't exist yet:
/// `Wide_v002.comp` gives `Wide_v003.comp`, skipping any already there. A
/// comp with no version starts at `_v001`.
pub fn next_version(path: &Path) -> PathBuf {
    let dir = path.parent().unwrap_or(Path::new(""));
    let (base, mut n, width) = match version_of(path) {
        Some((base, n, width)) => (base, n + 1, width.max(3)),
        None => (path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(), 1, 3),
    };
    loop {
        let candidate = dir.join(format!("{base}_v{n:0width$}.{EXTENSION}"));
        if !candidate.exists() {
            return candidate;
        }
        n += 1;
    }
}

// ---- The layout ----------------------------------------------------------------

/// Whether the value at `path` (the object keys leading to it, `#` for an
/// array item) opens over several lines.
fn opens(path: &[String], v: &Json) -> bool {
    let has_items = match v {
        Json::Object(m) => !m.is_empty(),
        Json::Array(a) => !a.is_empty(),
        _ => false,
    };
    if !has_items {
        return false;
    }
    let last = path.last().map(String::as_str);
    let parent = path.len().checked_sub(2).map(|i| path[i].as_str());
    let animated = || matches!(v, Json::Object(m) if m.contains_key("keys") || m.contains_key("split"));
    match (parent, last) {
        (_, None) => true,
        // A parameter's value: one line, unless it holds keys or dimensions.
        (Some("params"), _) | (Some("split"), _) => animated(),
        // Names chosen by people or nodes: never part of the layout's words.
        (Some("inputs" | "variables" | "slots" | "extra"), _) => false,
        // A node or group, and a look.
        (Some("nodes" | "looks"), _) => true,
        (
            _,
            Some(
                "settings" | "viewer" | "graph" | "nodes" | "backdrops" | "params" | "keys" | "split" | "knobs"
                | "looks" | "set",
            ),
        ) => true,
        _ => false,
    }
}

fn write_value(out: &mut String, v: &Json, path: &mut Vec<String>, depth: usize) {
    if !opens(path, v) {
        write_inline(out, v);
        return;
    }
    let pad = |out: &mut String, d: usize| out.extend(std::iter::repeat_n("  ", d));
    match v {
        Json::Object(m) => {
            out.push_str("{\n");
            for (i, (k, item)) in m.iter().enumerate() {
                pad(out, depth + 1);
                write_string(out, k);
                out.push_str(": ");
                path.push(k.clone());
                write_value(out, item, path, depth + 1);
                path.pop();
                out.push_str(if i + 1 < m.len() { ",\n" } else { "\n" });
            }
            pad(out, depth);
            out.push('}');
        }
        Json::Array(a) => {
            out.push_str("[\n");
            for (i, item) in a.iter().enumerate() {
                pad(out, depth + 1);
                path.push("#".into());
                write_value(out, item, path, depth + 1);
                path.pop();
                out.push_str(if i + 1 < a.len() { ",\n" } else { "\n" });
            }
            pad(out, depth);
            out.push(']');
        }
        _ => write_inline(out, v),
    }
}

fn write_inline(out: &mut String, v: &Json) {
    match v {
        Json::Object(m) => {
            out.push('{');
            for (i, (k, item)) in m.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write_string(out, k);
                out.push_str(": ");
                write_inline(out, item);
            }
            out.push('}');
        }
        Json::Array(a) => {
            out.push('[');
            for (i, item) in a.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write_inline(out, item);
            }
            out.push(']');
        }
        // Numbers, strings, booleans and null as serde_json writes them:
        // floats in their shortest form that reads back exactly.
        other => out.push_str(&other.to_string()),
    }
}

fn write_string(out: &mut String, s: &str) {
    out.push_str(&Json::String(s.to_string()).to_string());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comp_versions_count_up() {
        assert_eq!(version_of(Path::new("Wide_v002.comp")), Some(("Wide".into(), 2, 3)));
        assert_eq!(version_of(Path::new("Wide.comp")), None);
        assert_eq!(version_of(Path::new("Wide_v.comp")), None);
        let dir = std::env::temp_dir().join(format!("protostar-graph-versions-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Wide_v003.comp"), "").unwrap();
        assert_eq!(next_version(&dir.join("Wide_v002.comp")), dir.join("Wide_v004.comp"));
        assert_eq!(next_version(&dir.join("Close.comp")), dir.join("Close_v001.comp"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn related_files_sit_beside_the_comp() {
        let p = Path::new("shots/sh010/sh010_v001.comp");
        assert_eq!(bak_path(p), Path::new("shots/sh010/sh010_v001.comp.bak"));
        assert_eq!(autosave_path(p), Path::new("shots/sh010/sh010_v001.comp.autosave"));
        assert_eq!(journal_path(p), Path::new("shots/sh010/sh010_v001.comp.journal"));
    }
}
