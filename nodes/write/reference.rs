// SPDX-License-Identifier: MIT OR Apache-2.0
//! Write: saves the image to a file. In the graph it passes its input
//! through, so nodes can follow it; [`write_frame`] renders it and writes
//! the file, which is what the `render.*` commands call.
//!
//! - **Formats.** EXR keeps everything: values above 1 and below 0, every
//!   layer, half or full float. PNG and JPEG keep one layer, clamped to 0..1
//!   and encoded for a screen: for review, not for more comping.
//! - **Movies.** An `.mp4` (H.264) or a `.mov` (ProRes) holds every frame, so
//!   its frames are given in order to one [`MovieWriter`], which names the
//!   file when the last is in. They are encoded for a display as a PNG is.
//! - **Colour.** Colour layers (r, g, b and perhaps a) are converted from the
//!   image's colour space on the way out; data layers such as depth are
//!   written as they are. `colour_space` names the space written; if it is
//!   empty and `display` is set, the image goes through that display and
//!   view, as the viewer shows it. With neither, EXR keeps the working space
//!   and PNG and JPEG go through the config's default display and view. An
//!   EXR is tagged `oiio:ColorSpace` with the space it holds, so a Read
//!   takes it back without being told, and `framesPerSecond` with the comp's
//!   rate.
//! - **Frames.** `####`, `@@@@`, `%04d` and `%d` in the path stand for the
//!   frame number, and `@NAME` for a comp variable, as in Read.
//! - **Windows.** An EXR keeps the data window, so pixels outside the frame
//!   survive; PNG and JPEG are the frame.
//!
//! Ported from r52Protostar's `write.rs`, now on OCIO.

use std::path::PathBuf;

use protostar_engine::{
    Ctx, Engine, EngineError, ImageInfo, Input, Op, Precision, Rect, Rendered, Request, Result, Tile, TileId, expand,
    params_at,
};
use protostar_graph::{Comp, Node, ParamValue, Plain};
use protostar_io::exr::Window;
use protostar_io::movie::{Codec, MovieOptions, MovieWriter, Soundtrack, Tag};
use protostar_io::sequence::Sequence;
use protostar_io::write::{ExrOptions, LayerData, compression_named, write_exr, write_jpeg, write_png};

/// The file formats Write makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileType {
    Exr,
    Png,
    Jpeg,
    Movie,
}

impl FileType {
    /// By the path's extension.
    #[must_use]
    pub fn of_path(path: &str) -> Option<Self> {
        let ext = path.rsplit_once('.')?.1.to_ascii_lowercase();
        Some(match ext.as_str() {
            "exr" => Self::Exr,
            "png" => Self::Png,
            "jpg" | "jpeg" => Self::Jpeg,
            "mp4" | "mov" => Self::Movie,
            _ => return None,
        })
    }
}

/// The format and encoder selected by the expanded destination and the two
/// non-animatable menu choices. Shared by Properties, preflight and the writer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Encoding {
    pub file_type: FileType,
    pub codec: Option<Codec>,
}

impl Encoding {
    pub fn resolve(path: &str, kind: &str, codec: &str) -> std::result::Result<Self, String> {
        if path.trim().is_empty() {
            return Err("has no file to write to".into());
        }
        let file_type = FileType::of_path(path)
            .ok_or_else(|| format!("can't tell the format of {path}: end it in .exr, .png, .jpg, .mp4 or .mov"))?;
        let explicit = match kind {
            "exr" => FileType::Exr,
            "png" => FileType::Png,
            "jpeg" => FileType::Jpeg,
            "movie" => FileType::Movie,
            "auto" | "" => file_type,
            _ => return Err(format!("has an unknown file type {kind}")),
        };
        if explicit != file_type {
            return Err(format!("can't write {kind} to {path}. Choose From the name or change the file extension"));
        }
        // The movie menu is dormant while exporting stills.
        if file_type != FileType::Movie {
            return Ok(Self { file_type, codec: None });
        }
        let file = std::path::Path::new(path);
        if !Sequence::parse(file).is_movie() {
            return Err(format!("can't write a movie called {path}: leave out the frame number"));
        }
        let codec = match codec {
            "h264" => Codec::H264,
            "prores422hq" => Codec::ProRes422Hq,
            "prores4444" => Codec::ProRes4444,
            "auto" | "" => Codec::of_path(file).expect("movie extension"),
            _ => return Err(format!("has an unknown movie codec {codec}")),
        };
        if Codec::of_path(file) == Some(Codec::H264) && codec != Codec::H264 {
            return Err("can't put ProRes in MP4. Choose H.264 or end the name in .mov".into());
        }
        Ok(Self { file_type, codec: Some(codec) })
    }
}

/// Where colour goes on the way out.
#[derive(Clone, Debug, PartialEq)]
pub enum Output {
    Space(String),
    Display { display: String, view: String },
}

/// Write's settings at one frame, defaults resolved.
#[derive(Clone, Debug, PartialEq)]
pub struct WriteParams {
    /// The expanded path, with frame number pattern still in it.
    pub path: String,
    pub file_type: FileType,
    pub output: Output,
    /// `None` for each layer's own.
    pub half: Option<bool>,
    pub compression: String,
    /// `None` for every layer.
    pub layer: Option<String>,
    pub sixteen: bool,
    pub unpremultiply: bool,
    pub quality: u8,
    /// The resolved codec for movies.
    pub codec: Option<Codec>,
}

impl WriteParams {
    /// From the node's parameters; `colour` and `working` resolve the
    /// default output.
    ///
    /// # Errors
    /// On a path with no format, or settings out of range.
    pub fn new(
        name: &str,
        params: &std::collections::BTreeMap<String, Plain>,
        colour: &protostar_color::Colour,
        working: &str,
    ) -> Result<Self> {
        let err = |m: String| EngineError::node(name, m);
        let text = |k: &str| params.get(k).and_then(Plain::as_str).unwrap_or_default().to_owned();
        let path = text("path");
        let Encoding { file_type, codec } =
            Encoding::resolve(&path, &text("file_type"), &text("codec")).map_err(err)?;
        let (space, display, view) = (text("colour_space"), text("display"), text("view"));
        let output = if !space.is_empty() {
            Output::Space(space)
        } else if !display.is_empty() || file_type != FileType::Exr {
            let display = if display.is_empty() { colour.default_display() } else { display };
            let view = if view.is_empty() { colour.default_view(&display) } else { view };
            Output::Display { display, view }
        } else {
            Output::Space(working.to_owned())
        };
        let layer = text("layers");
        Ok(Self {
            path,
            file_type,
            output,
            half: match text("precision").as_str() {
                "half" => Some(true),
                "float" => Some(false),
                _ => None,
            },
            compression: text("compression"),
            layer: if layer.is_empty() || layer == "all" { None } else { Some(layer) },
            sixteen: text("bit_depth") == "16",
            unpremultiply: params.get("unpremultiply").and_then(Plain::as_bool).unwrap_or(true),
            quality: params.get("quality").and_then(Plain::as_f64).unwrap_or(90.0).clamp(1.0, 100.0) as u8,
            codec,
        })
    }
}

/// Write's code in the graph: its input, passed through.
#[derive(Debug, Default)]
pub struct Write;

/// Sound is independent of the picture graph. The play range is a slice of
/// the comp clock. Never restart a track at a subrange's first frame.
pub fn soundtrack(comp: &Comp, node: &Node, first: i64) -> Result<Option<Soundtrack>> {
    let invalid = || EngineError::node(&node.name, "audio settings must be constant and in range");
    let get = |key: &str| match node.params.get(key) {
        None => Ok(None),
        Some(ParamValue::Const(v)) => Ok(Some(v)),
        _ => Err(invalid()),
    };
    let int = |key, default| match get(key)? {
        Some(Plain::Int(n)) => Ok(*n),
        None => Ok(default),
        _ => Err(invalid()),
    };
    let path = get("audio_path")?.and_then(Plain::as_str).unwrap_or_default();
    if path.trim().is_empty() || get("audio_mute")?.and_then(Plain::as_bool) == Some(true) {
        return Ok(None);
    }
    let offset = i128::from(comp.settings.frames.first) + i128::from(int("audio_offset", 0)?) - i128::from(first);
    Ok(Some(Soundtrack {
        path: expand(path, &comp.settings.variables).into(),
        stream: u32::try_from(int("audio_stream", 1)?).map_err(|_| invalid())?,
        trim: int("audio_trim", 0)?,
        offset: i64::try_from(offset).map_err(|_| invalid())?,
    }))
}

pub fn youtube(node: &Node, enc: Encoding) -> bool {
    enc.codec == Some(Codec::H264) && matches!(node.params.get("youtube"), Some(ParamValue::Const(Plain::Bool(true))))
}

pub const SDR: &str = "Rec.1886 Rec.709 - Display";

impl Op for Write {
    fn narrows(&self) -> bool {
        true
    }

    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        inputs[0].cloned().ok_or_else(|| ctx.error("needs its in input connected"))
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let input = inputs[0].as_ref().ok_or_else(|| ctx.error("needs its in input connected"))?;
        let mut out = Tile::default();
        for l in &info.layers {
            out.layers.insert(l.name.clone(), input.plane(&l.name, tile));
        }
        Ok(out)
    }
}

/// A display LUT replaces the output view only on an explicitly opted-in Write.
#[must_use]
pub fn bakes_lut(node: &Node) -> bool {
    matches!(node.params.get("bake_lut"), Some(ParamValue::Const(Plain::Bool(true))))
}

/// Shared by Properties, preflight and the direct writer.
pub fn check_lut(comp: &Comp, node: &Node, enc: Encoding) -> Result<()> {
    if !bakes_lut(node) {
        return Ok(());
    }
    let problem = if enc.file_type == FileType::Exr {
        "Turn off Bake LUT for a linear EXR. Use PNG, JPEG or a movie for a display LUT."
    } else if youtube(node, enc) {
        "Choose either Bake LUT or YouTube SDR."
    } else if comp.settings.colour.display_lut.is_none() {
        "Choose a display LUT in Comp properties or turn off Bake LUT."
    } else if matches!(node.params.get("colour_space"), Some(ParamValue::Const(Plain::Str(s))) if !s.is_empty()) {
        "Clear the output colour space to bake a display LUT."
    } else {
        return Ok(());
    };
    Err(EngineError::node(&node.name, problem))
}

/// Resolve the same display-ready transform for the Viewer and Write.
pub fn display_lut(
    comp: &Comp,
    colour: &protostar_color::Colour,
    from: &str,
) -> Result<std::sync::Arc<protostar_color::Transform>> {
    use protostar_graph::comp::LutInterpolation;
    let settings = &comp.settings.colour;
    let lut =
        settings.display_lut.as_ref().ok_or_else(|| EngineError::new("Choose a display LUT in Comp properties."))?;
    let path = expand(&lut.path, &comp.settings.variables);
    let input = if lut.input.is_empty() { &settings.working } else { &lut.input };
    Ok(colour.display_cube(from, input, &path, lut.interpolation == LutInterpolation::Tetrahedral)?)
}

/// Whether a layer is colour: r, g and b in the first three slots, and
/// nothing but a beside them.
fn is_colour(channels: &[String]) -> bool {
    channels.len() >= 3 && channels[..3] == ["r", "g", "b"] && channels[3..].iter().all(|c| c == "a")
}

/// Renders Write node `req.node` at `req.frame` and writes its file: a movie
/// of one frame when it writes a movie. Returns the path written.
///
/// # Errors
/// When the node isn't a Write, the render fails, or the file can't be
/// written.
pub fn write_frame(engine: &Engine, req: &Request<'_>) -> Result<PathBuf> {
    let mut movie = None;
    let path = write_frame_with(engine, req, &|r| engine.render(r), &mut movie)?;
    finish(req, movie)?;
    Ok(path)
}

/// Names the movie the last frames went into, if they went into one.
///
/// # Errors
/// When it can't be finished.
pub fn finish(req: &Request<'_>, movie: Option<MovieWriter>) -> Result<()> {
    let name = req.comp.node(req.node).map_or("Write", |n| n.name.as_str());
    movie.map_or(Ok(()), |m| m.finish().map(drop).map_err(|e| EngineError::node(name, e.to_string())))
}

/// As [`write_frame`], with `render` doing the rendering, such as on the
/// GPU. A movie's first frame opens `movie` and the rest go into it;
/// [`finish`] ends it, and dropping it leaves no file.
///
/// # Errors
/// As [`write_frame`].
pub fn write_frame_with(
    engine: &Engine,
    req: &Request<'_>,
    render: &dyn Fn(&Request<'_>) -> Result<Rendered>,
    movie: &mut Option<MovieWriter>,
) -> Result<PathBuf> {
    let node = req.comp.node(req.node).ok_or_else(|| EngineError::new("no such node"))?;
    let name = node.name.as_str();
    let err = |m: String| EngineError::node(name, m);
    if !node.ty.is("protostar.write") {
        return Err(err(format!("is a {}, not a Write", node.ty)));
    }
    let manifest = req.registry.get(&node.ty).ok_or_else(|| err(format!("is a {}, which isn't known", node.ty)))?;
    let mut params = params_at(req.comp, req.registry, req.node, manifest, req.frame)?;
    if let Some(Plain::Str(path)) = params.get_mut("path") {
        *path = expand(path, &req.comp.settings.variables);
    }
    let p = WriteParams::new(name, &params, req.colour, &req.comp.settings.colour.working)?;

    check_lut(req.comp, node, Encoding { file_type: p.file_type, codec: p.codec })?;
    let seq = Sequence::parse(std::path::Path::new(&p.path));
    let path = seq.path(req.frame.round() as i64);

    let info = engine.info(req)?;
    let frame = info.format_rect();
    let region = match p.file_type {
        FileType::Exr if info.data_window.is_empty() => Rect::new(0, 0, 1, 1),
        FileType::Exr => info.data_window,
        _ => frame,
    };
    let layers: Vec<_> = match (&p.layer, p.file_type) {
        (Some(l), _) => vec![info.layer(l).ok_or_else(|| err(format!("has no layer {l} to write")))?.clone()],
        (None, FileType::Exr) => info.layers.clone(),
        (None, _) => vec![info.layer("rgba").ok_or_else(|| err("has no rgba layer to write".into()))?.clone()],
    };
    // Resolve the output before rendering. A flat review of a multipart
    // plate only needs its chosen layer. The engine adds upstream dependencies
    // such as masks and Merge inputs. All-layer EXRs keep the complete graph.
    let selected = match (&p.layer, p.file_type) {
        (None, FileType::Exr) => None,
        _ => Some([layers[0].name.as_str()]),
    };
    let rendered = render(&Request { region: Some(region), layers: selected.as_ref().map(|s| s.as_slice()), ..*req })?;
    let preset = youtube(node, Encoding { file_type: p.file_type, codec: p.codec });
    let transform = match &p.output {
        _ if bakes_lut(node) => display_lut(req.comp, req.colour, &info.colour_space)?,
        _ if preset => req.colour.view(&info.colour_space, SDR, &req.colour.default_view(SDR))?,
        Output::Space(s) => req.colour.convert(&info.colour_space, s)?,
        Output::Display { display, view } => req.colour.view(&info.colour_space, display, view)?,
    };
    let mut pixels: Vec<Vec<[f32; 4]>> = layers
        .iter()
        .map(|l| {
            let mut px = rendered.pixels(&l.name, region);
            if is_colour(&l.channels) && !crate::cryptomatte::is_ids(&info, &l.name) {
                // Divide in linear light. A display transform is nonlinear.
                let straight = p.file_type == FileType::Png || p.codec == Some(Codec::ProRes4444);
                let recover = straight && p.unpremultiply && l.channels.len() == 4;
                if recover {
                    for v in &mut px {
                        let a = v[3];
                        if a > 0.0 {
                            for c in &mut v[..3] {
                                *c /= a;
                            }
                        } else {
                            v[..3].fill(0.0);
                        }
                    }
                }
                if !transform.is_no_op() {
                    transform.apply_rgba_slice(px.as_flattened_mut());
                }
                if recover {
                    for v in &mut px {
                        if v[3] <= 0.0 {
                            v[..3].fill(0.0);
                        }
                    }
                }
            }
            px
        })
        .collect();

    let io = |e: protostar_io::IoError| err(e.to_string());
    match p.file_type {
        FileType::Exr => {
            let data: Vec<LayerData<'_>> = layers
                .iter()
                .zip(&pixels)
                .map(|(l, px)| LayerData {
                    name: &l.name,
                    channels: &l.channels,
                    px,
                    // A Cryptomatte's IDs don't fit in half floats.
                    half: p.half.unwrap_or(l.precision == Precision::Half)
                        && !crate::cryptomatte::is_ids(&info, &l.name),
                })
                .collect();
            let compression = compression_named(&p.compression)
                .ok_or_else(|| err(format!("has no compression {}", p.compression)))?;
            let mut text = Vec::new();
            if let Output::Space(s) = &p.output {
                text.push(("oiio:ColorSpace".to_owned(), req.colour.resolve(s).unwrap_or(s).to_owned()));
            }
            if layers.iter().any(|l| crate::cryptomatte::is_ids(&info, &l.name)) {
                let header = info.attributes.iter().filter(|(k, _)| k.starts_with("cryptomatte/"));
                text.extend(header.map(|(k, v)| (k.clone(), v.clone())));
            }
            let window = Window { x_min: region.x0, y_min: region.y0, x_max: region.x1 - 1, y_max: region.y1 - 1 };
            let opts = ExrOptions { compression, text, fps: Some(req.comp.settings.fps) };
            write_exr(&path, info.format.width, info.format.height, window, &data, &opts).map_err(io)?;
        }
        FileType::Png => {
            let alpha = layers[0].channels.len() == 4;
            let srgb = match &p.output {
                Output::Space(s) => is_srgb(s),
                Output::Display { display, .. } => is_srgb(display),
            };
            write_png(&path, frame.width(), frame.height(), &pixels[0], alpha, p.sixteen, srgb).map_err(io)?;
        }
        FileType::Jpeg => write_jpeg(&path, frame.width(), frame.height(), &pixels[0], p.quality).map_err(io)?,
        FileType::Movie => {
            let (width, height) = (frame.width(), frame.height());
            let mut px = std::mem::take(&mut pixels[0]);
            if layers[0].channels.len() < 4 {
                px.iter_mut().for_each(|v| v[3] = 1.0);
            }
            if movie.is_none() {
                let codec = p.codec.expect("resolved movie codec");
                let tag = match &p.output {
                    _ if preset => Tag::Rec1886,
                    Output::Space(s) => tag_of(req.colour.resolve(s).unwrap_or(s)),
                    Output::Display { display, .. } => tag_of(display),
                };
                let fps = req.comp.settings.fps;
                let options = MovieOptions { width, height, fps, codec, quality: p.quality, tag };
                let audio = soundtrack(req.comp, node, req.frame.round() as i64)?;
                *movie = Some(MovieWriter::delivery(&path, options, audio, preset).map_err(io)?);
            }
            let m = movie.as_mut().expect("made above");
            if (m.options.width, m.options.height) != (width, height) {
                return Err(err(format!(
                    "can't put a {width} × {height} frame in a {} × {} movie: every frame of one is the same size",
                    m.options.width, m.options.height
                )));
            }
            m.frame(&px).map_err(io)?;
        }
    }
    Ok(path)
}

/// How a movie names a space or display.
fn tag_of(name: &str) -> Tag {
    let n = name.to_ascii_lowercase();
    if n.contains("p3") {
        Tag::Unknown
    } else if is_srgb(name) {
        Tag::Srgb
    } else if n.contains("rec.1886") && n.contains("709") {
        Tag::Rec1886
    } else if n.contains("2100") && n.contains("pq") {
        Tag::Pq
    } else if n.contains("2100") && n.contains("hlg") {
        Tag::Hlg
    } else {
        Tag::Unknown
    }
}

/// Whether a space or display is sRGB-encoded, so a PNG can say so.
pub fn is_srgb(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("srgb") && !n.contains("linear") && !n.starts_with("lin_")
}
