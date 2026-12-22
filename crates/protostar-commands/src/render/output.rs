// SPDX-License-Identifier: MIT OR Apache-2.0
//! Check one entire render before any worker can create a file. Read and
//! Write paths and the encoder menus are constant in the v1 manifests.
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use protostar_graph::{Comp, ErrorCode, Id, ModelError, Node, ParamValue, Plain, Result};
use protostar_io::sequence::Sequence;
use protostar_nodes::write::Encoding;

use super::{err, sources, unknown_node};

fn setting<'a>(node: &'a Node, key: &str) -> Result<&'a str> {
    match node.params.get(key) {
        None => Ok(""),
        Some(ParamValue::Const(Plain::Str(s))) => Ok(s),
        _ => Err(err(ErrorCode::InvalidValue, format!("{}.{} must be constant to plan a render.", node.name, key))),
    }
}

fn path_of(comp: &Comp, node: &Node) -> Result<String> {
    Ok(protostar_engine::expand(setting(node, "path")?, &comp.settings.variables))
}

/// Also used to describe the actual encoder before the artist presses Render.
pub fn encoding(comp: &Comp, node: &Node) -> Result<Encoding> {
    Encoding::resolve(&path_of(comp, node)?, setting(node, "file_type")?, setting(node, "codec")?)
        .map_err(|why| err(ErrorCode::InvalidValue, format!("{} {why}.", node.name)))
}

#[derive(Debug, Eq, PartialEq, Hash)]
enum Identity {
    Name(String),
    // Comparing the OS file identity catches hard links. A digest keeps
    // file handles out of long-running jobs. A tie only refuses a render.
    File(u64),
}

fn io(path: &Path, e: std::io::Error) -> ModelError {
    err(ErrorCode::IoError, format!("Can't check {} before rendering. {e}", path.display()))
}

fn absolute(path: &Path) -> Result<PathBuf> {
    std::path::absolute(path).map_err(|e| io(path, e))
}

fn names(path: &Path) -> Result<Vec<Identity>> {
    let mut keys = vec![];
    let resolved = match path.canonicalize() {
        Ok(resolved) => {
            let handle = same_file::Handle::from_path(path).map_err(|e| io(path, e))?;
            let mut h = DefaultHasher::new();
            handle.hash(&mut h);
            keys.push(Identity::File(h.finish()));
            resolved
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {
            // A destination may be in a folder the writer has yet to make.
            let mut tail = vec![];
            let mut dir = path;
            loop {
                let Some(name) = dir.file_name() else { break path.to_owned() };
                tail.push(name);
                let Some(parent) = dir.parent() else { break path.to_owned() };
                dir = parent;
                match dir.canonicalize() {
                    Ok(base) => break base.join(tail.into_iter().rev().collect::<PathBuf>()),
                    Err(e) if e.kind() == ErrorKind::NotFound => (),
                    Err(e) => return Err(io(dir, e)),
                }
            }
        }
        Err(e) => return Err(io(path, e)),
    };
    keys.push(Identity::Name(resolved.to_string_lossy().replace('\\', "/").to_lowercase()));
    Ok(keys)
}

#[derive(Default)]
pub(super) struct Plan {
    inputs: HashMap<Identity, Arc<str>>,
    outputs: HashSet<Identity>,
}

impl Plan {
    pub(super) fn conflicts(&self, other: &Self) -> bool {
        !self.outputs.is_disjoint(&other.outputs)
            || self.outputs.iter().any(|k| other.inputs.contains_key(k))
            || self.inputs.keys().any(|k| other.outputs.contains(k))
    }

    pub(super) fn new(comp: &Comp, id: Id, first: i64, last: i64, single_frame: bool) -> Result<Self> {
        let node = comp.node(id).ok_or_else(|| unknown_node(id))?;
        let invalid = |why: String| err(ErrorCode::InvalidValue, why);
        if !node.ty.is("protostar.write") || first > last {
            return Err(invalid("Choose a Write and a forward range.".to_owned()));
        }
        // Commands pass frames to the engine as f64. Adjacent frames beyond
        // this point can round to the same file name.
        if first < -(1_i64 << 53) || last > 1_i64 << 53 {
            return Err(invalid("The frame numbers cannot be represented exactly.".to_owned()));
        }
        let enc = encoding(comp, node)?;
        protostar_nodes::write::check_lut(comp, node, enc).map_err(|e| invalid(e.to_string()))?;
        if protostar_nodes::write::youtube(node, enc) && !path_of(comp, node)?.to_ascii_lowercase().ends_with(".mp4") {
            return Err(invalid("YouTube SDR requires an .mp4 destination.".to_owned()));
        }
        let to = Sequence::parse(&absolute(Path::new(&path_of(comp, node)?))?);
        if single_frame && to.is_movie() {
            return Err(invalid(format!("{} writes a movie, which can't be written one frame at a time.", node.name))
                .hint("Use render.range for a movie or give render.frame a still image path."));
        }
        if first < last && to.is_single() {
            return Err(invalid(format!(
                "{} names one file, so each of these frames would replace the last.",
                node.name
            ))
            .hint("Put #### in its path for the frame number, as in shot.####.exr, or render one frame."));
        }
        let mut plan = Self::default();
        if let Some(lut) = &comp.settings.colour.display_lut {
            let path = protostar_engine::expand(&lut.path, &comp.settings.variables);
            if !path.is_empty() {
                for key in names(&absolute(Path::new(&path))?)? {
                    plan.inputs.insert(key, Arc::from("the display LUT"));
                }
            }
        }
        // Sound can come from a completely separate movie. Reserve it even
        // when it isn't a Read in this graph, including aliases and hard links.
        if to.is_movie() {
            let raw = setting(node, "audio_path")?;
            if !raw.is_empty() {
                let path = protostar_engine::expand(raw, &comp.settings.variables);
                for key in names(&absolute(Path::new(&path))?)? {
                    plan.inputs.insert(key, Arc::from("the sound source"));
                }
            }
            if let Some(sound) =
                protostar_nodes::write::soundtrack(comp, node, first).map_err(|e| invalid(e.to_string()))?
            {
                sound.check(comp.settings.fps, first.abs_diff(last) + 1).map_err(|e| invalid(e.to_string()))?;
            }
        }
        // Include every on-disk member, even outside the output range.
        // Offsets, held images and retiming break frame-to-frame comparison.
        for read in sources(comp, id) {
            let source = path_of(comp, read)?;
            if source.is_empty() {
                continue;
            }
            let from = Sequence::parse(&absolute(Path::new(&source))?);
            let name: Arc<str> = Arc::from(read.name.as_str());
            let mut protect = |frame| -> Result<()> {
                for key in names(&from.path(frame))? {
                    plan.inputs.insert(key, Arc::clone(&name));
                }
                Ok(())
            };
            if from.is_single() || from.is_movie() {
                protect(first)?;
            } else {
                for f in from.frames().map_err(|e| err(ErrorCode::IoError, e.to_string()))? {
                    protect(f)?;
                }
            }
        }
        for f in first..=if to.is_movie() { first } else { last } {
            let path = to.path(f);
            for key in names(&path)? {
                if let Some(source) = plan.inputs.get(&key) {
                    if &**source == "the display LUT" {
                        return Err(invalid(format!(
                            "{} would overwrite the display LUT at {}.",
                            node.name,
                            path.display()
                        )));
                    }
                    return Err(invalid(format!(
                        "{} would write over the footage {} reads at {}.",
                        node.name,
                        source,
                        path.display()
                    ))
                    .hint("Give the Write a file of its own."));
                }
                if !plan.outputs.insert(key) {
                    return Err(invalid(format!("Two frames would replace the same file at {}.", path.display())));
                }
            }
        }
        Ok(plan)
    }
}

/// Check before asking permission to replace existing output. The command
/// checks again at dispatch, including any jobs started since confirmation.
pub fn preflight(comp: &Comp, id: Id, first: i64, last: i64) -> Result<()> {
    Plan::new(comp, id, first, last, false).map(drop)
}
