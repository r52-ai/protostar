// SPDX-License-Identifier: MIT OR Apache-2.0
//! Text: lines of type over the comp's format. It runs on the CPU, as Read
//! does, and its tiles are uploaded: type is a few outlines, not a sum over
//! pixels.
//!
//! Each glyph's outline comes from the font, its curves cut into lines, and
//! each pixel is filled by how much of its area the outlines cover, with
//! Roto's exact area of a pixel beside an edge. Letters sit side by side by
//! the font's own widths plus Tracking; pairs aren't kerned. Colour comes
//! out premultiplied.

use std::sync::Arc;

use protostar_engine::{Ctx, ImageInfo, Input, Op, Plane, Rect, Result, Tile, TileId};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, MetadataProvider};

use crate::roto::edge_area;

const REGULAR: &[u8] = include_bytes!("../../crates/protostar-app/assets/fonts/Inter-Regular.ttf");
const SEMIBOLD: &[u8] = include_bytes!("../../crates/protostar-app/assets/fonts/Inter-SemiBold.ttf");
const MONO: &[u8] = include_bytes!("../../crates/protostar-app/assets/fonts/JetBrainsMono-Regular.ttf");

type P = [f64; 2];

/// Collects outlines as straight edges, y down.
struct Edges {
    out: Vec<[P; 2]>,
    origin: P,
    start: P,
    at: P,
}

impl Edges {
    fn place(&self, x: f32, y: f32) -> P {
        [self.origin[0] + f64::from(x), self.origin[1] - f64::from(y)]
    }

    fn line(&mut self, to: P) {
        if to != self.at {
            self.out.push([self.at, to]);
        }
        self.at = to;
    }

    /// Cuts a curve into pieces short enough to look round.
    fn curve(&mut self, length: f64, at: impl Fn(f64) -> P) {
        let n = (length.sqrt() * 1.5).ceil().clamp(2.0, 64.0) as usize;
        for i in 1..=n {
            self.line(at(i as f64 / n as f64));
        }
    }
}

fn apart(a: P, b: P) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

impl OutlinePen for Edges {
    fn move_to(&mut self, x: f32, y: f32) {
        self.close();
        self.start = self.place(x, y);
        self.at = self.start;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.line(self.place(x, y));
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (a, c, b) = (self.at, self.place(cx, cy), self.place(x, y));
        self.curve(apart(a, c) + apart(c, b), |t| {
            let u = 1.0 - t;
            [0, 1].map(|i| u * u * a[i] + 2.0 * u * t * c[i] + t * t * b[i])
        });
    }

    fn curve_to(&mut self, cx: f32, cy: f32, dx: f32, dy: f32, x: f32, y: f32) {
        let (a, c, d, b) = (self.at, self.place(cx, cy), self.place(dx, dy), self.place(x, y));
        self.curve(apart(a, c) + apart(c, d) + apart(d, b), |t| {
            let u = 1.0 - t;
            [0, 1].map(|i| u * u * u * a[i] + 3.0 * u * u * t * c[i] + 3.0 * u * t * t * d[i] + t * t * t * b[i])
        });
    }

    fn close(&mut self) {
        self.line(self.start);
    }
}

/// The text's outlines as edges, in pixels from the frame's top left.
///
/// # Errors
/// When a setting doesn't read, or the font file can't be used.
pub fn edges(ctx: &Ctx<'_>) -> Result<Vec<[P; 2]>> {
    let size = ctx.f64("size")?;
    let text = ctx.str("text")?;
    if size <= 0.0 || text.trim().is_empty() {
        return Ok(Vec::new());
    }
    let file = ctx.str("font_file")?.trim().to_owned();
    let own;
    let data: &[u8] = if file.is_empty() {
        match ctx.str("typeface")? {
            "regular" => REGULAR,
            "mono" => MONO,
            _ => SEMIBOLD,
        }
    } else {
        own = std::fs::read(&file).map_err(|e| ctx.error(format!("can't read the font {file}: {e}")))?;
        &own
    };
    let font = FontRef::from_index(data, 0).map_err(|e| ctx.error(format!("can't use the font {file}: {e}")))?;
    let em = Size::new(size as f32);
    let metrics = font.metrics(em, LocationRef::default());
    let widths = font.glyph_metrics(em, LocationRef::default());
    let (chars, outlines) = (font.charmap(), font.outline_glyphs());
    let (up, down) = (f64::from(metrics.ascent), f64::from(-metrics.descent));
    let step = (up + down + f64::from(metrics.leading)) * ctx.f64("leading")?;
    let track = ctx.f64("tracking")? * size;
    let at = ctx.numbers("position")?;
    let at = [0, 1].map(|i| at.get(i).copied().unwrap_or(0.0));
    let middle = [f64::from(ctx.format.width) / 2.0 + at[0], f64::from(ctx.format.height) / 2.0 + at[1]];
    let align = match ctx.str("align")? {
        "left" => 0.0,
        "right" => 1.0,
        _ => 0.5,
    };
    let lines: Vec<&str> = text.split('\n').map(|l| l.trim_end_matches('\r')).collect();
    let tall = up + down + step * (lines.len() - 1) as f64;
    let mut pen = Edges { out: Vec::new(), origin: [0.0; 2], start: [0.0; 2], at: [0.0; 2] };
    for (row, line) in lines.iter().enumerate() {
        let glyphs: Vec<_> = line
            .chars()
            .map(|c| {
                let id = chars.map(c).unwrap_or_default();
                (id, f64::from(widths.advance_width(id).unwrap_or(0.0)) + track)
            })
            .collect();
        // The last letter's tracking is after the line, not in it.
        let wide = glyphs.iter().map(|g| g.1).sum::<f64>() - if glyphs.is_empty() { 0.0 } else { track };
        let mut x = middle[0] - wide * align;
        let y = middle[1] - tall / 2.0 + up + step * row as f64;
        for (id, width) in glyphs {
            if let Some(glyph) = outlines.get(id) {
                pen.origin = [x, y];
                pen.start = pen.origin;
                pen.at = pen.origin;
                glyph
                    .draw(DrawSettings::unhinted(em, LocationRef::default()), &mut pen)
                    .map_err(|e| ctx.error(format!("can't draw a letter: {e}")))?;
                pen.close();
            }
            x += width;
        }
    }
    Ok(pen.out)
}

/// The pixels the edges can touch.
#[must_use]
pub fn window(edges: &[[P; 2]], format: Rect) -> Rect {
    if edges.is_empty() {
        return Rect::EMPTY;
    }
    let all = || edges.iter().flatten();
    let low = |i: usize| all().map(|p| p[i]).fold(f64::MAX, f64::min).clamp(-1e8, 1e8).floor() as i32;
    let high = |i: usize| all().map(|p| p[i]).fold(f64::MIN, f64::max).clamp(-1e8, 1e8).ceil() as i32;
    Rect::new(low(0), low(1), high(0), high(1)).intersect(&format)
}

/// How much of each pixel of `r` the outlines cover, row by row. An edge
/// adds its area to the pixels it crosses, and its whole height to every
/// pixel right of them.
#[must_use]
pub fn cover(edges: &[[P; 2]], r: Rect) -> Vec<f32> {
    let w = r.width() as usize;
    let mut out = vec![0.0f32; w * r.height() as usize];
    let mut own = vec![0.0f64; w];
    let mut rest = vec![0.0f64; w + 1];
    for y in r.y0..r.y1 {
        own.fill(0.0);
        rest.fill(0.0);
        let (top, low) = (f64::from(y), f64::from(y) + 1.0);
        for [a, b] in edges {
            let (y0, y1) = (a[1].min(b[1]).max(top), a[1].max(b[1]).min(low));
            if y0 >= y1 {
                continue;
            }
            let x_at = |y: f64| a[0] + (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]);
            let (xa, xb) = (x_at(y0), x_at(y1));
            // Pixels [first, past) are crossed; those after are right of it.
            let cell = |x: f64| ((x.floor() - f64::from(r.x0)).clamp(0.0, w as f64)) as usize;
            let (first, past) = (cell(xa.min(xb)), cell(xa.max(xb) + 1.0));
            for (i, v) in own.iter_mut().enumerate().take(past).skip(first) {
                *v += edge_area(*a, *b, f64::from(r.x0 + i as i32), top);
            }
            rest[past] += if b[1] > a[1] { y1 - y0 } else { y0 - y1 };
        }
        let mut left = 0.0;
        for x in 0..w {
            left += rest[x];
            out[(y - r.y0) as usize * w + x] = (own[x] + left).abs().min(1.0) as f32;
        }
    }
    out
}

#[derive(Debug, Default)]
pub struct Text;

/// The fitted panel and reveal use the actual outlines, including descenders.
/// Movement and opacity are computed once for the title and its panel together.
struct Title {
    paths: Vec<[P; 2]>,
    bounds: Rect,
    background: [f32; 4],
    opacity: f32,
    pad: i32,
    fit: f64,
    slide: f64,
}

const UNCLIPPED: Rect = Rect::new(-100000000, -100000000, 100000000, 100000000);

/// The complete, moving title before a reveal or the frame trims it.
/// Padding stays fixed in pixels as the lettering scales about `anchor`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub ink: Rect,
    pub padding: i32,
    pub anchor: [f64; 2],
    /// Largest type size that fits a template. Free titles have no layout limit.
    pub fit_size: f64,
}

/// Measure with the renderer's font, spacing, alignment and animation, without
/// rasterizing any tiles. An empty title has no handles.
///
/// # Errors
/// Returns the same font or parameter error as rendering the title.
pub fn placement(ctx: &Ctx<'_>) -> Result<Option<Placement>> {
    let laid = title(ctx)?;
    let ink = window(&laid.paths, UNCLIPPED);
    if ink.is_empty() {
        return Ok(None);
    }
    let position = ctx.numbers("position")?;
    let mut anchor = [f64::from(ctx.format.width) * 0.5, f64::from(ctx.format.height) * 0.5];
    // Fitted layouts grow from the corner or centre used in title().
    match ctx.str("layout")? {
        "bug" => anchor = [f64::from(ink.x1), f64::from(ink.y0)],
        "lower" => anchor = [f64::from(ink.x0), f64::from(ink.y1)],
        "card" => anchor = [f64::from(ink.x0 + ink.x1) * 0.5, f64::from(ink.y0 + ink.y1) * 0.5],
        _ => {
            anchor[0] += position.first().copied().unwrap_or_default() - laid.slide;
            anchor[1] += position.get(1).copied().unwrap_or_default();
        }
    }
    Ok(Some(Placement { ink, padding: laid.pad, anchor, fit_size: ctx.f64("size")? * laid.fit }))
}

fn progress(ctx: &Ctx<'_>) -> Result<f64> {
    if ctx.str("motion")? == "none" {
        return Ok(1.0);
    }
    let f = ctx.source_frame - ctx.first_frame as f64 - ctx.f64("start")?;
    let duration = ctx.f64("duration")?;
    if f < 0.0 || (duration > 0.0 && f >= duration) {
        return Ok(0.0);
    }
    let mut ease = ctx.f64("ease")?;
    let distance = if duration > 0.0 {
        ease = ease.min(((duration - 1.0) * 0.5).floor());
        f.min(duration - 1.0 - f)
    } else {
        f
    };
    if ease <= 0.0 {
        return Ok(1.0);
    }
    let t = (distance / ease).clamp(0.0, 1.0);
    Ok(t * t * (3.0 - 2.0 * t))
}

fn title(ctx: &Ctx<'_>) -> Result<Title> {
    let mut paths = edges(ctx)?;
    let format = Rect::size(ctx.format.width, ctx.format.height);
    let (w, h) = (f64::from(format.width()), f64::from(format.height()));
    let layout = ctx.str("layout")?;
    let motion = ctx.str("motion")?;
    let t = progress(ctx)?;
    let opacity = if motion == "reveal" { 1.0 } else { t as f32 };
    let mut background = [0.0; 4];
    let mut pad = 0;
    let mut fit = f64::INFINITY;
    if !paths.is_empty() && layout != "free" {
        let raw = window(&paths, UNCLIPPED);
        let (iw, ih) = (f64::from(raw.width().max(1)), f64::from(raw.height().max(1)));
        let (width, height) = match layout {
            "bug" => (0.22, 0.08),
            "lower" => (0.74, 0.17),
            _ => (0.74, 0.55),
        };
        fit = (width * w / iw).min(height * h / ih);
        let scale = fit.min(1.0);
        let offset = ctx.numbers("position")?;
        let (x, y) = match layout {
            "bug" => (w * 0.87 - iw * scale, h * 0.13),
            "lower" => (w * 0.13, h * 0.87 - ih * scale),
            _ => ((w - iw * scale) * 0.5, (h - ih * scale) * 0.5),
        };
        for p in paths.iter_mut().flatten() {
            p[0] = (p[0] - f64::from(raw.x0)) * scale + x + offset[0];
            p[1] = (p[1] - f64::from(raw.y0)) * scale + y + offset.get(1).copied().unwrap_or_default();
        }
        background = ctx.rgba("backplate")?;
        pad = (w.min(h) * 0.02).round() as i32;
    }
    let slide = if motion == "slide" { w * 0.08 * (1.0 - t) } else { 0.0 };
    if slide != 0.0 {
        for p in paths.iter_mut().flatten() {
            p[0] -= slide;
        }
    }
    let mut bounds = window(&paths, format);
    if !bounds.is_empty() {
        bounds = bounds.expand(pad, pad).intersect(&format);
        if motion == "reveal" {
            bounds.x1 = bounds.x0 + (f64::from(bounds.width()) * t).round() as i32;
        }
    }
    if t == 0.0 {
        bounds = Rect::EMPTY;
    }
    Ok(Title { paths, bounds, background, opacity, pad, fit, slide })
}

impl Op for Text {
    fn key(&self, ctx: &Ctx<'_>, h: &mut dyn std::hash::Hasher) -> Result<()> {
        h.write_u64(progress(ctx)?.to_bits());
        let file = ctx.str("font_file")?.trim();
        if !file.is_empty() {
            let meta = std::fs::metadata(file).map_err(|e| ctx.error(format!("can't read the font {file}: {e}")))?;
            h.write_u64(meta.len());
            if let Ok(mtime) = meta.modified() {
                h.write_u128(mtime.duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos());
            }
        }
        Ok(())
    }

    fn info(&self, ctx: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let mut info = crate::generated(ctx);
        info.data_window = title(ctx)?.bounds;
        Ok(info)
    }

    fn render(&self, ctx: &Ctx<'_>, _: &ImageInfo, tile: TileId, _: &[Option<Input>]) -> Result<Tile> {
        let colour = ctx.rgba("colour")?;
        let r = tile.rect();
        let Title { paths, bounds, background: bg, opacity, .. } = title(ctx)?;
        let cover = cover(&paths, r);
        let mut plane = Plane::zero();
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                let a = colour[3] * cover[((y - r.y0) * r.width() as i32 + x - r.x0) as usize];
                if bounds.contains(x, y) {
                    let behind = bg[3] * (1.0 - a);
                    plane.px[Plane::index(tile, x, y)] = [
                        (colour[0] * a + bg[0] * behind) * opacity,
                        (colour[1] * a + bg[1] * behind) * opacity,
                        (colour[2] * a + bg[2] * behind) * opacity,
                        (a + behind) * opacity,
                    ];
                }
            }
        }
        let mut out = Tile::default();
        out.layers.insert("rgba".to_owned(), Arc::new(plane));
        Ok(out)
    }
}
