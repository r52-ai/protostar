// SPDX-License-Identifier: MIT OR Apache-2.0
//! The colour space a file is in, when its Read hasn't been told: the
//! file's own tag if the config knows it, else the config's file rules (data
//! model, Colour).

use crate::Colour;

/// Attributes a file may name its colour space in, most trusted first:
/// OpenEXR 3.4's `colorInteropID`, then OpenImageIO's `oiio:ColorSpace`
/// (which Houdini's Karma writes).
pub const TAGS: [&str; 2] = ["colorInteropID", "oiio:ColorSpace"];

/// Where an input colour space came from, so the UI can say why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpaceSource {
    /// The file's attribute of this name, holding `value`.
    Tag { attribute: String, value: String },
    /// The config's file rule of this name.
    FileRule(String),
}

/// A file's input colour space: a colour space's own name in the config.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputSpace {
    pub space: String,
    pub source: SpaceSource,
}

impl Colour {
    /// The input colour space of the file at `path`, given its string
    /// attributes (`(name, value)` pairs, as `protostar-io` lists them).
    /// The config's default rule always matches, so there is always an
    /// answer.
    #[must_use]
    pub fn input_space(&self, path: &str, text: &[(String, String)]) -> InputSpace {
        for attribute in TAGS {
            let Some((_, value)) = text.iter().find(|(name, _)| name == attribute) else {
                continue;
            };
            if let Some(space) = self.resolve(value.trim()) {
                return InputSpace {
                    space: space.to_owned(),
                    source: SpaceSource::Tag { attribute: attribute.to_owned(), value: value.clone() },
                };
            }
        }
        let (space, index) = self.config().color_space_from_filepath_with_index(path);
        let rule = self.config().file_rules().name(index).unwrap_or("Default").to_owned();
        InputSpace { space, source: SpaceSource::FileRule(rule) }
    }
}
