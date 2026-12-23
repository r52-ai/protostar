// SPDX-License-Identifier: MIT OR Apache-2.0
//! Rendering a Write from the app (ADR 0055): the buttons Properties shows
//! for one, and the strip under the header that follows each job. A render
//! is the command layer's `render.range`, on its own thread from a copy of
//! the comp, so the artist works on while it runs.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{RichText, Ui};
use protostar_graph::{Comp, Graph, Id, Node};
use protostar_io::movie::Codec;
use protostar_io::sequence::Sequence;
use protostar_nodes::write::{Encoding, FileType};
use serde_json::{Value as Json, json};

use crate::ask::Ask;
use crate::theme::token;

pub(crate) mod audio;

/// How a job stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Running,
    /// Stop was pressed; the frame it is on finishes first.
    Stopping,
    Done,
    Stopped,
    Failed(String),
}

/// A render the app follows, its own or an agent's.
#[derive(Clone, Debug)]
pub struct Job {
    pub id: String,
    pub node: Id,
    /// The Write's name when it began.
    pub name: String,
    /// Where it writes, the frame number still a pattern.
    pub path: String,
    pub frames: u64,
    pub done: u64,
    pub state: State,
    began: Instant,
    took: Duration,
}

impl Job {
    #[must_use]
    pub fn running(&self) -> bool {
        matches!(self.state, State::Running | State::Stopping)
    }

    /// Takes in what `render.status` says.
    fn update(&mut self, status: &Json) {
        if !self.running() {
            return;
        }
        self.done = status["frames_done"].as_u64().unwrap_or(self.done);
        self.took = self.began.elapsed();
        match status["state"].as_str() {
            Some("done") => self.state = State::Done,
            Some("cancelled") => self.state = State::Stopped,
            Some("failed") => {
                self.state = State::Failed(status["error"].as_str().unwrap_or("It failed without a reason.").into());
            }
            _ => {}
        }
    }

    /// How long is left, going by the frames so far.
    fn left(&self) -> Option<Duration> {
        let per = self.took.as_secs_f64() / (self.done > 0).then_some(self.done)? as f64;
        let s = per * self.frames.saturating_sub(self.done) as f64;
        // Whole minutes are near enough for a guess.
        Some(Duration::from_secs_f64(if s > 120.0 { (s / 60.0).round() * 60.0 } else { s }))
    }
}

/// The renders the app follows.
#[derive(Clone, Debug, Default)]
pub struct Renders {
    pub jobs: Vec<Job>,
    /// The frames rendered to each path since the app began, which the
    /// artist agreed to: rendering them again doesn't ask again.
    known: BTreeMap<String, BTreeSet<i64>>,
}

/// What the strip was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    Stop(String),
    Folder(PathBuf),
}

impl Renders {
    /// Whether `node` is being rendered.
    #[must_use]
    pub fn busy(&self, node: Id) -> bool {
        self.jobs.iter().any(|j| j.node == node && j.running())
    }

    /// Follows a job `render.range` has just begun. It takes the place of
    /// what the last one of the same Write came to.
    pub fn follow(&mut self, comp: &Comp, result: &Json) {
        let (Some(id), Ok(node)) = (result["job"].as_str(), serde_json::from_value::<Id>(result["node"].clone()))
        else {
            return;
        };
        let Some(n) = comp.node(node) else { return };
        let path = target(comp, n).unwrap_or_default();
        if let (Some(first), Some(last)) = (result["first"].as_i64(), result["last"].as_i64()) {
            self.known.entry(path.clone()).or_default().extend(first..=last);
        }
        self.jobs.retain(|j| j.node != node || j.running());
        let mut job = Job {
            id: id.to_owned(),
            node,
            name: n.name.clone(),
            path,
            frames: result["frames"].as_u64().unwrap_or(0),
            done: 0,
            state: State::Running,
            began: Instant::now(),
            took: Duration::ZERO,
        };
        job.update(result);
        self.jobs.push(job);
    }

    /// How many of `first` to `last` are at `path` that the artist hasn't
    /// agreed to replace.
    #[must_use]
    pub fn strangers(&self, path: &str, first: i64, last: i64) -> usize {
        let known = self.known.get(path);
        let seq = Sequence::parse(Path::new(path));
        if seq.is_single() || seq.is_movie() {
            return usize::from(known.is_none() && seq.path(first).is_file());
        }
        let asks = |f: &i64| (first..=last).contains(f) && known.is_none_or(|k| !k.contains(f));
        seq.frames().map_or(0, |f| f.iter().filter(|f| asks(f)).count())
    }

    /// Asks `status` how each running job stands.
    pub fn refresh(&mut self, mut status: impl FnMut(&str) -> Json) {
        for j in self.jobs.iter_mut().filter(|j| j.running()) {
            let now = status(&j.id);
            j.update(&now);
        }
    }

    /// A line for each job: how far it is, or what it came to.
    pub fn strip(&mut self, ui: &mut Ui) -> Option<Out> {
        let mut out = None;
        let mut close = None;
        for j in &mut self.jobs {
            egui::Frame::new().fill(token::SURFACE_2).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    match &j.state {
                        State::Running | State::Stopping => {
                            ui.label(format!("Rendering {}", j.name));
                            let of = j.done as f32 / j.frames.max(1) as f32;
                            let bar = egui::ProgressBar::new(of).desired_width(220.0).desired_height(8.0);
                            ui.add(bar).accessible_name(format!("Progress of {}", j.name));
                            let mut text = format!("{} of {}", j.done, count(j.frames));
                            if let Some(left) = j.left() {
                                text.push_str(&format!(", about {} left", spell(left)));
                            }
                            ui.label(RichText::new(text).color(token::MUTED));
                        }
                        State::Done => {
                            let text = format!("Rendered {} of {} in {}.", count(j.frames), j.name, spell(j.took));
                            ui.label(RichText::new(text).color(token::OK));
                        }
                        State::Stopped => {
                            ui.label(format!("Stopped {} after {} of {}.", j.name, j.done, count(j.frames)));
                        }
                        State::Failed(why) => {
                            let text = format!("{} stopped after {} of {}.", j.name, j.done, count(j.frames));
                            ui.label(RichText::new(text).color(token::ERROR));
                            ui.add(egui::Label::new(why).truncate()).on_hover_text(why);
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if j.running() {
                            let stopping = j.state == State::Stopping;
                            let b = egui::Button::new(if stopping { "Stopping…" } else { "Stop" }).small();
                            let tip = if is_movie(&j.path) {
                                "Stops after the frame it is on, and leaves no movie. One already there stays."
                            } else {
                                "Stops after the frame it is on. The frames already written stay."
                            };
                            if ui.add_enabled(!stopping, b).on_hover_text(tip).clicked() {
                                j.state = State::Stopping;
                                out = Some(Out::Stop(j.id.clone()));
                            }
                            return;
                        }
                        if ui.small_button("Close").clicked() {
                            close = Some(j.id.clone());
                        }
                        if let Some(dir) = folder(&j.path).filter(|_| j.done > 0)
                            && ui.small_button("Open the folder").clicked()
                        {
                            out = Some(Out::Folder(dir));
                        }
                        let path = RichText::new(&j.path).monospace().small().color(token::MUTED);
                        ui.add(egui::Label::new(path).truncate()).on_hover_text(&j.path);
                    });
                });
            });
        }
        if let Some(id) = close {
            self.jobs.retain(|j| j.id != id);
        }
        out
    }
}

fn count(n: u64) -> String {
    format!("{n} frame{}", if n == 1 { "" } else { "s" })
}

/// A time as someone would say it: `38 s`, `4 min 10 s`, `1 h 5 min`.
fn spell(t: Duration) -> String {
    let s = t.as_secs_f64().round().max(1.0) as u64;
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, 0, s) => format!("{s} s"),
        (0, m, 0) => format!("{m} min"),
        (0, m, s) => format!("{m} min {s} s"),
        (h, m, _) => format!("{h} h {m} min"),
    }
}

/// Where Write `node` writes: its path with the comp's variables in it,
/// from the root of the disk. `None` with no path, or for another node.
#[must_use]
pub fn target(comp: &Comp, node: &Node) -> Option<String> {
    let v = node.ty.is("protostar.write").then(|| node.params.get("path")?.at(0.0)).flatten()?;
    let path = v.as_str().filter(|p| !p.trim().is_empty())?;
    let full = protostar_engine::expand(path, &comp.settings.variables);
    let full = std::path::absolute(&full).unwrap_or_else(|_| PathBuf::from(full));
    Some(full.to_string_lossy().replace('\\', "/"))
}

fn folder(path: &str) -> Option<PathBuf> {
    Path::new(path).parent().filter(|d| d.is_dir()).map(Path::to_path_buf)
}

fn is_movie(path: &str) -> bool {
    Sequence::parse(Path::new(path)).is_movie()
}

fn is_single(path: &str) -> bool {
    Sequence::parse(Path::new(path)).is_single()
}

/// `path` with a place for the frame number, if it has none:
/// `shot.exr` as `shot.####.exr`. With no extension, an EXR.
#[must_use]
pub fn numbered(path: &str) -> String {
    if is_single(path) {
        let name = path.rfind(['/', '\\']).map_or(0, |i| i + 1);
        match path[name..].rfind('.').filter(|i| *i > 0) {
            Some(i) => format!("{}.####{}", &path[..name + i], &path[name + i..]),
            None => format!("{path}.####.exr"),
        }
    } else {
        path.to_owned()
    }
}

/// Every Write in the comp, in groups too.
#[must_use]
pub fn writes(graph: &Graph) -> Vec<Id> {
    let here = |g: &Graph| g.nodes.iter().filter(|(_, n)| n.ty.is("protostar.write")).map(|(id, _)| *id).collect();
    let mut out: Vec<Id> = here(graph);
    for (_, g) in graph.groups() {
        out.extend(here(g));
    }
    out
}

/// Why Write `node` can't render `first` to `last` yet, if it can't.
#[must_use]
pub fn missing(comp: &Comp, node: &Node, first: i64, last: i64) -> Option<&'static str> {
    match target(comp, node) {
        None => Some("Choose where to write first."),
        Some(p) if first < last && is_single(&p) => Some("This names one file, so each frame would replace the last."),
        Some(_) => None,
    }
}

/// Hidden settings keep their stored values when changing formats.
pub(crate) fn relevant(enc: Encoding, param: &str) -> bool {
    match param {
        "precision" | "compression" => enc.file_type == FileType::Exr,
        "bit_depth" => enc.file_type == FileType::Png,
        "codec" => enc.file_type == FileType::Movie,
        "youtube" => enc.codec == Some(Codec::H264),
        s if s.starts_with("audio_") => enc.file_type == FileType::Movie,
        "quality" => enc.file_type == FileType::Jpeg || enc.codec == Some(Codec::H264),
        "unpremultiply" => enc.file_type == FileType::Png || enc.codec == Some(Codec::ProRes4444),
        _ => true,
    }
}

fn summary(
    ui: &mut Ui,
    comp: &Comp,
    node: &Node,
    path: &str,
    frames: u64,
    size: Option<[u32; 2]>,
    audio: &mut bool,
) -> bool {
    let enc = match protostar_commands::render::encoding(comp, node) {
        Ok(e) => e,
        Err(e) => {
            ui.add(egui::Label::new(RichText::new(e.message).color(token::WARN)).wrap());
            return false;
        }
    };
    let format = match (enc.file_type, enc.codec) {
        (FileType::Exr, _) => "EXR",
        (FileType::Jpeg, _) => "JPEG",
        (FileType::Png, _) => "PNG",
        (_, Some(Codec::H264)) => "H.264",
        (_, Some(Codec::ProRes422Hq)) => "ProRes 422 HQ",
        (_, Some(Codec::ProRes4444)) => "ProRes 4444",
        _ => "Movie",
    };
    let file = path.rsplit('/').next().unwrap_or(path);
    let movie = enc.codec.is_some();
    let mut cropped = false;
    let dimensions = size.map_or_else(
        || "Checking size".to_owned(),
        |[w, h]| {
            cropped = movie && (w % 2 != 0 || h % 2 != 0);
            if cropped { format!("{} × {} (cropped from {w} × {h})", w & !1, h & !1) } else { format!("{w} × {h}") }
        },
    );
    let [n, d] = comp.settings.fps;
    let rate = if d == 1 { format!("{n}") } else { format!("{n}/{d}") };
    let line = format!("{file} · {format} · {dimensions} · {rate} fps · {}", count(frames));
    ui.add(
        egui::Label::new(RichText::new(line).small().color(if cropped { token::WARN } else { token::MUTED })).wrap(),
    )
    .on_hover_text(path);
    if let Err(e) = protostar_nodes::write::check_lut(comp, node, enc) {
        ui.colored_label(token::WARN, e.to_string());
        return false;
    }
    if protostar_nodes::write::bakes_lut(node)
        && let Some(lut) = &comp.settings.colour.display_lut
    {
        let file = lut.path.rsplit(['/', '\\']).next().unwrap_or(&lut.path);
        ui.colored_label(token::STAGED, format!("Bake LUT · {file} · replaces view")).on_hover_text(&lut.path);
    }
    if movie {
        let alpha = if enc.codec == Some(Codec::ProRes4444) { "alpha supported" } else { "no alpha" };
        if protostar_nodes::write::youtube(node, enc) {
            if !path.to_ascii_lowercase().ends_with(".mp4") {
                ui.colored_label(token::WARN, "YouTube SDR needs an .mp4 destination.");
                return false;
            }
            ui.small(format!("YouTube SDR · Rec.709 default view · H.264 High · {}", sdr_rate(size, [n, d])));
        }
        match protostar_nodes::write::soundtrack(comp, node, comp.settings.frames.first) {
            Ok(Some(s)) => {
                let file = s.path.file_name().unwrap_or_default().to_string_lossy();
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("AAC · 48 kHz · stereo · {alpha} · #{0} {file}", s.stream)).small(),
                    )
                    .truncate(),
                )
                .on_hover_text(s.path.display().to_string());
            }
            Ok(None) => {
                ui.horizontal_wrapped(|ui| {
                    let muted =
                        node.params.get("audio_mute").and_then(|v| v.at(0.0)).and_then(|v| v.as_bool()) == Some(true);
                    let state = if muted { "Audio muted" } else { "No audio" };
                    ui.label(RichText::new(format!("{state} · {alpha}")).small().color(token::MUTED));
                    *audio = ui
                        .link(
                            RichText::new(if muted { "Edit audio" } else { "Add audio" }).small().color(token::STAGED),
                        )
                        .clicked();
                });
            }
            Err(e) => {
                ui.colored_label(token::WARN, e.to_string());
                return false;
            }
        }
    }
    true
}

/// With no file yet, an explicit movie codec can still drive the inspector
/// and Save As. An invalid destination must still surface the encoder error.
pub(crate) fn inspector_encoding(comp: &Comp, node: &Node) -> Option<Encoding> {
    if target(comp, node).is_some() {
        return protostar_commands::render::encoding(comp, node).ok();
    }
    let codec = match node.params.get("codec")?.at(0.)?.as_str()? {
        "h264" => Codec::H264,
        "prores422hq" => Codec::ProRes422Hq,
        "prores4444" => Codec::ProRes4444,
        _ => return None,
    };
    Some(Encoding { file_type: FileType::Movie, codec: Some(codec) })
}

pub(crate) fn sdr_rate(size: Option<[u32; 2]>, fps: [u32; 2]) -> String {
    size.map_or_else(
        || "Bitrate follows output size and frame rate".into(),
        |[w, h]| {
            let rate = protostar_io::movie::sdr_kbps(w & !1, h & !1, fps);
            format!("{} Mb/s", f64::from(rate) / 1000.)
        },
    )
}

/// Presets are inferred from ordinary Write parameters, including on reopened shots.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MoviePreset {
    Review,
    Master,
    YouTube,
}

impl MoviePreset {
    pub(crate) const ALL: [Self; 3] = [Self::Review, Self::Master, Self::YouTube];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Review => "Review & Share",
            Self::Master => "Production Master",
            Self::YouTube => "YouTube SDR",
        }
    }

    pub(crate) fn detail(self) -> &'static str {
        match self {
            Self::Review => "H.264 · MP4",
            Self::Master => "ProRes 422 HQ · MOV",
            Self::YouTube => "H.264 · MP4 · Rec.709",
        }
    }

    pub(crate) fn ext(self) -> &'static str {
        match self {
            Self::Review | Self::YouTube => "mp4",
            Self::Master => "mov",
        }
    }

    fn codec(self) -> &'static str {
        match self {
            Self::Review | Self::YouTube => "h264",
            Self::Master => "prores422hq",
        }
    }

    /// A Write with no destination can still suggest the right Save As filter.
    pub(crate) fn selected(comp: &Comp, node: &Node) -> Option<Self> {
        let enc = inspector_encoding(comp, node)?;
        if enc.codec == Some(Codec::H264)
            && target(comp, node).is_some_and(|p| !p.to_ascii_lowercase().ends_with(".mp4"))
        {
            return None;
        }
        match enc.codec? {
            Codec::H264 if protostar_nodes::write::youtube(node, enc) => {
                (!protostar_nodes::write::bakes_lut(node)).then_some(Self::YouTube)
            }
            Codec::H264 => Some(Self::Review),
            Codec::ProRes422Hq => Some(Self::Master),
            Codec::ProRes4444 => None,
        }
    }

    pub(crate) fn destination(self, path: &str) -> String {
        // Operate on the unexpanded filename so @OUT, versions and directories survive.
        let (dir, name) = path.split_at(path.rfind(['/', '\\']).map_or(0, |i| i + 1));
        let stem = Path::new(name).file_stem().and_then(|s| s.to_str()).unwrap_or(name);
        let stem = protostar_io::sequence::movie_stem(stem);
        let stem = if stem.is_empty() { "output" } else { &stem };
        format!("{dir}{stem}.{}", self.ext())
    }

    pub(crate) fn apply(self, node: &Node, id: Id) -> Ask {
        let set = |param: &str, value: Json| json!({"cmd":"param.set","node":id,"param":param,"value":value});
        let mut requests = vec![
            set("file_type", json!("auto")),
            set("codec", json!(self.codec())),
            // YouTube SDR overrides the artist's display and view.
            set("youtube", json!(self == Self::YouTube)),
        ];
        if self == Self::YouTube && protostar_nodes::write::bakes_lut(node) {
            requests.push(set("bake_lut", json!(false)));
        }
        if let Some(path) = node.params.get("path").and_then(|v| v.at(0.0))
            && let Some(path) = path.as_str().filter(|p| !p.trim().is_empty())
        {
            requests.push(set("path", json!(self.destination(path))));
        }
        Ask::Together { label: format!("{} · {}", node.name, self.label()), requests, at: None }
    }
}

/// Write footer. Returns true when the artist wants to open Audio.
#[allow(clippy::too_many_arguments)]
pub fn buttons(
    ui: &mut Ui,
    comp: &Comp,
    id: Id,
    renders: &Renders,
    size: Option<[u32; 2]>,
    [first, last]: [i64; 2],
    frame: f64,
    asks: &mut Vec<Ask>,
) -> bool {
    let Some(node) = comp.node(id) else { return false };
    let mut audio = false;
    let here = frame.round() as i64;
    let missing = missing(comp, node, first, last);
    let destination = target(comp, node);
    let no_path = destination.is_none();
    let movie = destination.as_deref().is_some_and(is_movie);
    let side_by_side = movie && ui.available_width() >= 560.0;
    let mut draw = |ui: &mut Ui, audio: &mut bool| {
        let valid = destination.as_deref().is_none_or(|p| {
            let width = ui.available_width() - if side_by_side { 164.0 } else { 0.0 };
            ui.allocate_ui_with_layout(egui::vec2(width, 0.), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 1.;
                summary(ui, comp, node, p, first.abs_diff(last) + 1, size, audio)
            })
            .inner
        });
        let ready = valid && !renders.busy(id) && !node.disabled;
        if let Some(why) = missing {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(why).color(token::WARN));
                if no_path {
                    if ui.button("Choose a file…").clicked() {
                        asks.push(Ask::Browse { node: id, param: "path".into() });
                    }
                } else if ui.button("Number the frames").on_hover_text("Puts #### before the extension").clicked() {
                    let path = node.params.get("path").and_then(|v| v.at(0.0));
                    let path = numbered(path.as_ref().and_then(|p| p.as_str()).unwrap_or_default());
                    asks.push(Ask::send(json!({"cmd": "param.set", "node": id, "param": "path", "value": path})));
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            let text = if first == last { format!("Render {first}") } else { format!("Render {first} to {last}") };
            let main = crate::theme::main_button(&text).min_size(egui::vec2(0., 30.));
            let r = ui.add_enabled(ready && missing.is_none(), main);
            let r = r.on_hover_text("Writes the play range. I and O set where it starts and ends.");
            if r.on_disabled_hover_text(why_not(node, renders.busy(id), missing)).clicked() {
                asks.push(Ask::Render { node: id, first, last });
            }
            if first != last && !movie {
                let r = ui.add_enabled(ready && !no_path, egui::Button::new("Render this frame"));
                let r = r.on_hover_text(format!("Writes frame {here} only"));
                if r.on_disabled_hover_text(why_not(node, renders.busy(id), missing)).clicked() {
                    asks.push(Ask::Render { node: id, first: here, last: here });
                }
            }
        });
    };
    if side_by_side {
        ui.horizontal(|ui| draw(ui, &mut audio));
    } else {
        draw(ui, &mut audio);
    }
    audio
}

fn why_not(node: &Node, busy: bool, missing: Option<&'static str>) -> &'static str {
    match missing {
        _ if busy => "It is rendering now.",
        _ if node.disabled => "This Write is off.",
        Some(why) => why,
        None => "",
    }
}

/// Shows a folder in the system's file browser.
///
/// # Errors
/// When it can't be started.
pub fn show_folder(dir: &Path) -> std::io::Result<()> {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let dir = if cfg!(windows) { dir.to_string_lossy().replace('/', "\\").into() } else { dir.to_path_buf() };
    std::process::Command::new(program).arg(dir).spawn().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movie_presets_keep_directories_variables_and_versions() {
        let review = MoviePreset::Review;
        let master = MoviePreset::Master;
        assert_eq!(review.destination("@OUT/final_v001.####.exr"), "@OUT/final_v001.mp4");
        assert_eq!(review.destination("@OUT/@SHOT.%04d.png"), "@OUT/@SHOT.mp4");
        assert_eq!(master.destination("shot_%d_left.jpg"), "shot_left.mov");
        assert_eq!(master.destination("shot.@@@@.exr"), "shot.mov");
        assert_eq!(review.destination("foo.v1/shot_001.MOV"), "foo.v1/shot_001.mp4");
        assert_eq!(master.destination(r"C:\v.2\shot_001.mp4"), r"C:\v.2\shot_001.mov");
        assert_eq!(master.destination("renders/####.png"), "renders/output.mov");
        assert_eq!(review.destination("renders/@SHOT.exr"), "renders/@SHOT.mp4");
        assert_eq!(MoviePreset::YouTube.destination("@OUT/@SHOT.%04d.png"), "@OUT/@SHOT.mp4");
    }

    #[test]
    fn a_path_gets_a_place_for_the_frame_number() {
        assert_eq!(numbered("D:/out/shot_v001.exr"), "D:/out/shot_v001.####.exr");
        assert_eq!(numbered("D:/out.v2/shot"), "D:/out.v2/shot.####.exr");
        assert_eq!(numbered("shot.%04d.png"), "shot.%04d.png");
        assert_eq!(numbered("D:/out/shot.####.exr"), "D:/out/shot.####.exr");
    }

    #[test]
    fn times_read_as_said() {
        let s = |n| spell(Duration::from_secs(n));
        assert_eq!([s(0), s(38), s(60), s(250), s(3900)], ["1 s", "38 s", "1 min", "4 min 10 s", "1 h 5 min"]);
    }
}
