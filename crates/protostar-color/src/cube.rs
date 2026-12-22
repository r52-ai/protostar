// SPDX-License-Identifier: MIT OR Apache-2.0
//! A display-ready cube replaces the display transform. Parse a snapshot with
//! OCIO's cube readers so different jobs can use different revisions of a
//! file at the same path without clearing OCIO's process-wide file cache.

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use ocio::fileformats::FormatRegistry;
use ocio::{ColorSpaceTransform, GroupTransform, Interpolation, Processor, TransformDirection};

use crate::{Colour, ColourError, Result, Transform};

#[derive(Debug)]
pub(crate) struct Cube {
    path: String,
    tetrahedral: bool,
    group: GroupTransform,
    transforms: HashMap<(String, String), Arc<Transform>>,
}

fn read_cube(path: &str, tetrahedral: bool) -> Result<GroupTransform> {
    const LIMIT: u64 = 96 * 1024 * 1024;
    if !Path::new(path).extension().is_some_and(|x| x.eq_ignore_ascii_case("cube")) {
        return Err(ColourError("choose a .cube file".into()));
    }
    let mut bytes = Vec::new();
    let file = std::fs::File::open(path).map_err(|e| ColourError(e.to_string()))?;
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err(ColourError("expected a regular file".into()));
    }
    file.take(LIMIT + 1).read_to_end(&mut bytes).map_err(|e| ColourError(e.to_string()))?;
    if bytes.len() as u64 > LIMIT {
        return Err(ColourError("the cube exceeds 96 MiB".into()));
    }
    let interp = if tetrahedral { Interpolation::Tetrahedral } else { Interpolation::Linear };
    let mut errors = Vec::new();
    for format in FormatRegistry::instance().formats_for_extension("cube") {
        match format.read(&bytes, path, interp) {
            Ok(file) => {
                let mut three = false;
                for t in &file.group.transforms {
                    let values = match t {
                        ocio::Transform::Lut1D(lut) => &lut.values,
                        ocio::Transform::Lut3D(lut) => {
                            three = true;
                            &lut.values
                        }
                        _ => continue,
                    };
                    if !values.iter().all(|v| v.is_finite()) {
                        return Err(ColourError("the cube contains non-finite values".into()));
                    }
                }
                if tetrahedral && !three {
                    return Err(ColourError("select Linear for a 1D cube".into()));
                }
                return Ok(file.group);
            }
            Err(e) => errors.push(e.to_string()),
        }
    }
    Err(ColourError(format!("invalid .cube file. {}", errors.join(" "))))
}

impl Colour {
    /// Discard the current display LUT after a file change or manual reload.
    /// A range render owns its own Colour and keeps a single snapshot.
    pub fn forget_cube(&self) {
        *self.cube.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }

    /// Convert image RGB to the cube's expected input, then apply the cube
    /// once. The result is already display encoded. Alpha is untouched.
    pub fn display_cube(&self, from: &str, input: &str, path: &str, tetrahedral: bool) -> Result<Arc<Transform>> {
        let mut slot = self.cube.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !slot.as_ref().is_some_and(|c| c.path == path && c.tetrahedral == tetrahedral) {
            let group = read_cube(path, tetrahedral).map_err(|e| ColourError(format!("Display LUT {path} — {e}")))?;
            *slot = Some(Cube { path: path.into(), tetrahedral, group, transforms: HashMap::new() });
        }
        let cube = slot.as_mut().expect("loaded above");
        let key = (from.to_owned(), input.to_owned());
        if let Some(t) = cube.transforms.get(&key) {
            return Ok(t.clone());
        }
        let config = self.config();
        for name in [from, input] {
            if !config.get_color_space(name).is_some_and(|s| !s.is_data()) {
                return Err(ColourError(format!("Display LUT needs a colour space. Check {name}.")));
            }
        }
        let mut group = cube.group.clone();
        group.prepend(ColorSpaceTransform::new(from, input));
        let p =
            Processor::from_transform(config, config.current_context(), &group.into(), TransformDirection::Forward)?;
        let t = Arc::new(Transform::new(p));
        cube.transforms.insert(key, t.clone());
        Ok(t)
    }
}
