// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reading EXR files with `rusty_exr` (ADR 0016): what each part holds, and
//! its channels decoded into `f32` planes.
//!
//! Opening reads only the headers and offset tables. Rows are decoded from
//! the chunks that hold them, each read from the file when asked for, so a
//! viewer showing one part of a multi-part file reads only that part.

use std::path::Path;

use rusty_exr::{ChannelSink, Compression, Decoder, Header, SampleType, Threads};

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
        starts.push(len);
        starts.sort_unstable();
        starts.dedup();
        drop(dec);
        Ok(Self { path: path.to_path_buf(), file, head, starts })
    }

    fn decoder(&self) -> Result<Decoder<'_>> {
        Decoder::new(&self.head).map(|d| d.threads(Threads::Auto)).map_err(|e| IoError::new(&self.path, e.to_string()))
    }

    /// Chunk `index` of part `part`, read from the file: its bytes and
    /// where they start.
    fn chunk(&self, dec: &Decoder<'_>, part: usize, index: usize, buf: &mut Vec<u8>) -> Result<u64> {
        let err = |m: String| IoError::new(&self.path, m);
        let at = dec.chunk_offset(part, index).ok_or_else(|| err(format!("part {part} has no chunk {index}")))?;
        let next = self.starts.partition_point(|s| *s <= at);
        let end = self.starts.get(next).copied().unwrap_or(at);
        buf.resize(usize::try_from(end.saturating_sub(at)).unwrap_or(0), 0);
        read_at(&self.file, buf, at).map_err(|e| err(e.to_string()))?;
        Ok(at)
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
        let mut bytes = Vec::new();
        let count = dec.chunk_count(part).unwrap_or(0);
        let mut temp: Vec<Vec<f32>> = vec![Vec::new(); planes.len()];
        for ci in 0..count {
            let rect = dec.chunk_rect(part, ci).map_err(err)?;
            let (c0, c1) = (rect.y0, rect.y0 + rect.height as i32);
            if c1 <= r0 || c0 >= r1 {
                continue;
            }
            let n = rect.width * rect.height;
            let mut free = temp.iter_mut();
            let mut sinks: Vec<ChannelSink<'_>> = header
                .channels()
                .iter()
                .map(|c| {
                    if !wanted(&c.name) {
                        return ChannelSink::skip();
                    }
                    free.next().map_or_else(ChannelSink::skip, |t| {
                        t.resize(n, 0.0);
                        ChannelSink::f32(t)
                    })
                })
                .collect();
            let at = self.chunk(&dec, part, ci, &mut bytes)?;
            dec.decode_chunk_from_into(part, ci, Some((&bytes, at)), &mut sinks, &mut scratch).map_err(err)?;
            drop(sinks);
            let dx = usize::try_from(rect.x0 - dw.x_min).unwrap_or(0);
            for y in c0.max(r0)..c1.min(r1) {
                let src = usize::try_from(y - c0).unwrap_or(0) * rect.width;
                let dst = usize::try_from(y - r0).unwrap_or(0) * width + dx;
                for (p, t) in planes.iter_mut().zip(&temp) {
                    p.samples[dst..dst + rect.width].copy_from_slice(&t[src..src + rect.width]);
                }
            }
        }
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
