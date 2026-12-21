// SPDX-License-Identifier: MIT OR Apache-2.0
//! ProtoStar's image files: frame sequences; EXR read with `rusty_exr`
//! (ADR 0016), PNG with `png` and JPEG with `zune-jpeg`, all three through
//! [`image::ImageFile`]; EXR, PNG and JPEG written; and movies both ways
//! through the ffmpeg on the machine ([`movie`]).

pub mod exr;
pub mod flat;
pub mod image;
pub mod movie;
pub mod sequence;
pub mod stats;
pub mod write;

use std::fmt;
use std::path::{Path, PathBuf};

/// A file that couldn't be found, read or understood.
#[derive(Clone, Debug, PartialEq)]
pub struct IoError {
    pub path: PathBuf,
    pub message: String,
}

impl IoError {
    pub fn new(path: &Path, message: impl Into<String>) -> Self {
        Self { path: path.to_path_buf(), message: message.into() }
    }
}

impl fmt::Display for IoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path.display(), self.message)
    }
}

impl std::error::Error for IoError {}

pub type Result<T, E = IoError> = std::result::Result<T, E>;
