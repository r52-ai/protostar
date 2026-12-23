// SPDX-License-Identifier: MIT OR Apache-2.0
//! Frame sequences: a path with a frame-number pattern, such as
//! `plate.####.exr`, `plate.%04d.exr` or `plate.@@@@.exr`; a movie, whose frames are numbered
//! from 1; or a path naming one file.

use std::path::{Path, PathBuf};

use crate::movie::{self, Movie};
use crate::{IoError, Result};

/// A path that names one image, a numbered sequence of them, or a movie.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sequence {
    dir: PathBuf,
    /// The file name before the frame number.
    head: String,
    /// The file name after it.
    tail: String,
    /// The number's width, zero-padded; `None` for a single file.
    width: Option<usize>,
    movie: bool,
}

impl Sequence {
    /// Reads a path. `#` and `@` each stand for one digit; `%0Nd` for N
    /// digits, `%d` for any number. A path with none of these is one file,
    /// and a movie by its extension.
    pub fn parse(path: &Path) -> Self {
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if let Some((head, width, tail)) = hashes(&name).or_else(|| printf(&name)) {
            return Self { dir, head, tail, width: Some(width), movie: false };
        }
        Self { dir, head: name, tail: String::new(), width: None, movie: movie::is_movie(path) }
    }

    /// Whether the path names one image, the same for every frame.
    pub fn is_single(&self) -> bool {
        self.width.is_none() && !self.movie
    }

    /// Whether the path names a movie: one file that holds every frame.
    pub fn is_movie(&self) -> bool {
        self.movie
    }

    /// The file `frame` is in; a single file or a movie is the same for
    /// every frame.
    pub fn path(&self, frame: i64) -> PathBuf {
        match self.width {
            None => self.dir.join(&self.head),
            Some(w) => {
                let digits = if frame < 0 { format!("-{:0w$}", frame.unsigned_abs()) } else { format!("{frame:0w$}") };
                self.dir.join(format!("{}{digits}{}", self.head, self.tail))
            }
        }
    }

    /// Match a directory entry by file name, using the same padding and
    /// signed-frame rules as [`Self::frames`]. Several spellings can match
    /// one frame. The renderer always opens [`Self::path`].
    pub fn frame_number(&self, name: &str) -> Option<i64> {
        let width = self.width?;
        let mid = name.strip_prefix(&self.head)?.strip_suffix(&self.tail)?;
        let digits = mid.strip_prefix('-').unwrap_or(mid);
        // %d accepts any width. Frame 10000 is also valid for ####.
        if digits.is_empty() || digits.len() < width || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        mid.parse().ok()
    }

    /// The frames on disk, in order. A single file gives no frame numbers:
    /// it is held for every frame.
    pub fn frames(&self) -> Result<Vec<i64>> {
        if self.movie {
            return Ok((1..=Movie::open(&self.path(1))?.info.frames).collect());
        }
        if self.is_single() {
            return Ok(Vec::new());
        }
        let entries = std::fs::read_dir(&self.dir).map_err(|e| IoError::new(&self.dir, e.to_string()))?;
        let mut frames = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| IoError::new(&self.dir, e.to_string()))?;
            if let Some(f) = self.frame_number(&entry.file_name().to_string_lossy()) {
                frames.push(f);
            }
        }
        frames.sort_unstable();
        frames.dedup();
        Ok(frames)
    }
}

/// `name.####.exr` or `name.@@@@.exr`: the last run of `#` or `@`.
fn hashes(name: &str) -> Option<(String, usize, String)> {
    let end = name.rfind(['#', '@'])? + 1;
    let c = name.as_bytes()[end - 1];
    let start = name[..end].trim_end_matches(c as char).len();
    Some((name[..start].to_string(), end - start, name[end..].to_string()))
}

/// `name.%04d.exr` or `name.%d.exr`.
fn printf(name: &str) -> Option<(String, usize, String)> {
    let start = name.rfind('%')?;
    let rest = &name[start + 1..];
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if rest.as_bytes().get(digits) != Some(&b'd') {
        return None;
    }
    let width = if digits == 0 { 0 } else { rest[..digits].parse().ok()? };
    Some((name[..start].to_string(), width, rest[digits + 1..].to_string()))
}

/// Remove a sequence placeholder when a Write changes to a movie. Keep
/// the artist's version digits and any @NAME variables in the filename.
#[must_use]
pub fn movie_stem(stem: &str) -> String {
    let pattern = printf(stem).or_else(|| {
        hashes(stem).filter(|(head, width, tail)| {
            !(*width == 1
                && stem[head.len()..].starts_with('@')
                && tail.starts_with(|c: char| c.is_alphabetic() || c == '_'))
        })
    });
    let Some((mut head, _, mut tail)) = pattern else { return stem.to_owned() };
    let separator = ['.', '_', '-'];
    if head.ends_with(separator) && (tail.is_empty() || tail.starts_with(separator)) {
        head.pop();
    } else if head.is_empty() && tail.starts_with(separator) {
        tail.remove(0);
    }
    head + &tail
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns() {
        for p in ["shot/plate.####.exr", "shot/plate.%04d.exr", "shot/plate.@@@@.exr"] {
            let s = Sequence::parse(Path::new(p));
            assert!(!s.is_single(), "{p}");
            assert_eq!(s.path(1001), Path::new("shot/plate.1001.exr"), "{p}");
            assert_eq!(s.path(7), Path::new("shot/plate.0007.exr"), "{p}");
            assert_eq!(s.path(-3), Path::new("shot/plate.-0003.exr"), "{p}");
        }
        let s = Sequence::parse(Path::new("plate.%d.exr"));
        assert_eq!(s.path(7), Path::new("plate.7.exr"));
        let one = Sequence::parse(Path::new("shot/MOUNTAIN.1257.exr"));
        assert!(one.is_single());
        assert_eq!(one.path(1001), Path::new("shot/MOUNTAIN.1257.exr"));
        assert_eq!(one.frames().unwrap(), Vec::<i64>::new());
    }

    #[test]
    fn directory_matching_uses_the_renderers_frame_rules() {
        for token in ["####", "@@@@", "%04d"] {
            let s = Sequence::parse(Path::new(&format!("shot/plate.{token}.exr")));
            for f in [i64::MIN, -7, 0, 42, 10000, i64::MAX] {
                assert_eq!(s.frame_number(s.path(f).file_name().unwrap().to_str().unwrap()), Some(f));
            }
            assert_eq!(s.frame_number("plate.00042.exr"), Some(42));
            for bad in ["plate.123.exr", "plate.0001.exr.bak", "plate.+0001.exr", "plate.99999999999999999999.exr"] {
                assert_eq!(s.frame_number(bad), None);
            }
        }
        let any = Sequence::parse(Path::new("plate.%d.exr"));
        assert_eq!(any.frame_number("plate.-3.exr"), Some(-3));
        assert_eq!(any.frame_number("plate.-.exr"), None);
        assert_eq!(Sequence::parse(Path::new("clip.mov")).frame_number("clip.mov"), None);
    }

    #[test]
    fn frames_on_disk() {
        let dir = std::env::temp_dir().join(format!("protostar-io-seq-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in
            ["a.1001.exr", "a.1003.exr", "a.10000.exr", "a.12.exr", "a.1002.exr.bak", "b.1001.exr", "a.x001.exr"]
        {
            std::fs::write(dir.join(name), b"").unwrap();
        }
        let s = Sequence::parse(&dir.join("a.####.exr"));
        assert_eq!(s.frames().unwrap(), vec![1001, 1003, 10000]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
