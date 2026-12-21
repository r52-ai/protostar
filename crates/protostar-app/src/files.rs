// SPDX-License-Identifier: MIT OR Apache-2.0
//! The footage picker (ui-design.md, Opening footage; ADR 0052): a folder's
//! sequences, one line each with its picture, frame count and range, so it
//! is plain whether one file or the whole set is being opened. Folders are
//! listed and headers read on threads of their own: either can be slow.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use egui::{Align2, CornerRadius, FontId, Key, Rect, RichText, Sense, Stroke, StrokeKind, TextureId, Ui, Vec2};
use egui::{pos2, vec2};
use protostar_graph::comp::Settings;
use protostar_graph::{Comp, Id, IdKind, Node, ParamValue, Plain};
use protostar_io::image::ImageFile;
use protostar_io::movie;

use crate::app::as_sequence;
use crate::icons::Kind;
use crate::theme::{self, token};

/// What the picked footage is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum For {
    /// A parameter of a node there is.
    Param { node: Id, param: String },
    /// A new Read.
    NewRead,
}

/// A line of the list: a sequence, or one file.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// Its name in the folder, `fight.####.exr` for a sequence.
    pub name: String,
    /// What a Read is given.
    pub path: String,
    /// A sequence's frames, in the files' own numbers.
    pub frames: Option<[i64; 2]>,
    pub count: usize,
    /// The runs of frames that aren't there.
    pub missing: Vec<[i64; 2]>,
    pub bytes: u64,
    /// The file its picture and its facts come from: a sequence's middle.
    pub sample: PathBuf,
    /// Its node in the comp its picture is rendered from.
    pub id: Id,
}

impl Found {
    fn movie(&self) -> bool {
        movie::is_movie(&self.sample)
    }

    /// What a click on Open does, in words.
    #[must_use]
    pub fn open_words(&self) -> String {
        if self.movie() {
            return "Open this movie".into();
        }
        match self.count {
            0 | 1 => "Open 1 frame".into(),
            n => format!("Open all {n} frames"),
        }
    }

    /// How many frames, and which.
    #[must_use]
    pub fn frames_words(&self) -> String {
        match self.frames {
            Some([a, b]) => format!("{} frames · {a} to {b}", self.count),
            // How many is known once it has been looked into.
            None if self.movie() => "Movie".into(),
            None => "1 frame".into(),
        }
    }

    /// The frames that aren't there, the first few runs of them.
    #[must_use]
    pub fn missing_words(&self) -> Option<String> {
        let n: i64 = self.missing.iter().map(|[a, b]| b - a + 1).sum();
        if n == 0 {
            return None;
        }
        let run = |[a, b]: &[i64; 2]| if a == b { a.to_string() } else { format!("{a} to {b}") };
        let mut which: Vec<_> = self.missing.iter().take(3).map(run).collect();
        if self.missing.len() > 3 {
            which.push("more".into());
        }
        Some(format!("{n} missing: {}", which.join(", ")))
    }
}

/// What a folder holds that can be read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listing {
    pub folders: Vec<String>,
    /// Each sequence once, and each file that isn't of one.
    pub sequences: Vec<Found>,
    pub every: Vec<Found>,
    pub error: Option<String>,
}

fn slashes(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// A numbered file: its frame, how many digits that has, and its place in
/// the list.
type Numbered = (i64, usize, usize);

/// Whether the reader knows the kind of file, by its name.
fn readable(name: &str) -> bool {
    let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
    ["exr", "png", "jpg", "jpeg"].iter().chain(&movie::EXTENSIONS).any(|k| ext.eq_ignore_ascii_case(k))
}

impl Listing {
    /// Looks in `dir`.
    #[must_use]
    pub fn of(dir: &Path) -> Self {
        let mut out = Self::default();
        let entries = match std::fs::read_dir(dir) {
            Ok(e) => e,
            Err(e) => {
                out.error = Some(format!("This folder can't be read: {e}"));
                return out;
            }
        };
        let mut files: Vec<(String, u64)> = Vec::new();
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            // A link's own kind says nothing of what it leads to.
            let folder = e.file_type().is_ok_and(|t| t.is_dir() || t.is_symlink() && e.path().is_dir());
            if name.starts_with(['.', '$']) {
                continue;
            }
            if folder {
                out.folders.push(name);
            } else if readable(&name) {
                files.push((name, e.metadata().map_or(0, |m| m.len())));
            }
        }
        out.folders.sort_by_key(|n| n.to_lowercase());
        files.sort_by_key(|(n, _)| n.to_lowercase());

        // Files that differ only in their frame number, the number's digits
        // aside: frame 10000 of `####` has five.
        let mut sets: BTreeMap<(String, String), Vec<Numbered>> = BTreeMap::new();
        let mut ids = (1..).filter_map(|n| Id::new(IdKind::Node, n));
        for (i, (name, bytes)) in files.iter().enumerate() {
            let one = Found {
                name: name.clone(),
                path: slashes(&dir.join(name)),
                frames: None,
                count: 1,
                missing: Vec::new(),
                bytes: *bytes,
                sample: dir.join(name),
                id: ids.next().expect("an id"),
            };
            out.every.push(one);
            let pattern = as_sequence(Path::new(name));
            let frame = (pattern != *name).then(|| {
                let (head, rest) = pattern.split_once('#')?;
                let tail = rest.trim_start_matches('#');
                let digits = name.len() - head.len() - tail.len();
                let frame = name[head.len()..head.len() + digits].parse().ok()?;
                Some(((head.to_owned(), tail.to_owned()), (frame, digits, i)))
            });
            match frame.flatten() {
                Some((key, f)) => sets.entry(key).or_default().push(f),
                None => out.sequences.push(out.every[i].clone()),
            }
        }
        for ((head, tail), mut set) in sets {
            if let [(_, _, i)] = set[..] {
                out.sequences.push(out.every[i].clone());
                continue;
            }
            set.sort_unstable();
            let digits = set.iter().map(|(_, d, _)| *d).min().unwrap_or(4);
            let name = format!("{head}{}{tail}", "#".repeat(digits));
            let missing = set.windows(2).filter(|w| w[1].0 > w[0].0 + 1).map(|w| [w[0].0 + 1, w[1].0 - 1]).collect();
            out.sequences.push(Found {
                path: slashes(&dir.join(&name)),
                name,
                frames: Some([set[0].0, set[set.len() - 1].0]),
                count: set.len(),
                missing,
                bytes: set.iter().map(|(_, _, i)| files[*i].1).sum(),
                sample: out.every[set[set.len() / 2].2].sample.clone(),
                id: ids.next().expect("an id"),
            });
        }
        out.sequences.sort_by_key(|f| f.name.to_lowercase());
        out
    }

    /// A comp with a Read of each line's sample, to picture them from.
    #[must_use]
    fn comp(&self, settings: &Settings) -> Comp {
        let mut comp = Comp::new();
        comp.settings = settings.clone();
        let ty: protostar_graph::TypeRef = "protostar.read@1".parse().expect("a node type");
        for f in self.sequences.iter().chain(&self.every) {
            let mut n = Node::new(&f.name, ty.clone());
            n.params.insert("path".into(), ParamValue::Const(Plain::Str(slashes(&f.sample))));
            comp.graph.nodes.insert(f.id, n);
        }
        comp
    }
}

/// What a file's header says, a line each.
fn facts(path: &Path) -> Vec<String> {
    let parts = match ImageFile::open(path).and_then(|f| f.parts().map(|p| (f, p))) {
        Ok((ImageFile::Movie(m), _)) => {
            let i = &m.movie.info;
            let rate = f64::from(i.fps[0]) / f64::from(i.fps[1].max(1));
            let mut out = vec![
                format!("{} × {}", i.width, i.height),
                format!("{} frames, {:.1} s", i.frames, i.frames as f64 / rate),
                format!("{}/{} fps · {}", i.fps[0], i.fps[1], crate::fields::show_number(rate, 3)),
                i.codec.to_uppercase(),
            ];
            out.push(if i.alpha { "With alpha".into() } else { "No alpha".into() });
            out.push(i.space.into());
            out.push(match movie::tracks(path) {
                Ok(t) if t.is_empty() => "No audio".to_owned(),
                Ok(t) => format!("{} audio track{} · {} Hz", t.len(), if t.len() == 1 { "" } else { "s" }, t[0].rate),
                Err(_) => "Audio unknown".to_owned(),
            });
            return out;
        }
        Ok((f, p)) => (f.kind(), p),
        Err(e) => return vec![e.to_string()],
    };
    let (kind, parts) = parts;
    let Some(first) = parts.first() else { return Vec::new() };
    let w = first.display_window;
    let mut out = vec![format!("{} × {}", w.x_max - w.x_min + 1, w.y_max - w.y_min + 1)];
    let mut channels = 0;
    let mut layers = std::collections::BTreeSet::new();
    for p in &parts {
        for c in &p.channels {
            channels += 1;
            let of = c.name.rsplit_once('.').map_or("", |(l, _)| l);
            layers.insert(format!("{}{of}", if parts.len() > 1 { p.name.as_deref().unwrap_or("") } else { "" }));
        }
    }
    let count = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
    out.push(format!("{}, {}", count(layers.len(), "layer"), count(channels, "channel")));
    out.push(if kind == "exr" { format!("EXR, {}", first.compression) } else { kind.to_uppercase() });
    out
}

fn size_words(bytes: u64) -> String {
    let mut v = bytes as f64;
    for unit in ["bytes", "KB", "MB", "GB"] {
        if v < 1000.0 {
            return if unit == "bytes" { format!("{v} bytes") } else { format!("{v:.1} {unit}") };
        }
        v /= 1000.0;
    }
    format!("{v:.1} TB")
}

/// Runs `work` on a thread, and repaints when it is done.
fn away<T: Send + 'static>(ctx: &egui::Context, work: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        if tx.send(work()).is_ok() {
            ctx.request_repaint();
        }
    });
    rx
}

/// What the picker's window came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    Open,
    Cancel,
    /// This path was picked.
    Take(String),
}

pub struct Picker {
    pub what: For,
    pub dir: PathBuf,
    /// The folder as it is being typed.
    typed: String,
    /// Show every file, not each sequence once.
    pub every: bool,
    /// What the folder holds, once listed, and the comp its pictures are of.
    pub listing: Option<(Listing, Arc<Comp>)>,
    reading: Option<Receiver<Listing>>,
    /// The line picked, by its path.
    pub picked: Option<String>,
    /// Bring the picked line into view.
    reveal: bool,
    facts: HashMap<PathBuf, Vec<String>>,
    asked: Option<(PathBuf, Receiver<Vec<String>>)>,
    drives: Vec<PathBuf>,
    looking: Option<Receiver<Vec<PathBuf>>>,
    /// The comp's own folder, offered beside the drives.
    comp_dir: Option<PathBuf>,
    settings: Settings,
    /// Tells one folder's pictures from another's.
    pub serial: u64,
    /// The lines on screen, to picture, the picked one first.
    pub wanted: Vec<Id>,
}

impl std::fmt::Debug for Picker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Picker").field("dir", &self.dir).field("picked", &self.picked).finish_non_exhaustive()
    }
}

const ROW: f32 = 56.0;
const FOLDER: f32 = 30.0;

impl Picker {
    /// Opens on `dir`, with `picked` picked if it is there.
    #[must_use]
    pub fn new(
        ctx: &egui::Context,
        what: For,
        dir: PathBuf,
        picked: Option<String>,
        comp_dir: Option<PathBuf>,
        settings: Settings,
    ) -> Self {
        // A drive letter that is a network's can take its time to answer.
        let drives = away(ctx, || {
            if !cfg!(windows) {
                return vec![PathBuf::from("/")];
            }
            (b'A'..=b'Z').map(|d| PathBuf::from(format!("{}:/", d as char))).filter(|d| d.is_dir()).collect()
        });
        let mut p = Self {
            what,
            dir: PathBuf::new(),
            typed: String::new(),
            every: false,
            listing: None,
            reading: None,
            picked,
            reveal: true,
            facts: HashMap::new(),
            asked: None,
            drives: Vec::new(),
            looking: Some(drives),
            comp_dir,
            settings,
            serial: 0,
            wanted: Vec::new(),
        };
        p.go(ctx, dir);
        p
    }

    /// Shows another folder.
    pub fn go(&mut self, ctx: &egui::Context, dir: PathBuf) {
        self.typed = slashes(&dir);
        self.dir.clone_from(&dir);
        self.listing = None;
        self.serial += 1;
        self.wanted.clear();
        self.reading = Some(away(ctx, move || Listing::of(&dir)));
    }

    fn lines(&self) -> &[Found] {
        self.listing.as_ref().map_or(&[], |(l, _)| if self.every { &l.every } else { &l.sequences })
    }

    /// The line picked.
    #[must_use]
    pub fn found(&self) -> Option<&Found> {
        let p = self.picked.as_ref()?;
        self.lines().iter().find(|f| f.path == *p)
    }

    /// Takes in what the threads found.
    fn arrivals(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.reading {
            match rx.try_recv() {
                Ok(l) => {
                    let comp = Arc::new(l.comp(&self.settings));
                    self.listing = Some((l, comp));
                    self.reading = None;
                    self.reveal = true;
                    self.pick_something();
                }
                Err(TryRecvError::Disconnected) => self.reading = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(d) = self.looking.as_ref().and_then(|rx| rx.try_recv().ok()) {
            (self.drives, self.looking) = (d, None);
        }
        if let Some((path, rx)) = &self.asked {
            match rx.try_recv() {
                Ok(f) => {
                    self.facts.insert(path.clone(), f);
                    self.asked = None;
                }
                Err(TryRecvError::Disconnected) => self.asked = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if self.asked.is_none()
            && let Some(s) = self.found().map(|f| f.sample.clone())
            && !self.facts.contains_key(&s)
        {
            let of = s.clone();
            self.asked = Some((s, away(ctx, move || facts(&of))));
        }
    }

    /// Keeps the pick when its line is there, or else its sequence's line
    /// or the first.
    fn pick_something(&mut self) {
        if self.found().is_some() {
            return;
        }
        let whole = self.picked.as_ref().map(|p| as_sequence(Path::new(p)));
        let lines = self.lines();
        let next = lines.iter().find(|f| Some(&f.path) == whole.as_ref()).or(lines.first());
        self.picked = next.map(|f| f.path.clone());
    }

    /// Draws the picker over the app.
    pub fn ui(&mut self, ctx: &egui::Context, pictures: &BTreeMap<Id, TextureId>) -> Out {
        self.arrivals(ctx);
        let mut out = Out::Open;
        let screen = ctx.content_rect().size();
        let size = vec2((screen.x - 80.0).min(1040.0), (screen.y - 80.0).min(660.0));
        let frame = egui::Frame::window(&ctx.global_style()).inner_margin(20);
        let shown = egui::Modal::new(egui::Id::unique("footage picker")).frame(frame).show(ctx, |ui| {
            ui.set_min_size(size);
            ui.set_max_size(size);
            let all = ui.max_rect();
            self.head(ui, &mut out);
            let top = ui.cursor().min.y + 12.0;
            let body = Rect::from_min_max(pos2(all.min.x, top), pos2(all.max.x, all.max.y - 44.0));
            let side = body.with_max_x(body.min.x + 150.0);
            let facts = body.with_min_x(body.max.x - 280.0);
            let list = Rect::from_min_max(pos2(side.max.x + 12.0, body.min.y), pos2(facts.min.x - 16.0, body.max.y));
            let child =
                |ui: &mut Ui, r: Rect, salt: &str| ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt(salt));
            let to = self.places(&mut child(ui, side, "places"));
            let inner = self.list(&mut child(ui, list, "list"), pictures, &mut out);
            self.preview(&mut child(ui, facts, "facts"), pictures);
            if let Some(d) = to.or(inner) {
                self.go(ctx, d);
            }
            let foot = Rect::from_min_max(pos2(all.min.x, all.max.y - 34.0), all.max);
            let layout = egui::Layout::right_to_left(egui::Align::Center);
            let mut foot = ui.new_child(egui::UiBuilder::new().max_rect(foot).layout(layout));
            let found = self.found().map(|f| (f.open_words(), f.path.clone()));
            let words = found.as_ref().map_or("Open", |(w, _)| w.as_str());
            let open = theme::main_button(words).min_size(vec2(0.0, 32.0));
            if foot.add_enabled(found.is_some(), open).clicked()
                && let Some((_, p)) = found
            {
                out = Out::Take(p);
            }
            if foot.add(egui::Button::new("Cancel").min_size(vec2(0.0, 32.0))).clicked() {
                out = Out::Cancel;
            }
        });
        if out == Out::Open {
            self.keys(ctx, &mut out);
            if shown.should_close() {
                out = Out::Cancel;
            }
        }
        out
    }

    /// The title, the folder's path and the switch.
    fn head(&mut self, ui: &mut Ui, out: &mut Out) {
        let ctx = ui.ctx().clone();
        ui.heading(if self.what == For::NewRead { "Open footage" } else { "Choose footage" });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let up = self.dir.parent().map(Path::to_path_buf);
            let r = ui.add_enabled(up.is_some(), egui::Button::new("Up")).on_hover_text("The folder this one is in");
            if r.clicked()
                && let Some(d) = up
            {
                self.go(&ctx, d);
            }
            let edit = egui::TextEdit::singleline(&mut self.typed).align(egui::Align2::LEFT_CENTER);
            let r = ui.add(edit.desired_width(ui.available_width() - 190.0)).accessible_name("Folder");
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                let p = PathBuf::from(self.typed.trim().trim_matches('"'));
                if p.is_dir() || p.parent().is_none() {
                    self.go(&ctx, p);
                } else if p.is_file() || p.to_string_lossy().contains(['#', '%']) {
                    // A file's own path, pasted, is that file.
                    *out = Out::Take(slashes(&p));
                } else {
                    self.go(&ctx, p);
                }
            }
            ui.spacing_mut().item_spacing.x = 2.0;
            for (every, text, hint) in [
                (false, "Sequences", "Each sequence once, however many frames it has"),
                (true, "Every file", "Each file by itself, to open one frame of a sequence"),
            ] {
                if ui.selectable_label(self.every == every, text).on_hover_text(hint).clicked() {
                    self.every = every;
                    self.reveal = true;
                    self.pick_something();
                }
            }
        });
    }

    /// The places to start from; returns one clicked.
    fn places(&self, ui: &mut Ui) -> Option<PathBuf> {
        let mut to = None;
        let mut place = |ui: &mut Ui, name: &str, dir: &Path| {
            let b = egui::Button::selectable(self.dir == dir, name).min_size(vec2(146.0, 28.0));
            if ui.add(b).on_hover_text(slashes(dir)).clicked() {
                to = Some(dir.to_path_buf());
            }
        };
        ui.label(RichText::new("Places").small().color(token::MUTED));
        if let Some(d) = &self.comp_dir {
            place(ui, "Beside the comp", d);
        }
        if let Some(h) = std::env::home_dir() {
            place(ui, "Home", &h);
        }
        for d in &self.drives {
            place(ui, &slashes(d), d);
        }
        to
    }

    /// The folder's folders and footage; returns a folder clicked into.
    fn list(&mut self, ui: &mut Ui, pictures: &BTreeMap<Id, TextureId>, out: &mut Out) -> Option<PathBuf> {
        let mut to = None;
        let mut picked = None;
        let mut wanted = Vec::new();
        let r = ui.max_rect();
        ui.painter().rect_filled(r, 8.0, token::FIELD);
        let reveal = std::mem::take(&mut self.reveal);
        let Some((listing, _)) = &self.listing else {
            self.reveal = reveal;
            let font = FontId::proportional(theme::UI_SIZE);
            ui.painter().text(r.center(), Align2::CENTER_CENTER, "Looking…", font, token::MUTED);
            return None;
        };
        let lines = self.lines();
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink(6.0)));
        egui::ScrollArea::vertical().id_salt(self.serial).auto_shrink(false).show(&mut inside, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            if let Some(e) = &listing.error {
                ui.label(RichText::new(e).color(token::WARN));
            } else if listing.folders.is_empty() && lines.is_empty() {
                ui.label(RichText::new("No EXR, PNG or JPEG files here.").color(token::MUTED));
            }
            for name in &listing.folders {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), FOLDER), Sense::click());
                if !ui.is_rect_visible(r) {
                    continue;
                }
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Folder {name}")));
                let p = ui.painter_at(r);
                if resp.hovered() {
                    p.rect_filled(r, 6.0, token::SURFACE_1);
                }
                let i = Rect::from_center_size(r.left_center() + vec2(22.0, 1.0), vec2(16.0, 11.0));
                p.rect_filled(i, 2.0, token::MUTED);
                p.rect_filled(Rect::from_min_size(i.min - vec2(0.0, 2.5), vec2(7.0, 5.0)), 1.5, token::MUTED);
                let font = FontId::proportional(theme::UI_SIZE);
                p.text(r.left_center() + vec2(40.0, 0.0), Align2::LEFT_CENTER, name, font, token::TEXT);
                if resp.clicked() {
                    to = Some(self.dir.join(name));
                }
            }
            for f in lines {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                let on = self.picked.as_ref() == Some(&f.path);
                if on && reveal {
                    ui.scroll_to_rect(r, None);
                }
                if !ui.is_rect_visible(r) {
                    continue;
                }
                if on {
                    wanted.insert(0, f.id)
                } else {
                    wanted.push(f.id)
                }
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &f.name));
                let p = ui.painter_at(r);
                if on || resp.hovered() {
                    p.rect_filled(r, 6.0, if on { token::PICKED } else { token::SURFACE_1 });
                }
                let pic = Rect::from_min_size(r.min + vec2(6.0, 5.0), vec2(82.0, 46.0));
                picture(ui, pic, pictures.get(&f.id), 5);
                let x = pic.max.x + 12.0;
                let font = FontId::new(theme::UI_SIZE, theme::semibold());
                p.text(pos2(x, r.min.y + 18.0), Align2::LEFT_CENTER, &f.name, font, token::TEXT);
                let small = FontId::proportional(12.0);
                let ink = if on { token::TEXT } else { token::MUTED };
                let y = r.min.y + 38.0;
                let end = p.text(pos2(x, y), Align2::LEFT_CENTER, f.frames_words(), small.clone(), ink).max.x;
                if let Some(m) = f.missing_words() {
                    p.text(pos2(end + 12.0, y), Align2::LEFT_CENTER, m, small, token::WARN);
                }
                if resp.clicked() {
                    picked = Some(f.path.clone());
                }
                if resp.double_clicked() {
                    *out = Out::Take(f.path.clone());
                }
            }
        });
        self.wanted = wanted;
        if picked.is_some() {
            self.picked = picked;
        }
        to
    }

    /// The picked line: its picture, larger, and what it is.
    fn preview(&self, ui: &mut Ui, pictures: &BTreeMap<Id, TextureId>) {
        let Some(f) = self.found() else {
            ui.label(RichText::new("Pick a sequence to see what is in it.").color(token::MUTED));
            return;
        };
        let w = ui.available_width();
        let (r, _) = ui.allocate_exact_size(vec2(w, w * 9.0 / 16.0), Sense::hover());
        picture(ui, r, pictures.get(&f.id), 8);
        ui.add_space(8.0);
        ui.add(egui::Label::new(RichText::new(&f.name).family(theme::semibold())).wrap());
        ui.label(f.frames_words());
        if let Some(m) = f.missing_words() {
            ui.label(RichText::new(m).color(token::WARN));
        }
        ui.add_space(4.0);
        match self.facts.get(&f.sample) {
            Some(facts) => {
                for l in facts {
                    ui.label(RichText::new(l).color(token::MUTED));
                }
            }
            None => {
                ui.label(RichText::new("Reading its header…").color(token::MUTED));
            }
        }
        ui.label(RichText::new(size_words(f.bytes)).color(token::MUTED));
    }

    /// The arrows pick, Enter opens.
    fn keys(&mut self, ctx: &egui::Context, out: &mut Out) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let (up, down, enter) =
            ctx.input(|i| (i.key_pressed(Key::ArrowUp), i.key_pressed(Key::ArrowDown), i.key_pressed(Key::Enter)));
        let lines = self.lines();
        let at = lines.iter().position(|f| Some(&f.path) == self.picked.as_ref());
        if (up || down) && !lines.is_empty() {
            let next = at.map_or(0, |i| if up { i.saturating_sub(1) } else { (i + 1).min(lines.len() - 1) });
            self.picked = Some(lines[next].path.clone());
            self.reveal = true;
        } else if enter && let Some(f) = self.found() {
            *out = Out::Take(f.path.clone());
        }
    }
}

/// A line's picture, or the icon of a Read until there is one.
fn picture(ui: &Ui, r: Rect, t: Option<&TextureId>, round: u8) {
    let p = ui.painter();
    let corner = CornerRadius::same(round);
    match t {
        Some(t) => {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            p.rect_filled(r, corner, token::BG);
            p.add(egui::epaint::RectShape::filled(r, corner, egui::Color32::WHITE).with_texture(*t, uv));
        }
        None => {
            p.rect_filled(r, corner, token::SURFACE_1);
            let icon = Rect::from_center_size(r.center(), Vec2::splat(18.0));
            Kind::of("protostar.read", "").draw(p, icon, token::MUTED.gamma_multiply(0.5));
        }
    }
    p.rect_stroke(r, corner, Stroke::new(1.0, token::LINE), StrokeKind::Inside);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_lists_each_sequence_once() {
        let dir = std::env::temp_dir().join(format!("protostar-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("plates")).unwrap();
        let mut names: Vec<String> = (998..=1004).map(|f| format!("fight.{f}.exr")).collect();
        names.extend([1007, 1008, 1010].map(|f| format!("fight.{f}.exr")));
        names.extend(["still_v002.png", "one.1001.exr", "notes.txt"].map(String::from));
        for n in &names {
            std::fs::write(dir.join(n), b"12345").unwrap();
        }
        let l = Listing::of(&dir);
        assert_eq!(l.folders, ["plates"]);
        assert_eq!(l.every.len(), 12, "every picture, and no notes");
        let names: Vec<_> = l.sequences.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["fight.###.exr", "one.1001.exr", "still_v002.png"]);
        let f = &l.sequences[0];
        assert_eq!((f.frames, f.count, f.bytes), (Some([998, 1010]), 10, 50));
        assert_eq!(f.open_words(), "Open all 10 frames");
        assert_eq!(f.missing_words().unwrap(), "3 missing: 1005 to 1006, 1009");
        assert_eq!(l.sequences[1].open_words(), "Open 1 frame");
        assert!(!l.sequences.iter().any(|f| f.movie()));
        assert!(l.sequences[1].path.ends_with("/one.1001.exr"), "one frame alone is itself");
        assert!(Listing::of(&dir.join("gone")).error.is_some());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
