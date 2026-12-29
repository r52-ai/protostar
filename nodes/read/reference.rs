// SPDX-License-Identifier: MIT OR Apache-2.0
//! Read: an image, a sequence or a movie from disk, into the
//! comp's working colour space. The CPU reference (ADR 0013); Read has no kernel, since its work
//! is decoding files.
//!
//! - **Frames.** `####`, `@@@@`, `%04d` and `%d` stand for the frame number.
//!   The frame read is the node's `source_frame` (the comp frame less the
//!   time offsets), rounded. Before the first frame on disk and after the
//!   last, the Read holds that frame or gives black (`before`, `after`); a
//!   one-frame sequence held both ways covers the whole shot. A frame missing
//!   inside the range is an error, not a silent hold.
//! - **Movies.** A movie is a sequence whose frames are numbered from 1, read
//!   by the ffmpeg on the machine (`protostar_io::movie`). It is one `rgba`
//!   layer, tagged with the display space the file says it is in.
//! - **Layers.** Each EXR part and channel prefix becomes a layer:
//!   unprefixed `R`, `G`, `B`, `A` are `rgba`, an unprefixed `Z` is `depth`,
//!   and `C_emission.R` is channel `r` of layer `C_emission`. A layer holds
//!   at most four channels. A PNG or JPEG is one `rgba` layer (`rgb` without
//!   alpha; grey as R = G = B), 8-bit in half float and 16-bit in float.
//! - **Colour.** Layers with `r`, `g` and `b` and nothing but `a` beside
//!   them are colour, and are converted from the input colour space to the working
//!   space; alpha passes through. The input space is `colour_space` when
//!   set, else the file's tag or the config's file rules
//!   (`protostar-color`, data model Colour). PNG and JPEG carry no tag, so
//!   the rules decide: sRGB in the built-in configs.
//!   A Cryptomatte's layers, which the file's header names, are IDs and not
//!   colour, whatever their channels are called, and are never converted.
//! - **Alpha.** The comp works premultiplied. A PNG's alpha is straight, so
//!   its colour is multiplied by alpha after the conversion; Write divides
//!   it out again when it writes a PNG.
//! - **Windows.** The format is the file's display window and the data
//!   window its data window, both moved so the display window starts at 0.
//!
//! Decoding is by row band: a tile decodes the 256 rows it covers from each
//! part, once, shared by the tiles beside it. A render that names its layers
//! (a viewer showing `rgba`) decodes only their channels, and only the parts
//! that hold them.
//!
//! At a proxy scale (ADR 0044) the windows are divided, and each proxy
//! pixel is the mean of the 2 × 2 or 4 × 4 file pixels it covers, taken in
//! the working space; outside the data window they count as zero. A Cryptomatte's layers keep
//! one pixel of each block, since the mean of two IDs is neither. The
//! file is still decoded whole, band by band.

use crate::proxy_store::{MAX_LAYERS, ProxyStore};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;
use xxhash_rust::xxh3::Xxh3;

use protostar_engine::{Ctx, ImageInfo, Input, LayerInfo, Op, Plane, Precision, Rect, Result, TILE, Tile, TileId};
use protostar_graph::comp::Format;
use protostar_io::exr::{PartInfo, Sample};
use protostar_io::image::ImageFile;
use protostar_io::sequence::Sequence;

/// Bytes of decoded bands kept between tiles and frames.
const BAND_BUDGET: usize = 1 << 30;
/// Files kept open (in memory).
const OPEN_FILES: usize = 8;

/// Where one layer's channels come from.
#[derive(Clone, Debug, PartialEq)]
struct LayerSource {
    info: LayerInfo,
    part: usize,
    /// The file's channel names, in slot order.
    channels: Vec<String>,
    colour: bool,
    /// Holds a Cryptomatte's IDs: numbers to keep exactly, whatever the
    /// channels are called.
    ids: bool,
}

/// A file opened, with how its parts map to layers.
#[derive(Debug)]
struct Opened {
    file: ImageFile,
    parts: Vec<PartInfo>,
    layers: Vec<LayerSource>,
    format: Format,
    /// The display window's top-left, in file coordinates.
    origin: (i32, i32),
    /// The data window, moved to the display window's origin.
    data_window: Rect,
    /// Every part's text attributes, the first part's winning.
    attributes: Arc<BTreeMap<String, String>>,
    stamp: (u64, SystemTime),
    fingerprint: OnceLock<Option<u128>>,
    part_fingerprints: Vec<OnceLock<Option<u128>>>,
}

/// A file being opened or opened, once however many tiles ask at once:
/// its stamp, then the result.
type FileSlot = Arc<((u64, SystemTime), OnceLock<Result<Arc<Opened>>>)>;

/// A file, and which of its frames when it is a movie; 1 when it isn't.
type At = (PathBuf, i64);

/// A band: the file and its revision, the part, the tile row, and the
/// channels decoded.
type BandKey = (At, (u64, SystemTime), usize, i32, Vec<String>);
type BandSlot = Arc<OnceLock<std::result::Result<Arc<Band>, String>>>;

/// One part's channels over one row band of tiles.
#[derive(Debug)]
struct Band {
    planes: Vec<protostar_io::exr::Plane>,
    /// The file rows held.
    rows: std::ops::Range<i32>,
    x_min: i32,
    width: usize,
}

impl Band {
    fn bytes(&self) -> usize {
        self.planes.iter().map(|p| p.samples.len() * 4).sum()
    }
}

#[derive(Default)]
struct Bands {
    slots: HashMap<BandKey, BandSlot>,
    order: VecDeque<BandKey>,
    bytes: usize,
}

/// The frames on disk for each pattern, and the folder's time when listed.
type Frames = HashMap<String, (Option<SystemTime>, Vec<i64>)>;

/// Read's code. One serves every Read node; its caches are keyed by file.
#[derive(Default)]
pub struct Read {
    frames: Mutex<Frames>,
    files: Mutex<VecDeque<(At, FileSlot)>>,
    bands: Mutex<Bands>,
    disk: Option<ProxyStore>,
}

impl std::fmt::Debug for Read {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Read").finish_non_exhaustive()
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Read {
    /// Attach a machine-local store for proxy renders. Ordinary registration
    /// (including the CLI) keeps disk caching disabled.
    pub fn with_proxies(disk: ProxyStore) -> Self {
        Self { disk: Some(disk), ..Self::default() }
    }

    /// The file to read at the node's frame, or `None` for black.
    fn file_at(&self, ctx: &Ctx<'_>) -> Result<Option<At>> {
        let path = ctx.expand(ctx.str("path")?);
        if path.is_empty() {
            return Ok(None);
        }
        let seq = Sequence::parse(Path::new(&path));
        if seq.is_single() {
            return Ok(Some((PathBuf::from(path), 1)));
        }
        let frames = self.frames_of(ctx, &seq, &path)?;
        let (Some(&first), Some(&last)) = (frames.first(), frames.last()) else {
            return Err(ctx.error(format!("finds no frames of {path}")));
        };
        let f = ctx.source_frame.round() as i64;
        let frame = if f < first {
            match ctx.str("before")? {
                "black" => return Ok(None),
                _ => first,
            }
        } else if f > last {
            match ctx.str("after")? {
                "black" => return Ok(None),
                _ => last,
            }
        } else if frames.binary_search(&f).is_ok() {
            f
        } else {
            return Err(ctx.error(format!("is missing frame {f} of {path}")));
        };
        Ok(Some((seq.path(frame), if seq.is_movie() { frame } else { 1 })))
    }

    /// The frames on disk, scanned again when the folder changes.
    fn frames_of(&self, ctx: &Ctx<'_>, seq: &Sequence, path: &str) -> Result<Vec<i64>> {
        if seq.is_movie() {
            // Looked at once by `protostar_io::movie`, which sees it change.
            return seq.frames().map_err(|e| ctx.error(e.to_string()));
        }
        let dir = Path::new(path).parent().map(Path::to_path_buf).unwrap_or_default();
        let changed = std::fs::metadata(if dir.as_os_str().is_empty() { Path::new(".") } else { &dir })
            .and_then(|m| m.modified())
            .ok();
        if let Some((when, frames)) = lock(&self.frames).get(path)
            && *when == changed
            && changed.is_some()
        {
            return Ok(frames.clone());
        }
        let frames = seq.frames().map_err(|e| ctx.error(format!("can't list {path}: {e}")))?;
        lock(&self.frames).insert(path.to_owned(), (changed, frames.clone()));
        Ok(frames)
    }

    fn open(&self, ctx: &Ctx<'_>, at: &At) -> Result<Arc<Opened>> {
        let (path, frame) = (at.0.as_path(), at.1);
        let meta = std::fs::metadata(path).map_err(|e| ctx.error(format!("can't read {}: {e}", path.display())))?;
        let stamp = (meta.len(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH));
        // The slot is found or made under the lock, and filled outside it,
        // so a new frame's tiles wait for one read of the file, not one
        // each.
        let slot = {
            let mut files = lock(&self.files);
            if let Some(i) = files.iter().position(|(p, s)| p == at && s.0 == stamp) {
                let hit = files.remove(i).expect("found");
                let slot = Arc::clone(&hit.1);
                files.push_back(hit);
                slot
            } else {
                let slot: FileSlot = Arc::new((stamp, OnceLock::new()));
                files.retain(|(p, _)| p != at);
                files.push_back((at.clone(), Arc::clone(&slot)));
                while files.len() > OPEN_FILES {
                    files.pop_front();
                }
                slot
            }
        };
        let opened = slot
            .1
            .get_or_init(|| {
                let file = ImageFile::open_at(path, frame).map_err(|e| ctx.error(e.to_string()))?;
                let parts = file.parts().map_err(|e| ctx.error(e.to_string()))?;
                Ok(Arc::new(layout(ctx, file, parts, stamp)?))
            })
            .clone();
        if opened.is_err() {
            // Not kept: the next request tries again.
            lock(&self.files).retain(|(_, s)| !Arc::ptr_eq(s, &slot));
        }
        opened
    }

    /// The input colour space: the parameter, else the file's tag or rules.
    fn input_space(ctx: &Ctx<'_>, path: &Path, opened: &Opened) -> Result<String> {
        if ctx.bool("raw_data")? {
            return Ok(ctx.working.to_owned());
        }
        let set = ctx.str("colour_space")?;
        if !set.is_empty() {
            return ctx
                .colour
                .resolve(set)
                .map(str::to_owned)
                .ok_or_else(|| ctx.error(format!("names {set}, which the OCIO config doesn't have")));
        }
        let text = opened.parts.first().map(|p| p.text.as_slice()).unwrap_or_default();
        Ok(ctx.colour.input_space(&path.to_string_lossy(), text).space)
    }

    fn band(
        &self,
        ctx: &Ctx<'_>,
        at: &At,
        opened: &Opened,
        part: usize,
        ty: i32,
        channels: &[String],
    ) -> Result<Arc<Band>> {
        let key: BandKey = (at.clone(), opened.stamp, part, ty, channels.to_vec());
        let slot = {
            let mut bands = lock(&self.bands);
            match bands.slots.get(&key) {
                Some(s) => Arc::clone(s),
                None => {
                    let s: BandSlot = Arc::default();
                    bands.slots.insert(key.clone(), Arc::clone(&s));
                    bands.order.push_back(key.clone());
                    s
                }
            }
        };
        let mut fresh = false;
        let made = slot.get_or_init(|| {
            fresh = true;
            let y0 = ty * TILE + opened.origin.1;
            let names: Vec<&str> = channels.iter().map(String::as_str).collect();
            let (planes, rows) =
                opened.file.decode_rows_of(part, y0, y0 + TILE, Some(&names)).map_err(|e| e.to_string())?;
            let dw = opened.parts[part].data_window;
            Ok(Arc::new(Band { planes, rows, x_min: dw.x_min, width: dw.width() }))
        });
        let band = made.clone().map_err(|e| ctx.error(e))?;
        if !fresh {
            return Ok(band);
        }
        let mut bands = lock(&self.bands);
        bands.bytes += band.bytes();
        while bands.bytes > BAND_BUDGET {
            let Some(old) = bands.order.pop_front() else { break };
            if let Some(s) = bands.slots.remove(&old)
                && let Some(Ok(b)) = s.get()
            {
                bands.bytes = bands.bytes.saturating_sub(b.bytes());
            }
        }
        Ok(band)
    }
}

/// Splits a channel name into its layer and channel, as Nuke reads EXRs.
fn split(name: &str) -> (String, String) {
    match name.rsplit_once('.') {
        Some((layer, ch)) => (layer.to_owned(), ch.to_ascii_lowercase()),
        None => {
            let ch = name.to_ascii_lowercase();
            let layer = match ch.as_str() {
                "r" | "g" | "b" | "a" => "rgba",
                "z" => "depth",
                _ => "other",
            };
            (layer.to_owned(), ch)
        }
    }
}

/// Slot order within a layer: r, g, b, a; then x, y, z; then the rest.
fn rank(ch: &str) -> (usize, String) {
    let order = ["r", "g", "b", "a", "x", "y", "z"];
    (order.iter().position(|o| *o == ch).unwrap_or(order.len()), ch.to_owned())
}

fn layout(ctx: &Ctx<'_>, file: ImageFile, parts: Vec<PartInfo>, stamp: (u64, SystemTime)) -> Result<Opened> {
    let first = parts.first().ok_or_else(|| ctx.error("reads a file with no parts"))?;
    let display = first.display_window;
    let origin = (display.x_min, display.y_min);
    let mut attributes: BTreeMap<String, String> = BTreeMap::new();
    for (k, v) in parts.iter().flat_map(|p| &p.text) {
        attributes.entry(k.clone()).or_insert_with(|| v.clone());
    }
    let mattes = crate::cryptomatte::names(&attributes);
    let mut layers: Vec<LayerSource> = Vec::new();
    let mut data_window = Rect::EMPTY;
    for part in &parts {
        let dw = part.data_window;
        data_window = data_window.union(&Rect::new(
            dw.x_min - origin.0,
            dw.y_min - origin.1,
            dw.x_max + 1 - origin.0,
            dw.y_max + 1 - origin.1,
        ));
        let mut mine: Vec<LayerSource> = Vec::new();
        for c in &part.channels {
            let (mut layer, ch) = split(&c.name);
            if layers.iter().any(|l| l.info.name == layer) {
                // Another part has this layer: name it after this part.
                layer = match &part.name {
                    Some(p) if layer == "rgba" => p.clone(),
                    Some(p) => format!("{p}.{layer}"),
                    None => format!("part{}.{layer}", part.index),
                };
            }
            let float = c.sample != Sample::Half;
            let at = match mine.iter().position(|l| l.info.name == layer) {
                Some(i) => i,
                None => {
                    mine.push(LayerSource {
                        info: LayerInfo { name: layer.clone(), channels: Vec::new(), precision: Precision::Half },
                        part: part.index,
                        channels: Vec::new(),
                        colour: true,
                        ids: false,
                    });
                    mine.len() - 1
                }
            };
            let l = &mut mine[at];
            l.info.channels.push(ch);
            l.channels.push(c.name.clone());
            if float {
                l.info.precision = Precision::Float;
            }
        }
        for l in &mut mine {
            let mut pairs: Vec<(String, String)> = l.info.channels.drain(..).zip(l.channels.drain(..)).collect();
            pairs.sort_by_key(|(ch, _)| rank(ch));
            if pairs.len() > 4 {
                return Err(ctx.error(format!(
                    "reads layer {} with {} channels; a layer holds 4",
                    l.info.name,
                    pairs.len()
                )));
            }
            let has = |c: &str| pairs.iter().any(|(ch, _)| ch == c);
            l.ids = mattes.iter().any(|m| crate::cryptomatte::level(&l.info.name, m).is_some());
            l.colour = !l.ids
                && has("r")
                && has("g")
                && has("b")
                && pairs.iter().all(|(ch, _)| matches!(ch.as_str(), "r" | "g" | "b" | "a"));
            (l.info.channels, l.channels) = pairs.into_iter().unzip();
        }
        layers.extend(mine);
    }
    layers.sort_by_key(|l| l.info.name != "rgba");
    let format = Format {
        width: u32::try_from(display.width()).unwrap_or(0),
        height: u32::try_from(display.height()).unwrap_or(0),
        aspect: 1.0,
    };
    Ok(Opened {
        part_fingerprints: (0..parts.len()).map(|_| OnceLock::new()).collect(),
        file,
        parts,
        layers,
        format,
        origin,
        data_window,
        attributes: Arc::new(attributes),
        stamp,
        fingerprint: OnceLock::new(),
    })
}

impl Opened {
    /// Read is a leaf. Downstream edits can reuse its complete working-space
    /// tile. Time placement and holds have already resolved to the input file.
    fn proxy_key(&self, ctx: &Ctx<'_>, info: &ImageInfo, at: &At, tile: TileId) -> Option<u128> {
        let ImageFile::Exr(file) = &self.file else { return None };
        if !(1..=MAX_LAYERS).contains(&info.layers.len()) || self.stamp.0 > 512 << 20 {
            return None;
        }
        // Narrow the fingerprint only when one layer unambiguously
        // identifies one part. Other requests keep the whole-file key.
        // Reload clears both kinds even when file dates were restored.
        let part = if let [layer] = info.layers.as_slice()
            && self.parts.len() > 1
        {
            let mut matches = self.layers.iter().filter(|l| l.info.name == layer.name);
            let first = matches.next()?.part;
            matches.next().is_none().then_some(first)
        } else {
            None
        };
        let slot = match part {
            Some(p) => self.part_fingerprints.get(p)?,
            None => &self.fingerprint,
        };
        let content = (*slot.get_or_init(|| {
            let mut h = Xxh3::new();
            if let Some(p) = part {
                file.fingerprint_part_into(&mut h, self.stamp, p).ok()?;
            } else {
                file.fingerprint_into(&mut h, self.stamp).ok()?;
            }
            Some(h.digest128())
        }))?;
        let space = Read::input_space(ctx, &at.0, self).ok()?;
        let transform = ctx.colour.convert(&space, ctx.working).ok()?;
        let mut h = Xxh3::new();
        // Bump the algorithm tag on changes to decoding or proxy maths.
        ("read-exr-v1", env!("CARGO_PKG_VERSION"), cfg!(target_endian = "little"), TILE).hash(&mut h);
        (at, self.stamp, content, self.origin, self.data_window).hash(&mut h);
        if ctx.bool("raw_data").ok()? {
            "raw-data".hash(&mut h);
        }
        (ctx.proxy, tile, ctx.output, &info.layers, info.data_window).hash(&mut h);
        for format in [&self.format, &info.format, ctx.format] {
            (format.width, format.height, format.aspect.to_bits()).hash(&mut h);
        }
        (ctx.working, space, ctx.colour.spec(), ctx.colour.revision(), transform.cache_id()).hash(&mut h);
        Some(h.digest128())
    }
}

impl Op for Read {
    fn clear_cache(&self) {
        lock(&self.frames).clear();
        lock(&self.files).clear();
        *lock(&self.bands) = Bands::default();
        protostar_io::movie::Movie::clear_cache();
    }

    fn narrows(&self) -> bool {
        true
    }

    fn info(&self, ctx: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let Some(at) = self.file_at(ctx)? else {
            return Ok(ImageInfo::empty(*ctx.format, ctx.working));
        };
        let opened = self.open(ctx, &at)?;
        Self::input_space(ctx, &at.0, &opened)?;
        let raw = ctx.bool("raw_data")?;
        Ok(ImageInfo {
            format: ctx.proxy.format(opened.format),
            data_window: ctx.proxy.rect(opened.data_window),
            layers: opened
                .layers
                .iter()
                .map(|l| {
                    let mut layer = l.info.clone();
                    if raw {
                        layer.precision = Precision::Float;
                    }
                    layer
                })
                .collect(),
            colour_space: ctx.colour.resolve(ctx.working).unwrap_or(ctx.working).to_owned(),
            attributes: Arc::clone(&opened.attributes),
        })
    }

    /// The sequence's first and last frames, moved by the node's time offset.
    fn frame_range(&self, ctx: &Ctx<'_>, _: Option<[f64; 2]>) -> Result<Option<[f64; 2]>> {
        let path = ctx.expand(ctx.str("path")?);
        let seq = Sequence::parse(Path::new(&path));
        if path.is_empty() || seq.is_single() {
            return Ok(None);
        }
        let frames = self.frames_of(ctx, &seq, &path)?;
        let offset = ctx.frame - ctx.source_frame;
        Ok(match (frames.first(), frames.last()) {
            (Some(a), Some(b)) => Some([*a as f64 + offset, *b as f64 + offset]),
            _ => None,
        })
    }

    fn key(&self, ctx: &Ctx<'_>, h: &mut dyn Hasher) -> Result<()> {
        let Some(at) = self.file_at(ctx)? else {
            h.write_u8(0);
            return Ok(());
        };
        let opened = self.open(ctx, &at)?;
        h.write(at.0.to_string_lossy().as_bytes());
        h.write_i64(at.1);
        h.write_u64(opened.stamp.0);
        let since = opened.stamp.1.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
        h.write_u128(since.as_nanos());
        h.write(Self::input_space(ctx, &at.0, &opened)?.as_bytes());
        Ok(())
    }

    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, _: &[Option<Input>]) -> Result<Tile> {
        let mut out = Tile::default();
        let Some(at) = self.file_at(ctx)? else {
            for l in &info.layers {
                out.layers.insert(l.name.clone(), Arc::new(Plane::zero()));
            }
            return Ok(out);
        };
        let opened = self.open(ctx, &at)?;
        let k = ctx.proxy.factor();
        if k == 1 {
            return self.full_tile(ctx, info, tile, &at, &opened);
        }
        let ticket = self.disk.as_ref().and_then(|disk| {
            let generation = disk.generation()?;
            let key = opened.proxy_key(ctx, info, &at, tile)?;
            Some((disk, generation, key))
        });
        if let Some((disk, generation, key)) = ticket {
            let mut names: Vec<_> = info.layers.iter().map(|l| l.name.as_str()).collect();
            names.sort_unstable();
            if let Some(hit) = disk.load(generation, key, &names) {
                return Ok(hit);
            }
        }
        // At a proxy scale: the mean of each k × k block of the full
        // tiles under this one. Their k bands of each part are decoded
        // side by side first, as k tiles at full resolution would be;
        // otherwise a frame of few proxy tiles decodes few bands at once.
        let parts: Vec<(usize, Vec<String>)> = {
            let mut by_part: BTreeMap<usize, Vec<String>> = BTreeMap::new();
            for l in opened.layers.iter().filter(|l| info.layer(&l.info.name).is_some()) {
                by_part.entry(l.part).or_default().extend(l.channels.iter().cloned());
            }
            by_part
                .into_iter()
                .map(|(p, mut c)| {
                    (p, {
                        c.sort();
                        c
                    })
                })
                .collect()
        };
        let rows: Vec<i32> = (0..k)
            .map(|fy| tile.ty * k + fy)
            .filter(|ty| ty * TILE < opened.data_window.y1 && (ty + 1) * TILE > opened.data_window.y0)
            .collect();
        std::thread::scope(|s| {
            for (part, channels) in &parts {
                for ty in &rows {
                    let (at, opened) = (&at, &opened);
                    s.spawn(move || {
                        // An error shows again below, where it is returned.
                        let _ = self.band(ctx, at, opened, *part, *ty, channels);
                    });
                }
            }
        });
        let mut sums: HashMap<String, Plane> = info.layers.iter().map(|l| (l.name.clone(), Plane::zero())).collect();
        let w = 1.0 / (k * k) as f32;
        let ids: Vec<&str> = opened.layers.iter().filter(|l| l.ids).map(|l| l.info.name.as_str()).collect();
        for fy in 0..k {
            for fx in 0..k {
                let full = TileId { tx: tile.tx * k + fx, ty: tile.ty * k + fy };
                if full.rect().intersect(&opened.data_window).is_empty() {
                    continue;
                }
                let made = self.full_tile(ctx, info, full, &at, &opened)?;
                for (name, plane) in &made.layers {
                    let Some(sum) = sums.get_mut(name) else { continue };
                    let r = full.rect();
                    if ids.contains(&name.as_str()) {
                        // The mean of two IDs is neither: keep one pixel's.
                        for y in (r.y0..r.y1).step_by(k as usize) {
                            for x in (r.x0..r.x1).step_by(k as usize) {
                                let v = plane.px[Plane::index(full, x + k / 2, y + k / 2)];
                                sum.px[Plane::index(tile, x.div_euclid(k), y.div_euclid(k))] = v;
                            }
                        }
                        continue;
                    }
                    for y in r.y0..r.y1 {
                        for x in r.x0..r.x1 {
                            let v = plane.px[Plane::index(full, x, y)];
                            let to = &mut sum.px[Plane::index(tile, x.div_euclid(k), y.div_euclid(k))];
                            for c in 0..4 {
                                to[c] += v[c] * w;
                            }
                        }
                    }
                }
            }
        }
        for (name, plane) in sums {
            out.layers.insert(name, Arc::new(plane));
        }
        if let Some((disk, generation, key)) = ticket
            && std::fs::metadata(&at.0)
                .ok()
                .is_some_and(|m| (m.len(), m.modified().ok()) == (opened.stamp.0, Some(opened.stamp.1)))
        {
            disk.save(generation, key, &out);
        }
        Ok(out)
    }
}

impl Read {
    /// Tile `tile` at full resolution, of the layers `info` lists.
    fn full_tile(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, at: &At, opened: &Opened) -> Result<Tile> {
        let mut out = Tile::default();
        let space = Self::input_space(ctx, &at.0, opened)?;
        let raw = ctx.bool("raw_data")?;
        let to_working = ctx.colour.convert(&space, ctx.working)?;
        let r = tile.rect();
        let (ox, oy) = opened.origin;
        // Only the layers asked for, and of each part only their channels.
        let layers: Vec<&LayerSource> = opened.layers.iter().filter(|l| info.layer(&l.info.name).is_some()).collect();
        let channels = |part: usize| -> Vec<String> {
            let mut c: Vec<String> =
                layers.iter().filter(|l| l.part == part).flat_map(|l| l.channels.iter().cloned()).collect();
            c.sort();
            c
        };
        for l in layers.iter().copied() {
            let band = self.band(ctx, at, opened, l.part, tile.ty, &channels(l.part))?;
            let sources: Vec<_> = l
                .channels
                .iter()
                .map(|c| band.planes.iter().find(|p| &p.name == c).map(|p| p.samples.as_slice()))
                .collect();
            let mut plane = Plane::zero();
            // Clip once per layer. A multipart file can have a different
            // data window on each part, including negative file origins.
            let left = i64::from(band.x_min) - i64::from(ox);
            let start = left.max(i64::from(r.x0));
            let end = (left + band.width as i64).min(i64::from(r.x1));
            if start < end {
                let width = (end - start) as usize;
                for y in r.y0..r.y1 {
                    let fy = y + oy;
                    if !band.rows.contains(&fy) {
                        continue;
                    }
                    let src = (fy - band.rows.start) as usize * band.width + (start - left) as usize;
                    let dst = Plane::index(tile, start as i32, y);
                    let row = &mut plane.px[dst..dst + width];
                    // Keep the common case a straight zip of four planes.
                    // Sparse channels and data layers retain their slot order.
                    if let [Some(a), Some(b), Some(c), Some(d)] = sources.as_slice() {
                        let range = src..src + width;
                        let (a, b, c, d) = (&a[range.clone()], &b[range.clone()], &c[range.clone()], &d[range]);
                        for i in 0..width {
                            row[i] = [a[i], b[i], c[i], d[i]];
                        }
                    } else {
                        for (slot, samples) in sources.iter().enumerate() {
                            if let Some(samples) = samples {
                                for (px, value) in row.iter_mut().zip(&samples[src..src + width]) {
                                    px[slot] = *value;
                                }
                            }
                        }
                    }
                }
            }
            if !raw && l.colour && !to_working.is_no_op() {
                let alpha = l.info.slot("a");
                for px in &mut plane.px {
                    let a = px[3];
                    if alpha != Some(3) {
                        px[3] = 1.0;
                    }
                    to_working.apply_rgba(px);
                    px[3] = a;
                }
            }
            if !raw && l.colour && opened.file.straight_alpha() && l.info.slot("a") == Some(3) {
                for px in &mut plane.px {
                    let a = px[3];
                    for c in &mut px[..3] {
                        *c *= a;
                    }
                }
            }
            out.layers.insert(l.info.name.clone(), Arc::new(plane));
        }
        Ok(out)
    }
}
