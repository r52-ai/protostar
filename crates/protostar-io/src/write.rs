// SPDX-License-Identifier: MIT OR Apache-2.0
//! Writing frames: EXR with `rusty_exr` (ADR 0016), PNG with `png`, JPEG
//! with `jpeg-encoder`. Movies are in `movie.rs`.
//!
//! Every file is written beside its final name and then renamed, so a
//! reader never sees half a frame, and the folder is made if it is missing.

use std::path::Path;

use rusty_exr::{AttributeValue, Box2i, Channel, Compression, EncodeOptions, Image, Samples};

use crate::exr::Window;
use crate::{IoError, Result};

/// One layer's pixels over the data window, rows from the top: up to four
/// channels, in the slots of each RGBA texel.
#[derive(Clone, Copy, Debug)]
pub struct LayerData<'a> {
    pub name: &'a str,
    pub channels: &'a [String],
    pub px: &'a [[f32; 4]],
    /// Half float, or full float.
    pub half: bool,
}

/// How an EXR is written.
#[derive(Clone, Debug, PartialEq)]
pub struct ExrOptions {
    pub compression: Compression,
    /// Text attributes, such as `oiio:ColorSpace`.
    pub text: Vec<(String, String)>,
    /// Frames per second, kept in the file as `framesPerSecond`.
    pub fps: Option<[u32; 2]>,
}

/// The compression called `name`, as `exr::compression_name` gives them.
#[must_use]
pub fn compression_named(name: &str) -> Option<Compression> {
    Some(match name {
        "none" => Compression::None,
        "rle" => Compression::Rle,
        "zips" => Compression::Zips,
        "zip" => Compression::Zip,
        "piz" => Compression::Piz,
        "pxr24" => Compression::Pxr24,
        "b44" => Compression::B44,
        "b44a" => Compression::B44a,
        "dwaa" => Compression::Dwaa,
        "dwab" => Compression::Dwab,
        _ => return None,
    })
}

/// A channel's name in the file: the `rgba` layer's channels bare and
/// upper-case (`R`), `depth.z` as `Z`, others as `layer.R`. Reading the file
/// back gives the same layers.
#[must_use]
pub fn exr_channel_name(layer: &str, channel: &str) -> String {
    let ch = match channel {
        "r" | "g" | "b" | "a" | "z" => channel.to_uppercase(),
        other => other.to_owned(),
    };
    match layer {
        "rgba" => ch,
        "depth" if channel == "z" => ch,
        _ => format!("{layer}.{ch}"),
    }
}

/// Writes an EXR with display window `width` × `height` at the origin and
/// pixels over `window`, which every layer's `px` covers.
///
/// # Errors
/// When a layer's pixels don't cover the window or the file can't be
/// written.
pub fn write_exr(
    path: &Path,
    width: u32,
    height: u32,
    window: Window,
    layers: &[LayerData<'_>],
    opts: &ExrOptions,
) -> Result<()> {
    let (w, h) = (window.width(), window.height());
    let mut image = Image::new(width, height);
    image.data_window = Box2i { x_min: window.x_min, y_min: window.y_min, x_max: window.x_max, y_max: window.y_max };
    for (k, v) in &opts.text {
        image.header.set(k, AttributeValue::Text(v.as_bytes().to_vec()));
    }
    if let Some([n, d]) = opts.fps
        && let Ok(n) = i32::try_from(n)
    {
        image.header.set("framesPerSecond", AttributeValue::Rational(n, d));
    }
    for l in layers {
        if l.px.len() != w * h {
            return Err(IoError::new(path, format!("layer {} has {} pixels, not {}", l.name, l.px.len(), w * h)));
        }
        for (slot, ch) in l.channels.iter().enumerate().take(4) {
            let samples = if l.half {
                Samples::F16(l.px.iter().map(|p| rusty_exr::f32_to_f16(p[slot])).collect())
            } else {
                Samples::F32(l.px.iter().map(|p| p[slot]).collect())
            };
            image.channels.push(Channel::new(exr_channel_name(l.name, ch), w, h, samples));
        }
    }
    let bytes = rusty_exr::encode(&image, &EncodeOptions::new(opts.compression))
        .map_err(|e| IoError::new(path, format!("can't encode: {e}")))?;
    save(path, &bytes)
}

/// Writes an 8- or 16-bit PNG of `px` (`width` × `height`, rows from the
/// top), RGB or RGBA, values clamped to 0..1. `srgb` marks the file as
/// sRGB-encoded.
///
/// # Errors
/// When the pixels don't fill the size or the file can't be written.
pub fn write_png(
    path: &Path,
    width: u32,
    height: u32,
    px: &[[f32; 4]],
    alpha: bool,
    sixteen: bool,
    srgb: bool,
) -> Result<()> {
    check_size(path, width, height, px)?;
    let bytes = encode_png(width, height, px, alpha, sixteen, srgb).map_err(|e| IoError::new(path, e))?;
    save(path, &bytes)
}

/// [`write_png`]'s file as bytes, for a caller that sends the image rather
/// than saving it.
///
/// # Errors
/// When the pixels don't fill `width` × `height`, or encoding fails.
pub fn encode_png(
    width: u32,
    height: u32,
    px: &[[f32; 4]],
    alpha: bool,
    sixteen: bool,
    srgb: bool,
) -> std::result::Result<Vec<u8>, String> {
    if px.len() != width as usize * height as usize {
        return Err(format!("{} pixels don't fill {width} x {height}", px.len()));
    }
    let n = if alpha { 4 } else { 3 };
    let mut data = Vec::with_capacity(px.len() * n * if sixteen { 2 } else { 1 });
    for p in px {
        for &v in &p[..n] {
            let v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
            if sixteen {
                data.extend_from_slice(&((v * 65535.0).round() as u16).to_be_bytes());
            } else {
                data.push((v * 255.0).round() as u8);
            }
        }
    }
    let mut bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut bytes, width, height);
        enc.set_color(if alpha { png::ColorType::Rgba } else { png::ColorType::Rgb });
        enc.set_depth(if sixteen { png::BitDepth::Sixteen } else { png::BitDepth::Eight });
        if srgb {
            enc.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        }
        let mut w = enc.write_header().map_err(|e| format!("can't encode: {e}"))?;
        w.write_image_data(&data).map_err(|e| format!("can't encode: {e}"))?;
    }
    Ok(bytes)
}

/// Writes a baseline JPEG of `px`'s colour (`width` × `height`, rows from
/// the top), clamped to 0..1, at `quality` from 1 to 100.
///
/// # Errors
/// When the size is over JPEG's 65535, the pixels don't fill it, or the
/// file can't be written.
pub fn write_jpeg(path: &Path, width: u32, height: u32, px: &[[f32; 4]], quality: u8) -> Result<()> {
    check_size(path, width, height, px)?;
    let (Ok(w), Ok(h)) = (u16::try_from(width), u16::try_from(height)) else {
        return Err(IoError::new(path, format!("{width} × {height} is larger than JPEG allows (65535)")));
    };
    let mut data = Vec::with_capacity(px.len() * 3);
    for p in px {
        for &v in &p[..3] {
            let v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
            data.push((v * 255.0).round() as u8);
        }
    }
    let mut bytes = Vec::new();
    jpeg_encoder::Encoder::new(&mut bytes, quality.clamp(1, 100))
        .encode(&data, w, h, jpeg_encoder::ColorType::Rgb)
        .map_err(|e| IoError::new(path, format!("can't encode: {e}")))?;
    save(path, &bytes)
}

fn check_size(path: &Path, width: u32, height: u32, px: &[[f32; 4]]) -> Result<()> {
    if px.len() != width as usize * height as usize || px.is_empty() {
        return Err(IoError::new(path, format!("{} pixels don't make {width} × {height}", px.len())));
    }
    Ok(())
}

/// Writes `bytes` to a temporary name beside `path`, then renames it.
fn save(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| IoError::new(path, format!("can't make the folder: {e}")))?;
    }
    use std::io::Write as _;
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut stage =
        tempfile::NamedTempFile::new_in(dir).map_err(|e| IoError::new(path, format!("can't stage: {e}")))?;
    stage.write_all(bytes).map_err(|e| IoError::new(path, format!("can't write: {e}")))?;
    stage.persist(path).map(drop).map_err(|e| IoError::new(path, format!("can't publish: {}", e.error)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_names_read_back_as_the_same_layers() {
        assert_eq!(exr_channel_name("rgba", "r"), "R");
        assert_eq!(exr_channel_name("depth", "z"), "Z");
        assert_eq!(exr_channel_name("diffuse", "g"), "diffuse.G");
        assert_eq!(exr_channel_name("P", "x"), "P.x");
    }
}
