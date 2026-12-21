// SPDX-License-Identifier: MIT OR Apache-2.0
//! PNG and JPEG reading: one flat image, decoded whole on opening, as
//! planes of `R`, `G`, `B` and, when the file has one, `A`, scaled to
//! 0..1.
//!
//! - **PNG** with the `png` crate: palette and low-bit grey are expanded,
//!   grey becomes R = G = B, and 16-bit files keep their 16 bits. Alpha is
//!   straight (not premultiplied), as PNG defines it.
//! - **JPEG** with `zune-jpeg`, always as RGB (grey and CMYK converted);
//!   no alpha. The EXIF orientation is not applied.
//!
//! Neither carries a colour space ProtoStar reads, so the OCIO config's
//! file rules decide it (sRGB for both in the built-in configs).

use std::path::{Path, PathBuf};

use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

use crate::exr::Plane;
use crate::{IoError, Result};

/// Which kind of flat file it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlatKind {
    Png,
    Jpeg,
}

impl FlatKind {
    /// By the file's first bytes.
    #[must_use]
    pub fn sniff(head: &[u8]) -> Option<Self> {
        if head.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some(Self::Png)
        } else if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
            Some(Self::Jpeg)
        } else {
            None
        }
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpeg",
        }
    }
}

/// A PNG or JPEG, decoded.
#[derive(Clone, Debug)]
pub struct FlatImage {
    pub path: PathBuf,
    pub kind: FlatKind,
    pub width: u32,
    pub height: u32,
    /// Bits per channel in the file: 8 or 16.
    pub bits: u8,
    /// `R`, `G`, `B` and maybe `A`, each `width * height` samples from the
    /// top row.
    pub planes: Vec<Plane>,
    /// Whether colour is straight, not premultiplied by alpha (PNG with
    /// alpha).
    pub straight: bool,
}

impl FlatImage {
    /// Reads and decodes the file at `path`, PNG or JPEG by its first bytes.
    ///
    /// # Errors
    /// When the file can't be read, isn't a PNG or JPEG, or doesn't decode.
    pub fn open(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path).map_err(|e| IoError::new(path, e.to_string()))?;
        Self::decode(path, &bytes)
    }

    /// Decodes `bytes`, which came from `path`.
    ///
    /// # Errors
    /// As [`FlatImage::open`].
    pub fn decode(path: &Path, bytes: &[u8]) -> Result<Self> {
        match FlatKind::sniff(bytes) {
            Some(FlatKind::Png) => png(path, bytes),
            Some(FlatKind::Jpeg) => jpeg(path, bytes),
            None => Err(IoError::new(path, "is neither a PNG nor a JPEG")),
        }
    }
}

/// Planes from interleaved samples: `n` per pixel, each `max` at full.
fn planes(samples: impl Iterator<Item = f32>, n: usize, count: usize, alpha: bool) -> Vec<Plane> {
    let names: &[&str] = if alpha { &["R", "G", "B", "A"] } else { &["R", "G", "B"] };
    let mut out: Vec<Plane> =
        names.iter().map(|c| Plane { name: (*c).to_owned(), samples: Vec::with_capacity(count) }).collect();
    let mut px = Vec::with_capacity(n);
    for v in samples {
        px.push(v);
        if px.len() < n {
            continue;
        }
        // Grey, with or without alpha, becomes R = G = B.
        let (rgb, a) = match n {
            1 => ([px[0]; 3], None),
            2 => ([px[0]; 3], Some(px[1])),
            3 => ([px[0], px[1], px[2]], None),
            _ => ([px[0], px[1], px[2]], Some(px[3])),
        };
        for (p, v) in out.iter_mut().zip(rgb) {
            p.samples.push(v);
        }
        if let (true, Some(a)) = (alpha, a) {
            out[3].samples.push(a);
        }
        px.clear();
    }
    out
}

fn png(path: &Path, bytes: &[u8]) -> Result<FlatImage> {
    let bad = |e: png::DecodingError| IoError::new(path, format!("can't decode the PNG: {e}"));
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().map_err(bad)?;
    let size = reader.output_buffer_size().ok_or_else(|| IoError::new(path, "is too large to decode"))?;
    let mut buf = vec![0; size];
    let frame = reader.next_frame(&mut buf).map_err(bad)?;
    buf.truncate(frame.buffer_size());
    let n = frame.color_type.samples();
    let alpha = matches!(frame.color_type, png::ColorType::GrayscaleAlpha | png::ColorType::Rgba);
    let count = frame.width as usize * frame.height as usize;
    let (bits, planes) = match frame.bit_depth {
        png::BitDepth::Sixteen => {
            let samples = buf.as_chunks::<2>().0.iter().map(|b| f32::from(u16::from_be_bytes(*b)) / 65535.0);
            (16, planes(samples, n, count, alpha))
        }
        _ => (8, planes(buf.iter().map(|b| f32::from(*b) / 255.0), n, count, alpha)),
    };
    Ok(FlatImage {
        path: path.to_path_buf(),
        kind: FlatKind::Png,
        width: frame.width,
        height: frame.height,
        bits,
        planes,
        straight: alpha,
    })
}

fn jpeg(path: &Path, bytes: &[u8]) -> Result<FlatImage> {
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    let rgb = decoder.decode().map_err(|e| IoError::new(path, format!("can't decode the JPEG: {e:?}")))?;
    let info = decoder.info().ok_or_else(|| IoError::new(path, "has no JPEG header"))?;
    let (width, height) = (u32::from(info.width), u32::from(info.height));
    let count = width as usize * height as usize;
    if rgb.len() != count * 3 {
        return Err(IoError::new(path, format!("decoded to {} bytes, not {width} x {height} RGB", rgb.len())));
    }
    Ok(FlatImage {
        path: path.to_path_buf(),
        kind: FlatKind::Jpeg,
        width,
        height,
        bits: 8,
        planes: planes(rgb.iter().map(|b| f32::from(*b) / 255.0), 3, count, false),
        straight: false,
    })
}
