// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reading EXR files with `rusty_exr` (ADR 0016): what each part holds, and
//! its channels decoded into `f32` planes.
//!
//! Opening reads only the headers and offset tables. Rows are decoded from
//! the chunks that hold them. Contiguous chunks share bounded reads so a
//! viewer showing one part of a multi-part file reads only that part.

use std::ops::Range;
use std::path::Path;

use rusty_exr::{ChannelSink, ChunkRect, Compression, Decoder, Header, SampleType, Threads};

use crate::{IoError, Result};

/// An inclusive pixel rectangle, as EXR stores its windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    pub x_min: i32,
    pub y_min: i32,
    pub x_max: i32,
    pub y_max: i32,
}

impl Window {
    #[must_use]
    pub fn width(&self) -> usize {
        usize::try_from(i64::from(self.x_max) - i64::from(self.x_min) + 1).unwrap_or(0)
    }

    #[must_use]
    pub fn height(&self) -> usize {
        usize::try_from(i64::from(self.y_max) - i64::from(self.y_min) + 1).unwrap_or(0)
    }
}

/// How a channel's samples are stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sample {
    Half,
    Float,
    Uint,
}

impl Sample {
    /// The name OpenImageIO and Nuke use.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Half => "half",
            Self::Float => "float",
            Self::Uint => "uint",
        }
    }
}

/// One channel of a part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelInfo {
    /// The full stored name, such as `R` or `C_emission.R`.
    pub name: String,
    pub sample: Sample,
}

/// What one part of a file holds, read from its header alone.
#[derive(Clone, Debug, PartialEq)]
pub struct PartInfo {
    pub index: usize,
    pub name: Option<String>,
    pub data_window: Window,
    pub display_window: Window,
    /// In the file's order, which is by name.
    pub channels: Vec<ChannelInfo>,
    /// Lower case, as OpenImageIO names it: `zips`, `piz`, `dwaa` and so on.
    pub compression: &'static str,
    /// Every string attribute, such as `oiio:ColorSpace` or `software`.
    pub text: Vec<(String, String)>,
    /// Frames per second, when the file says: `[24000, 1001]`.
    pub fps: Option<[u32; 2]>,
}

/// One decoded channel: `width * height` samples over the data window, row by
/// row from the top.
#[derive(Clone, Debug, PartialEq)]
pub struct Plane {
    pub name: String,
    pub samples: Vec<f32>,
}

/// An EXR file opened: its headers and offset tables in memory, its
/// chunks read from the file as they are decoded.
pub struct ExrFile {
    path: std::path::PathBuf,
    file: std::fs::File,
    /// The file's first bytes: every header and offset table.
    head: Vec<u8>,
    /// Where every chunk starts, sorted, then the file's length: a chunk
    /// ends where the next begins.
    starts: Vec<u64>,
}

impl std::fmt::Debug for ExrFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExrFile").field("path", &self.path).field("head", &self.head.len()).finish()
    }
}

/// Reads `buf.len()` bytes of `file` from byte `at`, without moving a
/// shared position, so threads can read one file at once.
fn read_at(file: &std::fs::File, buf: &mut [u8], at: u64) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        file.read_exact_at(buf, at)
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        let mut done = 0;
        while done < buf.len() {
            let n = file.seek_read(&mut buf[done..], at + done as u64)?;
            if n == 0 {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
            done += n;
        }
        Ok(())
    }
}

/// Limit additional buffering to 8 MiB. A larger individual chunk still
/// needs one read, as before. Never include a gap or a different part.
fn can_join(span: &Range<u64>, next: &Range<u64>) -> bool {
    span.end == next.start && next.end - span.start <= 8 * 1024 * 1024
}

impl ExrFile {
    pub fn open(path: &Path) -> Result<Self> {
        let io = |e: std::io::Error| IoError::new(path, e.to_string());
        let file = std::fs::File::open(path).map_err(io)?;
        let len = file.metadata().map_err(io)?.len();
        // The headers and offset tables: a first guess, grown until they
        // parse or the whole file is read.
        let mut size = len.min(64 << 10);
        let head = loop {
            let mut head = vec![0; usize::try_from(size).unwrap_or(usize::MAX)];
            read_at(&file, &mut head, 0).map_err(io)?;
            match Decoder::new(&head) {
                Ok(_) => break head,
                Err(_) if size < len => size = (size * 4).min(len),
                Err(e) => return Err(IoError::new(path, e.to_string())),
            }
        };
        let dec = Decoder::new(&head).map_err(|e| IoError::new(path, e.to_string()))?;
        let mut starts: Vec<u64> = (0..dec.part_count())
            .flat_map(|p| (0..dec.chunk_count(p).unwrap_or(0)).map(move |c| (p, c)))
            .filter_map(|(p, c)| dec.chunk_offset(p, c))
            .collect();
        starts.retain(|at| *at < len);
        starts.push(len);
        starts.sort_unstable();
        starts.dedup();
        drop(dec);
        Ok(Self { path: path.to_path_buf(), file, head, starts })
    }

    fn decoder(&self) -> Result<Decoder<'_>> {
        Decoder::new(&self.head).map(|d| d.threads(Threads::Auto)).map_err(|e| IoError::new(&self.path, e.to_string()))
    }

    /// Visit just the chunks touching these rows of one part, in decoder
    /// order. ZIPS stores a chunk per scanline. Read neighbours together
    /// but give the decoder only the exact bytes of each individual chunk.
    fn read_row_chunks(
        &self,
        dec: &Decoder<'_>,
        part: usize,
        rows: Range<i32>,
        mut visit: impl FnMut(usize, ChunkRect, u64, &[u8]) -> Result<()>,
    ) -> Result<()> {
        let err = |e: rusty_exr::Error| IoError::new(&self.path, e.to_string());
        let count = dec.chunk_count(part).unwrap_or(0);
        let mut bytes = Vec::new();
        let mut batch = Vec::new();
        let mut ci = 0;
        while ci < count {
            let mut span = 0..0;
            while ci < count && batch.len() < 256 {
                let rect = dec.chunk_rect(part, ci).map_err(err)?;
                if rect.y0 + rect.height as i32 <= rows.start || rect.y0 >= rows.end {
                    ci += 1;
                    continue;
                }
                let invalid = || IoError::new(&self.path, format!("invalid offset for part {part}, chunk {ci}"));
                let at = dec.chunk_offset(part, ci).ok_or_else(invalid)?;
                let next = self.starts.partition_point(|s| *s <= at);
                let end = self.starts.get(next).copied().ok_or_else(invalid)?;
                if batch.is_empty() {
                    span.start = at;
                } else if !can_join(&span, &(at..end)) {
                    // Start the next batch at this same chunk.
                    break;
                }
                span.end = end;
                batch.push((ci, rect, at..end));
                ci += 1;
            }
            if batch.is_empty() {
                break;
            }
            let size = usize::try_from(span.end - span.start)
                .map_err(|_| IoError::new(&self.path, "chunk too large for this platform"))?;
            bytes.resize(size, 0);
            read_at(&self.file, &mut bytes, span.start).map_err(|e| IoError::new(&self.path, e.to_string()))?;
            for (index, rect, chunk) in batch.drain(..) {
                let start = (chunk.start - span.start) as usize;
                let end = (chunk.end - span.start) as usize;
                visit(index, rect, chunk.start, &bytes[start..end])?;
            }
        }
        Ok(())
    }

    /// Stream this exact open file to a fingerprint sink. Positional reads
    /// leave other tile workers' positions alone. Decline a changing source.
    pub fn fingerprint_into(
        &self,
        sink: &mut impl std::io::Write,
        expected: (u64, std::time::SystemTime),
    ) -> std::io::Result<()> {
        self.stream_range(sink, expected, 0..expected.0)
    }

    /// Fingerprint the headers, offset tables and all encoded bytes needed
    /// to decode one part. Return the number of additional source bytes read.
    /// The in-memory prefix includes every header and table, and sometimes
    /// the first chunks too. Use physical extrema, not decoder order. A
    /// single contiguous read range also covers any interleaved parts.
    pub fn fingerprint_part_into(
        &self,
        sink: &mut impl std::io::Write,
        expected: (u64, std::time::SystemTime),
        part: usize,
    ) -> std::io::Result<u64> {
        let invalid = || std::io::Error::other("invalid EXR part offsets");
        let dec = self.decoder().map_err(std::io::Error::other)?;
        let count = dec.chunk_count(part).filter(|n| *n > 0).ok_or_else(invalid)?;
        let mut first = expected.0;
        let mut last = 0;
        for i in 0..count {
            let offset = dec.chunk_offset(part, i).filter(|o| *o > 0 && *o < expected.0).ok_or_else(invalid)?;
            first = first.min(offset);
            last = last.max(offset);
        }
        // Match the final chunk boundary used by read_row_chunks.
        let end = *self.starts.get(self.starts.partition_point(|s| *s <= last)).ok_or_else(invalid)?;
        let prefix = self.head.len() as u64;
        sink.write_all(b"exr-part-v1")?;
        for value in [part as u64, prefix, first, end] {
            sink.write_all(&value.to_le_bytes())?;
        }
        sink.write_all(&self.head)?;
        let start = first.max(prefix).min(end);
        self.stream_range(sink, expected, start..end)?;
        Ok(end - start)
    }

    fn stream_range(
        &self,
        sink: &mut impl std::io::Write,
        expected: (u64, std::time::SystemTime),
        range: Range<u64>,
    ) -> std::io::Result<()> {
        let check = || {
            let meta = self.file.metadata()?;
            if (meta.len(), meta.modified()?) != expected {
                return Err(std::io::Error::other("EXR changed during fingerprinting"));
            }
            Ok(())
        };
        check()?;
        let mut scratch = vec![0; (range.end - range.start).min(256 * 1024) as usize];
        let mut pos = range.start;
        while pos < range.end {
            let n = (range.end - pos).min(scratch.len() as u64) as usize;
            read_at(&self.file, &mut scratch[..n], pos)?;
            sink.write_all(&scratch[..n])?;
            pos += n as u64;
        }
        check()
    }

    /// Every part, in file order.
    pub fn parts(&self) -> Result<Vec<PartInfo>> {
        let dec = self.decoder()?;
        (0..dec.part_count())
            .map(|i| {
                let header =
                    dec.header(i).ok_or_else(|| IoError::new(&self.path, format!("part {i} has no header")))?;
                part_info(&self.path, i, header)
            })
            .collect()
    }

    /// Decodes the named channels of part `part` (all of them when `names`
    /// is `None`), in the file's channel order.
    pub fn decode(&self, part: usize, names: Option<&[&str]>) -> Result<Vec<Plane>> {
        let len = self.starts.last().copied().unwrap_or(0);
        let mut bytes = vec![0; usize::try_from(len).unwrap_or(0)];
        read_at(&self.file, &mut bytes, 0).map_err(|e| IoError::new(&self.path, e.to_string()))?;
        let dec = Decoder::new(&bytes)
            .map(|d| d.threads(Threads::Auto))
            .map_err(|e| IoError::new(&self.path, e.to_string()))?;
        let err = |e: rusty_exr::Error| IoError::new(&self.path, e.to_string());
        let header = dec.header(part).ok_or_else(|| IoError::new(&self.path, format!("there is no part {part}")))?;
        if header.is_deep() {
            return Err(IoError::new(&self.path, format!("part {part} is deep")));
        }
        let sizes = dec.plane_sizes(part, 0, 0).map_err(err)?;
        let wanted = |n: &str| names.is_none_or(|list| list.contains(&n));
        let mut planes: Vec<Plane> = header
            .channels()
            .iter()
            .zip(&sizes)
            .filter(|(c, _)| wanted(&c.name))
            .map(|(c, &(w, h))| Plane { name: c.name.clone(), samples: vec![0.0; w * h] })
            .collect();
        if let Some(list) = names
            && let Some(missing) = list.iter().find(|n| !planes.iter().any(|p| p.name == **n))
        {
            return Err(IoError::new(&self.path, format!("part {part} has no channel {missing}")));
        }
        let mut free = planes.iter_mut();
        let mut sinks: Vec<ChannelSink<'_>> = header
            .channels()
            .iter()
            .map(|c| {
                if wanted(&c.name) {
                    free.next().map_or_else(ChannelSink::skip, |p| ChannelSink::f32(&mut p.samples))
                } else {
                    ChannelSink::skip()
                }
            })
            .collect();
        dec.decode_part_into(part, &mut sinks).map_err(err)?;
        drop(sinks);
        Ok(planes)
    }

    /// Every channel of part `part` over rows `y0..y1` (file coordinates)
    /// of its data window, decoding only the chunks that hold them. Each
    /// plane is the data window's width by the rows that fall inside it,
    /// which come back as the second value. Subsampled channels are refused.
    pub fn decode_rows(&self, part: usize, y0: i32, y1: i32) -> Result<(Vec<Plane>, std::ops::Range<i32>)> {
        self.decode_rows_of(part, y0, y1, None)
    }

    /// The named channels of part `part` (all of them when `names` is
    /// `None`) over rows `y0..y1`, as [`ExrFile::decode_rows`]. The others
    /// are skipped: their chunks still decompress when they share them, but
    /// they aren't converted or copied. Names the part doesn't have are
    /// ignored.
    pub fn decode_rows_of(
        &self,
        part: usize,
        y0: i32,
        y1: i32,
        names: Option<&[&str]>,
    ) -> Result<(Vec<Plane>, std::ops::Range<i32>)> {
        let dec = self.decoder()?;
        let err = |e: rusty_exr::Error| IoError::new(&self.path, e.to_string());
        let header = dec.header(part).ok_or_else(|| IoError::new(&self.path, format!("there is no part {part}")))?;
        let info = part_info(&self.path, part, header)?;
        let dw = info.data_window;
        let (r0, r1) = (y0.max(dw.y_min), y1.min(dw.y_max + 1));
        let width = dw.width();
        let rows = usize::try_from(r1 - r0).unwrap_or(0);
        let wanted = |n: &str| names.is_none_or(|list| list.contains(&n));
        let mut planes: Vec<Plane> = header
            .channels()
            .iter()
            .filter(|c| wanted(&c.name))
            .map(|c| Plane { name: c.name.clone(), samples: vec![0.0; width * rows] })
            .collect();
        if rows == 0 {
            return Ok((planes, r0..r0));
        }
        if header.channels().iter().any(|c| c.x_sampling != 1 || c.y_sampling != 1) {
            return Err(IoError::new(&self.path, format!("part {part} has subsampled channels")));
        }
        let mut scratch = rusty_exr::DecodeScratch::default();
        let mut temp: Vec<Vec<f32>> = vec![Vec::new(); planes.len()];
        self.read_row_chunks(&dec, part, r0..r1, |ci, rect, at, bytes| {
            let (c0, c1) = (rect.y0, rect.y0 + rect.height as i32);
            let n = rect.width * rect.height;
            // Complete scanlines can land directly in the requested planes.
            // Edge blocks and tiles still need clipping and row copies.
            let direct = rect.x0 == dw.x_min && rect.width == width && c0 >= r0 && c1 <= r1;
            let mut free = planes.iter_mut().zip(&mut temp);
            let mut sinks: Vec<ChannelSink<'_>> = header
                .channels()
                .iter()
                .map(|c| {
                    if !wanted(&c.name) {
                        return ChannelSink::skip();
                    }
                    free.next().map_or_else(ChannelSink::skip, |(plane, t)| {
                        if direct {
                            let i = (c0 - r0) as usize * width;
                            ChannelSink::f32(&mut plane.samples[i..i + n])
                        } else {
                            t.resize(n, 0.0);
                            ChannelSink::f32(t)
                        }
                    })
                })
                .collect();
            dec.decode_chunk_from_into(part, ci, Some((bytes, at)), &mut sinks, &mut scratch).map_err(err)?;
            if direct {
                return Ok(());
            }
            drop(sinks);
            let dx = usize::try_from(rect.x0 - dw.x_min).unwrap_or(0);
            for y in c0.max(r0)..c1.min(r1) {
                let src = usize::try_from(y - c0).unwrap_or(0) * rect.width;
                let dst = usize::try_from(y - r0).unwrap_or(0) * width + dx;
                for (p, t) in planes.iter_mut().zip(&temp) {
                    p.samples[dst..dst + rect.width].copy_from_slice(&t[src..src + rect.width]);
                }
            }
            Ok(())
        })?;
        Ok((planes, r0..r1))
    }
}

fn part_info(path: &Path, index: usize, header: &Header) -> Result<PartInfo> {
    let window = |w: Option<rusty_exr::Box2i>, what: &str| {
        w.map(|b| Window { x_min: b.x_min, y_min: b.y_min, x_max: b.x_max, y_max: b.y_max })
            .ok_or_else(|| IoError::new(path, format!("part {index} has no {what} window")))
    };
    let channels = header
        .channels()
        .iter()
        .map(|c| ChannelInfo {
            name: c.name.clone(),
            sample: match c.sample_type {
                SampleType::F16 => Sample::Half,
                SampleType::F32 => Sample::Float,
                SampleType::U32 => Sample::Uint,
            },
        })
        .collect();
    let text =
        header.attributes.iter().filter_map(|a| a.value.as_text().map(|t| (a.name.clone(), t.to_owned()))).collect();
    let fps = header.attributes.iter().filter(|a| a.name == "framesPerSecond").find_map(|a| match a.value {
        rusty_exr::AttributeValue::Rational(n, d) => u32::try_from(n).ok().filter(|n| *n > 0 && d > 0).map(|n| [n, d]),
        _ => None,
    });
    Ok(PartInfo {
        index,
        name: header.name().map(str::to_owned),
        data_window: window(header.data_window(), "data")?,
        display_window: window(header.display_window(), "display")?,
        channels,
        compression: compression_name(header.compression()),
        text,
        fps,
    })
}

/// The compression's name as OpenImageIO gives it.
#[must_use]
pub fn compression_name(c: Compression) -> &'static str {
    match c {
        Compression::None => "none",
        Compression::Rle => "rle",
        Compression::Zips => "zips",
        Compression::Zip => "zip",
        Compression::Piz => "piz",
        Compression::Pxr24 => "pxr24",
        Compression::B44 => "b44",
        Compression::B44a => "b44a",
        Compression::Dwaa => "dwaa",
        Compression::Dwab => "dwab",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_exr::{Channel, EncodeOptions, Image, Samples};

    #[test]
    fn runs_stop_at_gaps_reverse_offsets_and_the_byte_limit() {
        let span = 500..1200;
        assert!(can_join(&span, &(1200..1300)));
        assert!(!can_join(&span, &(1210..1300)));
        assert!(!can_join(&span, &(100..500)));
        assert!(!can_join(&span, &(1100..1400)));
        assert!(can_join(&span, &(1200..500 + 8 * 1024 * 1024)));
        assert!(!can_join(&span, &(1200..501 + 8 * 1024 * 1024)));
    }

    #[test]
    fn selected_rows_match_full_decode_across_batches_and_partial_zip_blocks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rows.exr");
        let (w, h) = (37, 537);
        let mut img = Image::new(w as u32, h as u32);
        for (i, name) in ["A", "G", "R"].into_iter().enumerate() {
            let data = (0..w * h).map(|j| (j + i * w * h) as f32).collect();
            img.channels.push(Channel::new(name, w, h, Samples::F32(data)));
        }
        for codec in [Compression::Zips, Compression::Zip] {
            std::fs::write(&path, rusty_exr::encode(&img, &EncodeOptions::new(codec)).unwrap()).unwrap();
            let file = ExrFile::open(&path).unwrap();
            let reference = file.decode(0, None).unwrap();
            for (request, clipped) in [(3..527, 3..527), (-20..5, 0..5), (520..600, 520..537)] {
                let (subset, rows) = file.decode_rows_of(0, request.start, request.end, Some(&["R", "A"])).unwrap();
                assert_eq!(rows, clipped);
                assert_eq!(subset.len(), 2);
                for (p, expected) in subset.iter().zip([&reference[0], &reference[2]]) {
                    assert_eq!(p.name, expected.name);
                    assert_eq!(p.samples, expected.samples[rows.start as usize * w..rows.end as usize * w]);
                }
            }
        }
    }
}
