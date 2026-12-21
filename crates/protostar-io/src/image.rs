// SPDX-License-Identifier: MIT OR Apache-2.0
//! Any image ProtoStar reads: an EXR, PNG or JPEG, told apart by its
//! first bytes, not its name, or a frame of a movie, known by its name. A PNG or JPEG looks like a one-part EXR with
//! `R`, `G`, `B` (and `A`) channels and a data window the size of the
//! image, so a reader handles them all the same way.

use std::io::Read as _;
use std::path::Path;

use crate::exr::{ChannelInfo, ExrFile, PartInfo, Plane, Sample, Window};
use crate::flat::{FlatImage, FlatKind};
use crate::movie::{self, Movie, MovieFrame};
use crate::{IoError, Result};

/// An image file, open.
#[derive(Debug)]
pub enum ImageFile {
    Exr(ExrFile),
    Flat(FlatImage),
    Movie(MovieFrame),
}

impl ImageFile {
    /// Opens `path` as whatever its first bytes say it is.
    ///
    /// # Errors
    /// When the file can't be read, is none of EXR, PNG and JPEG, or doesn't
    /// decode.
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_at(path, 1)
    }

    /// As [`ImageFile::open`], at `frame` when the file is a movie. Its
    /// pixels are decoded when they are first asked for.
    ///
    /// # Errors
    /// As [`ImageFile::open`].
    pub fn open_at(path: &Path, frame: i64) -> Result<Self> {
        if movie::is_movie(path) {
            return Ok(Self::Movie(MovieFrame::new(Movie::open(path)?, frame)));
        }
        let mut head = [0u8; 8];
        let n = std::fs::File::open(path)
            .and_then(|mut f| f.read(&mut head))
            .map_err(|e| IoError::new(path, e.to_string()))?;
        if FlatKind::sniff(&head[..n]).is_some() {
            return FlatImage::open(path).map(Self::Flat);
        }
        if head[..n].starts_with(&[0x76, 0x2F, 0x31, 0x01]) {
            return ExrFile::open(path).map(Self::Exr);
        }
        Err(IoError::new(path, "isn't an EXR, PNG, JPEG or movie file"))
    }

    /// The file's format: `exr`, `png`, `jpeg` or `movie`.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Exr(_) => "exr",
            Self::Flat(f) => f.kind.name(),
            Self::Movie(_) => "movie",
        }
    }

    /// Whether colour is straight rather than premultiplied by alpha: a PNG
    /// or a movie with alpha. EXRs are premultiplied.
    #[must_use]
    pub fn straight_alpha(&self) -> bool {
        match self {
            Self::Exr(_) => false,
            Self::Flat(f) => f.straight,
            Self::Movie(m) => m.movie.info.alpha,
        }
    }

    /// Every part; a PNG or JPEG has one, its samples `half` for 8 bits and
    /// `float` for 16.
    ///
    /// # Errors
    /// When an EXR header can't be read.
    pub fn parts(&self) -> Result<Vec<PartInfo>> {
        match self {
            Self::Exr(e) => e.parts(),
            Self::Flat(f) => {
                let window = whole(f.width, f.height);
                let sample = if f.bits > 8 { Sample::Float } else { Sample::Half };
                Ok(vec![PartInfo {
                    index: 0,
                    name: None,
                    data_window: window,
                    display_window: window,
                    channels: f.planes.iter().map(|p| ChannelInfo { name: p.name.clone(), sample }).collect(),
                    compression: f.kind.name(),
                    text: Vec::new(),
                    fps: None,
                }])
            }
            Self::Movie(m) => {
                let i = &m.movie.info;
                let window = whole(i.width, i.height);
                let sample = if i.deep { Sample::Float } else { Sample::Half };
                let names: &[&str] = if i.alpha { &["R", "G", "B", "A"] } else { &["R", "G", "B"] };
                Ok(vec![PartInfo {
                    index: 0,
                    name: None,
                    data_window: window,
                    display_window: window,
                    channels: names.iter().map(|n| ChannelInfo { name: (*n).to_owned(), sample }).collect(),
                    compression: "movie",
                    text: vec![("oiio:ColorSpace".to_owned(), i.space.to_owned())],
                    fps: Some(i.fps),
                }])
            }
        }
    }

    /// Every channel of `part` over rows `y0..y1` of its data window, as
    /// [`ExrFile::decode_rows`].
    ///
    /// # Errors
    /// When an EXR's chunks don't decode.
    pub fn decode_rows(&self, part: usize, y0: i32, y1: i32) -> Result<(Vec<Plane>, std::ops::Range<i32>)> {
        self.decode_rows_of(part, y0, y1, None)
    }

    /// The named channels of `part` (all when `None`) over rows `y0..y1`,
    /// as [`ExrFile::decode_rows_of`].
    ///
    /// # Errors
    /// When an EXR's chunks don't decode.
    pub fn decode_rows_of(
        &self,
        part: usize,
        y0: i32,
        y1: i32,
        names: Option<&[&str]>,
    ) -> Result<(Vec<Plane>, std::ops::Range<i32>)> {
        let wanted = |n: &str| names.is_none_or(|list| list.contains(&n));
        match self {
            Self::Exr(e) => e.decode_rows_of(part, y0, y1, names),
            Self::Flat(_) | Self::Movie(_) => {
                let (width, height, all) = match self {
                    Self::Flat(f) => (f.width, f.height, f.planes.as_slice()),
                    Self::Movie(m) => (m.movie.info.width, m.movie.info.height, m.planes()?),
                    Self::Exr(_) => unreachable!("taken above"),
                };
                let h = i32::try_from(height).unwrap_or(i32::MAX);
                let (r0, r1) = (y0.clamp(0, h), y1.clamp(0, h));
                let w = width as usize;
                let (a, b) = (r0 as usize * w, r1.max(r0) as usize * w);
                let planes = all
                    .iter()
                    .filter(|p| wanted(&p.name))
                    .map(|p| Plane { name: p.name.clone(), samples: p.samples[a..b].to_vec() })
                    .collect();
                Ok((planes, r0..r1.max(r0)))
            }
        }
    }
}

/// The window of an image that is all there.
fn whole(width: u32, height: u32) -> Window {
    Window {
        x_min: 0,
        y_min: 0,
        x_max: i32::try_from(width).unwrap_or(i32::MAX) - 1,
        y_max: i32::try_from(height).unwrap_or(i32::MAX) - 1,
    }
}
