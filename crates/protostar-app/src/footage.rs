// SPDX-License-Identifier: MIT OR Apache-2.0
//! What frames a Read's files cover, and the comp's own settings. A Read
//! holds its first or last picture outside its files, so footage numbered
//! elsewhere than the comp looks like one still: the app fits a new comp's
//! frames, size and rate to the first sequence it reads, and Properties says
//! what the files are and offers what differs (ADR 0054).

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use egui::{RichText, Ui};
use protostar_color::Colour;
use protostar_graph::comp::{Format, Frames, Settings};
use protostar_graph::{Comp, Id, Node};
use protostar_io::image::ImageFile;
use protostar_io::sequence::Sequence;
use serde_json::{Value as Json, json};

use crate::app::as_sequence;
use crate::ask::Ask;
use crate::controls;
use crate::fields::{Face, Fields, Out, show_number};
use crate::spaces;
use crate::theme::{self, token};

pub(crate) mod timing;

/// The frames a path's files cover.
#[derive(Clone, Debug, PartialEq)]
pub struct Footage {
    /// In the files' own numbers.
    pub first: i64,
    pub last: i64,
    /// How many files there are: fewer than the range when some are missing.
    pub count: usize,
    /// Keep the frame numbers only for sequences with gaps. The timing
    /// inspector can then identify a missing frame without another scan.
    pub sparse: Option<Vec<i64>>,
    /// The path names one frame of these; this one names them all.
    pub whole: Option<String>,
    /// The first file's size, and its rate if it says.
    pub format: Option<Format>,
    pub fps: Option<[u32; 2]>,
    pub movie: Option<String>,
}

impl Footage {
    /// Looks on disk; `None` for a still, or when nothing is there.
    #[must_use]
    pub fn of(path: &str, variables: &BTreeMap<String, String>) -> Option<Self> {
        let full = protostar_engine::expand(path, variables);
        let mut seq = Sequence::parse(Path::new(&full));
        let mut whole = None;
        if seq.is_single() {
            seq = Sequence::parse(Path::new(&as_sequence(Path::new(&full))));
            whole = Some(as_sequence(Path::new(path)));
        }
        let frames = seq.frames().ok()?;
        let (first, last) = (*frames.first()?, *frames.last()?);
        if whole.is_some() && (frames.len() < 2 || whole.as_deref() == Some(path)) {
            return None;
        }
        let file = ImageFile::open(&seq.path(first)).ok();
        let movie = match &file {
            Some(ImageFile::Movie(m)) => {
                let i = &m.movie.info;
                let alpha = if i.alpha { "Alpha" } else { "No alpha" };
                let sound = match i.audio_tracks {
                    0 => "No audio".into(),
                    1 => "1 audio track · Select in Write → Audio".into(),
                    n => format!("{n} audio tracks · Select in Write → Audio"),
                };
                Some(format!("{}/{} fps · {alpha} · {sound}", i.fps[0], i.fps[1]))
            }
            _ => None,
        };
        let part = file.and_then(|f| f.parts().ok()).and_then(|p| p.into_iter().next());
        let size = |n: usize| u32::try_from(n).ok().filter(|n| *n > 0);
        let format = part.as_ref().and_then(|p| {
            let w = p.display_window;
            Some(Format { width: size(w.width())?, height: size(w.height())?, aspect: 1.0 })
        });
        let fps = part.and_then(|p| p.fps).map(usual);
        let count = frames.len();
        let sparse = (last.abs_diff(first) != (count - 1) as u64).then_some(frames);
        Some(Self { first, last, count, sparse, whole, format, fps, movie })
    }

    /// The comp frames these are at, moved by `node`'s time offset.
    fn at(&self, node: &Node) -> Frames {
        let by = node.time.as_ref().map_or(0, |t| t.offset);
        Frames { first: self.first.saturating_add(by), last: self.last.saturating_add(by) }
    }
}

/// `node`'s path, when it is a Read with one.
#[must_use]
pub fn path_of(node: &Node) -> Option<String> {
    let v = node.ty.is("protostar.read").then(|| node.params.get("path")?.at(0.0)).flatten()?;
    v.as_str().filter(|p| !p.is_empty()).map(str::to_owned)
}

/// The request that fits the comp to Read `id`'s files, when it is the
/// comp's only sequence: its frames, size and rate, each only if nobody has
/// set the comp's own.
#[must_use]
pub fn fit(comp: &Comp, id: Id) -> Option<Json> {
    let (now, new) = (&comp.settings, Settings::default());
    // Default numbers do not imply an empty shot. A title or mask can
    // already be animated at those exact defaults.
    if comp.graph.nodes.len() != 1
        || !comp.graph.nodes.contains_key(&id)
        || now.frames != new.frames
        || now.format != new.format
        || now.fps != new.fps
    {
        return None;
    }
    let node = comp.node(id)?;
    let footage = Footage::of(&path_of(node)?, &comp.settings.variables).filter(|f| f.whole.is_none())?;
    let mut request = json!({"cmd": "comp.set_settings"});
    let frames = footage.at(node);
    if frames != now.frames {
        request["frames"] = json!(frames);
    }
    if let Some(f) = footage.format.filter(|f| *f != now.format) {
        request["format"] = json!(f);
    }
    if let Some(r) = footage.fps.filter(|r| *r != now.fps) {
        request["fps"] = json!(r);
    }
    let changes = request.as_object().is_some_and(|r| r.len() > 1);
    changes.then_some(request)
}

/// The request that sets the comp's frames.
#[must_use]
pub fn set_frames(f: Frames) -> Json {
    json!({"cmd": "comp.set_settings", "frames": f})
}

fn set_format(f: Format) -> Json {
    json!({"cmd": "comp.set_settings", "format": f})
}

/// Timing visible on a graph card, without probing or decoding any media.
#[derive(Clone, Copy)]
pub(crate) enum Timing {
    Placement(protostar_graph::TimeRange),
    Shift(i64),
}

impl Timing {
    pub(crate) fn of(scene: &crate::props::PropScene<'_>, id: Id, node: &Node) -> Option<Self> {
        if node.ty.is("protostar.read") {
            return node.time.map(Self::Placement);
        }
        if node.ty.is("protostar.time-offset") {
            let v = scene.comp.value_at(scene.registry, id, "frames", scene.frame).ok()?;
            return Some(Self::Shift(v.as_f64()?.round() as i64));
        }
        None
    }

    pub(crate) fn badge(self) -> Option<String> {
        match self {
            Self::Placement(t) if t.offset == 0 => Some("Range".into()),
            Self::Placement(t) => Some(format!("{:+}f", t.offset)),
            Self::Shift(0) => None,
            Self::Shift(by) => Some(format!("{by:+}f")),
        }
    }

    fn range(t: protostar_graph::TimeRange) -> String {
        format!("Offset {:+}f · Active {}–{}", t.offset, t.first, t.last)
    }

    /// Describe the request at this node. A downstream retime can ask it for
    /// a different frame, and a Read can hold or black out a missing end.
    pub(crate) fn detail(self, node: &Node, frame: f64) -> String {
        let here = frame.round() as i64;
        let outside = node.time.is_some_and(|t| frame < t.first as f64 || frame > t.last as f64);
        let local = frame - node.time.map_or(0.0, |t| t.offset as f64);
        match self {
            Self::Placement(t) => {
                let range = Self::range(t);
                if node.disabled || outside {
                    format!("{range}\nComp {here} → Transparent")
                } else {
                    format!("{range}\nComp {here} → Source request {}", local.round() as i64)
                }
            }
            Self::Shift(_) if node.disabled => format!("Comp {here} → Input {here} · Bypassed"),
            Self::Shift(_) if outside => format!("Comp {here} → Input {} · Outside active range", local.round() as i64),
            Self::Shift(by) => format!("Comp {here} → Input {}", (local - by as f64).round() as i64),
        }
    }
}

/// A saved placement can be inspected and removed even with the file offline.
pub(crate) fn placement(ui: &mut Ui, id: Id, node: &Node, asks: &mut Vec<Ask>) {
    if let Some(t) = node.time {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(Timing::range(t)).color(token::STAGED));
            if ui
                .small_button("Reset placement")
                .on_hover_text("Remove this Read’s offset and trim. Keep the shot range and keys.")
                .clicked()
            {
                asks.push(Ask::send(json!({"cmd":"node.set_time","node":id,"clear":true})));
            }
        });
    }
}

/// What a Read's files cover, and what to do when that isn't what the comp
/// runs.
pub fn note(ui: &mut Ui, comp: &Comp, id: Id, footage: &Footage, frame: f64, asks: &mut Vec<Ask>) {
    let Some(node) = comp.node(id) else { return };
    let Footage { first, last, count, whole, format, fps, movie, .. } = footage;
    if let Some(whole) = whole {
        ui.label(RichText::new(format!("One frame of a sequence, {first} to {last}.")).color(token::WARN));
        if ui.button("Read the whole sequence").clicked() {
            asks.push(Ask::Footage { node: id, path: whole.clone() });
        }
        return;
    }
    let missing = (last - first + 1) as usize - count.min(&((last - first + 1) as usize));
    let mut text = format!("{count} frames, {first} to {last}");
    if missing > 0 {
        text.push_str(&format!(", {missing} missing"));
    }
    ui.label(RichText::new(text).color(if missing > 0 { token::WARN } else { token::MUTED }));
    let at = footage.at(node);
    let here = frame.round() as i64;
    let requested = (frame - node.time.map_or(0.0, |t| t.offset as f64)).round() as i64;
    if node.disabled || node.time.is_some_and(|t| frame < t.first as f64 || frame > t.last as f64) {
        ui.colored_label(token::WARN, format!("Comp {here} → Transparent"));
    } else if requested < *first || requested > *last {
        let side = if requested < *first { "before" } else { "after" };
        let black = node.params.get(side).and_then(|v| v.at(frame)).is_some_and(|v| v.as_str() == Some("black"));
        let shows = match (black, side) {
            (true, _) => "black",
            (_, "before") => "its first frame, held",
            _ => "its last frame, held",
        };
        ui.label(RichText::new(format!("The playhead is {side} it, so this shows {shows}.")).color(token::WARN));
    } else if node.time.is_some() {
        ui.label(RichText::new(format!("Comp {here} → Source {requested}")).color(token::STAGED));
    }
    if let Some(facts) = movie {
        ui.label(RichText::new(facts).small().color(token::MUTED));
    }
    if at != comp.settings.frames || node.time.is_some() {
        let shot = comp.settings.frames;
        ui.horizontal_wrapped(|ui| {
            let choices = [("Place at playhead", frame.round() as i64), ("Place at shot start", shot.first)];
            for (label, start) in choices {
                let end = start.saturating_add(last.saturating_sub(*first));
                let tip = format!("Show this clip at {start}–{end} with transparency outside it. Keep the shot range.");
                if ui.small_button(label).on_hover_text(tip).clicked() {
                    let offset = start.saturating_sub(*first);
                    let set = json!({"cmd": "node.set_time", "node": id, "in": start, "out": end, "offset": offset});
                    asks.push(Ask::send(set));
                }
            }
            let tip = "Keep the offset and use Before and After for the rest of the shot.";
            if node.time.is_some() && ui.small_button("Extend to shot").on_hover_text(tip).clicked() {
                let set = json!({"cmd": "node.set_time", "node": id, "in": shot.first, "out": shot.last});
                asks.push(Ask::send(set));
            }
        });
    }
    if comp.settings.frames != at && ui.is_rect_visible(ui.available_rect_before_wrap()) {
        let current = comp.settings.frames;
        let outside = |g: &protostar_graph::Graph| {
            g.nodes
                .values()
                .flat_map(|n| n.params.values())
                .flat_map(|p| p.keys())
                .filter(|k| {
                    (current.first as f64..=current.last as f64).contains(&k.frame)
                        && !(at.first as f64..=at.last as f64).contains(&k.frame)
                })
                .count()
        };
        let keys = outside(&comp.graph) + comp.graph.groups().into_iter().map(|(_, g)| outside(g)).sum::<usize>();
        if keys > 0 {
            ui.add(
                egui::Label::new(
                    RichText::new(format!("Keys outside the proposed range · {keys}")).small().color(token::WARN),
                )
                .wrap(),
            );
        }
    }
    let mut offer = |says: String, button: &str, tip: &str, request: Json| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(says).color(token::MUTED));
            if ui.button(button).on_hover_text(tip).clicked() {
                asks.push(Ask::send(request));
            }
        });
    };
    let comp = &comp.settings;
    if comp.frames != at {
        let says = format!("The comp runs {} to {}.", comp.frames.first, comp.frames.last);
        let label = format!("Change shot range to {}–{}", at.first, at.last);
        offer(says, &label, "Changes the entire shot. Animation keys stay at their current frames.", set_frames(at));
    }
    if let Some(f) = format.filter(|f| (f.width, f.height) != (comp.format.width, comp.format.height)) {
        let c = comp.format;
        let says = format!("It is {} × {}; the comp is {} × {}.", f.width, f.height, c.width, c.height);
        offer(says, "Use this size", "Make the comp the size of this footage", set_format(f));
    }
    if let Some(r) = fps.filter(|r| *r != comp.fps) {
        let says = format!("It is {} fps; the comp is {}.", rate(r), rate(comp.fps));
        offer(
            says,
            "Use this rate",
            "Run the comp at this footage's rate",
            json!({"cmd": "comp.set_settings", "fps": r}),
        );
    }
}

/// The frame rates offered.
const RATES: [[u32; 2]; 9] =
    [[24000, 1001], [24, 1], [25, 1], [30000, 1001], [30, 1], [48, 1], [50, 1], [60000, 1001], [60, 1]];

/// A file's rate as the one offered that it means: 2997/125 is 24000/1001.
fn usual([n, d]: [u32; 2]) -> [u32; 2] {
    let of = |[n, d]: [u32; 2]| f64::from(n) / f64::from(d.max(1));
    RATES.into_iter().find(|r| (of(*r) - of([n, d])).abs() < 0.002).unwrap_or([n, d])
}

fn rate([n, d]: [u32; 2]) -> String {
    show_number(f64::from(n) / f64::from(d.max(1)), 3)
}

/// The comp's frames, rate, format and colour: Properties with no node selected.
pub fn settings(ui: &mut Ui, s: &Settings, colour: Option<&Arc<Colour>>, fields: &mut Fields, asks: &mut Vec<Ask>) {
    ui.label(RichText::new("Comp").font(theme::bold(14.0)));
    ui.separator();
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut field = |ui: &mut Ui, name: &str, shown: String, set: &dyn Fn(f64) -> Option<Json>| {
        let key = format!("comp.{name}");
        ui.horizontal(|ui| {
            theme::label_cell(ui, name, 104.0);
            let (out, _) = fields.show(
                ui,
                &key,
                &format!("Comp {}", name.to_lowercase()),
                &shown,
                Face::number(controls::NUMBER),
                None,
            );
            if let Out::Typed(t) = out {
                match t.trim().parse().ok().and_then(set) {
                    Some(request) => asks.push(Ask::Typed { field: key.clone(), request }),
                    None => fields.refused(&key, format!("{name} is a whole number.")),
                }
            }
        });
        fields.show_error(ui, &key);
    };
    let whole = |v: f64| (v.fract() == 0.0 && v.abs() < 1e9).then_some(v as i64);
    let (frames, format) = (s.frames, s.format);
    field(ui, "First frame", frames.first.to_string(), &|v| Some(set_frames(Frames { first: whole(v)?, ..frames })));
    field(ui, "Last frame", frames.last.to_string(), &|v| Some(set_frames(Frames { last: whole(v)?, ..frames })));
    let pixels = |v: f64| whole(v).and_then(|v| u32::try_from(v).ok());
    field(ui, "Width", format.width.to_string(), &|v| Some(set_format(Format { width: pixels(v)?, ..format })));
    field(ui, "Height", format.height.to_string(), &|v| Some(set_format(Format { height: pixels(v)?, ..format })));
    ui.horizontal(|ui| {
        theme::label_cell(ui, "Frame rate", 104.0);
        controls::select(ui, "comp fps", "Frame rate", rate(s.fps), controls::NUMBER, |ui| {
            for r in RATES {
                if ui.selectable_label(r == s.fps, rate(r)).clicked() && r != s.fps {
                    asks.push(Ask::send(json!({"cmd": "comp.set_settings", "fps": r})));
                }
            }
        });
    });
    spaces::settings(ui, s, colour, asks);
    ui.add_space(8.0);
    ui.add(egui::Label::new(RichText::new("Select a node to see its parameters.").color(token::MUTED)).wrap());
}
