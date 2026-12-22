// SPDX-License-Identifier: MIT OR Apache-2.0
//! ProtoStar's colour management, through the `ocio` crate (ADRs 0009 and
//! 0014): the comp's OCIO config, the transforms between its colour spaces
//! and to its displays, run on the CPU or handed to the engine as WGSL, and
//! the input colour space of a file.
//!
//! ```
//! use protostar_color::Colour;
//! let colour = Colour::load("builtin:aces-cg").unwrap();
//! let to_working = colour.convert("lin_rec709", "ACEScg").unwrap();
//! let mut pixel = [0.18, 0.18, 0.18, 1.0];
//! to_working.apply_rgba(&mut pixel);
//! assert!((pixel[0] - 0.18).abs() < 1e-3); // grey stays grey
//! ```

mod config;
mod cube;
mod input;
mod transform;

pub use config::{BUILTIN_ACES_CG, Colour, SpaceInfo};
pub use input::{InputSpace, SpaceSource};
pub use transform::{Lut, Transform, Wgsl};

use std::fmt;

/// A config that couldn't be loaded, or a transform it can't make.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColourError(pub String);

impl fmt::Display for ColourError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ColourError {}

impl From<ocio::Error> for ColourError {
    fn from(e: ocio::Error) -> Self {
        Self(e.to_string())
    }
}

pub type Result<T, E = ColourError> = std::result::Result<T, E>;
