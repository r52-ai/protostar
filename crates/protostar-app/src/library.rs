// SPDX-License-Identifier: MIT OR Apache-2.0
//! The lesson library (ui-design.md, Learn; lesson-library.md; the study is
//! `design/ux/2026-12-19-lesson-library.html`): the built-in lessons, the
//! ones installed from files and the ones being made, over the whole
//! window. The comp stays open beneath it, as it was. Everything it changes
//! is a `lesson.*` request.

use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use egui::text::LayoutJob;
use egui::{Align, Align2, Color32, Key, Layout, Painter, Rect, RichText, Sense, Shape, Stroke, Ui, pos2, vec2};
use protostar_commands::lessons::LESSONS;
use protostar_commands::library::draft::{TEMPLATES, may_remix};
use protostar_commands::library::package::CATEGORIES;
use protostar_commands::library::{Catalogue, Edition, Package};
use serde_json::{Value as Json, json};

use crate::app::{App, PathFor, Toast};
use crate::learn::{Span, spans};
use crate::theme::{self, token};

/// What the library shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shelf {
    #[default]
    All,
    BuiltIn,
    Installed,
    Drafts,
}

impl Shelf {
    pub const ALL: [Self; 4] = [Self::All, Self::BuiltIn, Self::Installed, Self::Drafts];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All lessons",
            Self::BuiltIn => "Built-in",
            Self::Installed => "Installed",
            Self::Drafts => "Drafts",
        }
    }

    fn has(self, c: &Card) -> bool {
        match self {
            Self::All => c.kind != Kind::Draft,
            Self::BuiltIn => matches!(c.kind, Kind::BuiltIn(_)),
            Self::Installed => matches!(c.kind, Kind::Installed | Kind::Broken),
            Self::Drafts => c.kind == Kind::Draft,
        }
    }

    fn empty(self) -> &'static str {
        match self {
            Self::Drafts => "Create a lesson to start your first draft.",
            _ => "Import a .pslesson file to put it here.",
        }
    }

    /// Its mark, on a 16 point square.
    fn draw(self, p: &Painter, r: Rect, ink: Color32) {
        let s = Stroke::new(1.4, ink);
        let at = |x: f32, y: f32| r.min + vec2(x, y) * (r.width() / 16.0);
        match self {
            Self::All => {
                for (x, y) in [(1.5, 1.5), (9.0, 1.5), (1.5, 9.0), (9.0, 9.0)] {
                    p.rect_stroke(Rect::from_min_max(at(x, y), at(x + 5.5, y + 5.5)), 1.0, s, egui::StrokeKind::Middle);
                }
            }
            Self::BuiltIn => {
                for x in [1.0, 8.0] {
                    let page = [at(x, 3.0), at(x + 7.0, 3.0), at(x + 7.0, 13.5), at(x, 13.5)];
                    p.add(Shape::closed_line(page.to_vec(), s));
                }
            }
            Self::Installed => {
                p.line_segment([at(8.0, 1.5), at(8.0, 10.0)], s);
                p.add(Shape::line(vec![at(4.5, 6.5), at(8.0, 10.0), at(11.5, 6.5)], s));
                p.add(Shape::line(vec![at(2.0, 10.0), at(2.0, 14.0), at(14.0, 14.0), at(14.0, 10.0)], s));
            }
            Self::Drafts => {
                let pen = [at(2.0, 14.0), at(3.0, 10.5), at(11.5, 2.0), at(14.0, 4.5), at(5.5, 13.0)];
                p.add(Shape::closed_line(pen.to_vec(), s));
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// With its place in the track.
    BuiltIn(usize),
    Installed,
    Draft,
    /// Installed, and its file is gone or has changed.
    Broken,
}

/// How far the learner is with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Done {
    No,
    Started,
    Yes,
    /// An edition before this one.
    Before(String),
}

/// A lesson in the library.
#[derive(Clone, Debug)]
pub struct Card {
    pub id: String,
    pub kind: Kind,
    pub title: String,
    pub author: String,
    pub summary: String,
    pub task: String,
    pub minutes: u32,
    pub category: String,
    pub level: String,
    pub version: String,
    pub license: String,
    pub credits: String,
    /// The titles of the lessons to do first.
    pub after: Vec<String>,
    /// None for a draft that isn't a lesson yet.
    pub edition: Option<Edition>,
    pub done: Done,
    /// The pictures of its start and of its answer.
    start: Option<String>,
    result: Option<String>,
    /// The kept editions that don't open now.
    pub others: Vec<String>,
    /// Where it came from; what is wrong with it.
    from: String,
    /// It was made on this machine.
    pub own: bool,
    /// What a draft still lacks, and its revision.
    lacks: usize,
    revision: u64,
    /// All that search looks in, in small letters.
    text: String,
}

impl Card {
    /// Tells a draft from the lesson installed of it.
    #[must_use]
    pub fn key(&self) -> String {
        if self.kind == Kind::Draft { format!("draft {}", self.id) } else { self.id.clone() }
    }

    fn heading(&self) -> &str {
        if self.title.trim().is_empty() { "Untitled draft" } else { &self.title }
    }

    fn indexed(mut self, tags: &[String]) -> Self {
        let all = [&self.title, &self.author, &self.summary, &self.category, &self.level, &self.task];
        self.text = all.into_iter().chain(tags).map(|s| s.to_lowercase()).collect::<Vec<_>>().join("\n");
        self
    }
}

/// A lesson file being looked at before it is installed.
#[derive(Debug)]
pub struct Review {
    pub path: String,
    stop: protostar_engine::Stop,
    waiting: Option<Receiver<Json>>,
    /// What `lesson.validate` said.
    pub found: Option<Result<Json, Json>>,
    package: Option<Arc<Package>>,
    start: bool,
    /// Why the install was refused.
    trouble: Option<String>,
}

impl Drop for Review {
    fn drop(&mut self) {
        self.stop.stop();
    }
}

/// What is asked over the library.
#[derive(Debug)]
pub enum Dialog {
    Review(Box<Review>),
    /// Where a new lesson begins.
    Create {
        troubles: Vec<Json>,
    },
    Remove {
        id: String,
        title: String,
        version: String,
        draft: Option<u64>,
    },
    /// What went wrong, with every reason.
    Refused {
        title: String,
        troubles: Vec<Json>,
    },
    Exported {
        path: String,
        title: String,
    },
}

#[derive(Debug, Default)]
pub struct Library {
    pub on: bool,
    pub shelf: Shelf,
    pub query: String,
    category: Option<&'static str>,
    /// Only those not yet done.
    to_do: bool,
    /// The card picked, by its key.
    pub picked: Option<String>,
    /// The detail shows the start, not the result.
    start: bool,
    pub cards: Vec<Card>,
    seen: Option<Arc<Catalogue>>,
    /// The cards are to be made again.
    pub stale: bool,
    pub dialog: Option<Dialog>,
    templates: Vec<(&'static str, Edition)>,
    /// Bring the picked card into view.
    find: bool,
    search: bool,
}

/// What a click asks for.
enum Do {
    Open(String),
    Edit(String),
    Duplicate(String),
    Remix(String),
    NextEdition(String),
    ExportCopy(String),
    Ask(Dialog),
    Forget(String),
    Use { id: String, version: String, replaces: String },
    Import,
    Create(Json),
    Refresh,
    Close,
}

fn said(v: &Json) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

/// `beginner` as `Beginner`, `type-and-graphics` as `Type and graphics`.
#[must_use]
pub fn title_case(s: &str) -> String {
    let s = s.replace('-', " ");
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// Text with a node's names and strong words as the guide writes them.
fn rich(ui: &mut Ui, text: &str, colour: Color32) {
    let mut job = LayoutJob::default();
    job.wrap.max_width = ui.available_width();
    for s in spans(text) {
        let (t, font, ink, back) = match &s {
            Span::Text(t) => (t.clone(), theme::body(), colour, Color32::TRANSPARENT),
            Span::Strong(t) => (t.clone(), theme::bold(theme::UI_SIZE), colour, Color32::TRANSPARENT),
            Span::Code(t) => (t.clone(), theme::mono(), token::ACCENT, token::FIELD),
        };
        let format = egui::TextFormat { font_id: font, color: ink, background: back, ..Default::default() };
        job.append(&t, 0.0, format);
    }
    ui.add(egui::Label::new(job).wrap());
}

pub(crate) fn kicker(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text.to_uppercase()).font(theme::mono()).color(token::ACCENT));
}

pub(crate) fn quiet(ui: &mut Ui, text: impl Into<String>) {
    ui.add(egui::Label::new(RichText::new(text.into()).color(token::MUTED)).wrap());
}

/// Says something in a box with a coloured edge.
pub(crate) fn notice(ui: &mut Ui, text: &str, edge: Color32) {
    let r = egui::Frame::new()
        .fill(token::FIELD)
        .corner_radius(4)
        .inner_margin(egui::Margin { left: 14, right: 10, top: 8, bottom: 8 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(text).wrap());
        })
        .response
        .rect;
    ui.painter().rect_filled(r.with_max_x(r.min.x + 3.0), 1.5, edge);
}

/// Every reason, each with what to do about it.
pub(crate) fn reasons(ui: &mut Ui, troubles: &[Json]) {
    for t in troubles {
        ui.horizontal_top(|ui| {
            ui.label(RichText::new("•").color(token::WARN));
            ui.vertical(|ui| {
                ui.add(egui::Label::new(said(&t["message"])).wrap());
                if let Some(h) = t["hint"].as_str() {
                    quiet(ui, h);
                }
                if let Some(at) = t["at"].as_str().filter(|a| !a.is_empty()) {
                    ui.label(RichText::new(at).font(egui::FontId::monospace(11.0)).color(token::MUTED));
                }
            });
        });
        ui.add_space(2.0);
    }
}

/// Start and Result, as two halves of one switch.
fn two_ways(ui: &mut Ui, start: &mut bool) {
    ui.vertical_centered(|ui| {
        let back = egui::Frame::new().fill(token::FIELD).corner_radius(6).inner_margin(3);
        ui.allocate_ui_with_layout(vec2(150.0, 30.0), Layout::left_to_right(Align::Center), |ui| {
            back.show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (on, label) in [(true, "Start"), (false, "Result")] {
                    let b = egui::Button::selectable(*start == on, label).min_size(vec2(66.0, 22.0));
                    if ui.add(b).clicked() {
                        *start = on;
                    }
                }
            });
        });
    });
}

fn paint_picture(p: &Painter, rect: Rect, tex: Option<&egui::TextureHandle>, radius: u8) {
    p.rect_filled(rect, radius, token::BG);
    if let Some(t) = tex {
        // Fills the frame, cut at its longer side.
        let (w, h) = (t.resolution_vec2().x, t.resolution_vec2().y);
        let want = rect.width() / rect.height();
        let uv = if w / h > want { vec2(want * h / w, 1.0) } else { vec2(1.0, w / h / want) };
        let uv = Rect::from_center_size(pos2(0.5, 0.5), uv);
        let shape = egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(t.id(), uv);
        p.add(shape);
    }
}

impl App {
    /// Opens the library, at a lesson if one is named.
    pub fn open_library(&mut self, at: Option<String>) {
        if self.studio.is_some() {
            return;
        }
        let l = &mut self.library;
        (l.on, l.stale, l.find) = (true, true, true);
        if let Some(at) = at {
            (l.shelf, l.picked) = (Shelf::All, Some(at));
            (l.category, l.to_do) = (None, false);
            l.query.clear();
        }
    }

    /// Makes the cards again when the library has changed, here or from
    /// another ProtoStar.
    pub(crate) fn refresh_library(&mut self) {
        let library = self.session.lesson_library();
        let all = library.catalogue();
        let same = self.library.seen.as_ref().is_some_and(|s| Arc::ptr_eq(s, &all));
        if same && !self.library.stale {
            return;
        }
        let kept = library.progress();
        let drafts = library.drafts();
        let done = |e: &Edition| match kept.of(e.id(), e.key()) {
            Some(r) if r.done => Done::Yes,
            here => match (kept.done_before(e.id(), e.key()), here) {
                (Some(r), _) => Done::Before(r.version.clone()),
                (None, Some(_)) => Done::Started,
                (None, None) => Done::No,
            },
        };
        let title_of = |id: &String| -> String {
            let built_in = LESSONS.iter().find(|l| l.id == id).and_then(|l| l.plan().ok()).map(|p| p.comp.label);
            let sent = all.find(id).map(|i| i.package.title().to_owned());
            built_in.or(sent).unwrap_or_else(|| id.clone())
        };
        let of_package = |p: &Arc<Package>, kind: Kind| {
            let pick = |solved: bool| p.pictures.iter().find(|x| x.solved == solved).map(|x| x.file.clone());
            Card {
                id: p.id.clone(),
                kind,
                title: p.title().to_owned(),
                author: p.author.clone(),
                summary: p.plan.comp.summary.clone(),
                task: p.plan.task.clone(),
                minutes: p.plan.minutes,
                category: p.about.category.clone().unwrap_or_default(),
                level: p.about.difficulty.clone().unwrap_or_default(),
                version: p.version.to_string(),
                license: p.license.clone(),
                credits: p.credits.clone(),
                after: p.plan.after.iter().map(&title_of).collect(),
                start: pick(false),
                result: pick(true).or_else(|| p.about.preview.clone()),
                edition: Some(Edition::Installed(Arc::clone(p))),
                done: Done::No,
                others: Vec::new(),
                from: String::new(),
                own: false,
                lacks: 0,
                revision: 0,
                text: String::new(),
            }
        };
        let mut cards = Vec::new();
        for (i, l) in LESSONS.iter().enumerate() {
            let Ok(p) = l.plan() else { continue };
            let pick = |solved: bool| {
                let is = |x: &&Json| (x["solved"] == json!(true)) == solved;
                let found = if solved { p.pictures.iter().rfind(is) } else { p.pictures.iter().find(is) };
                found.map(|x| said(&x["file"]))
            };
            let e = Edition::BuiltIn(l);
            let card = Card {
                id: l.id.to_owned(),
                kind: Kind::BuiltIn(i + 1),
                author: "ProtoStar".into(),
                minutes: p.minutes,
                category: "fundamentals".into(),
                level: String::new(),
                version: String::new(),
                license: "CC-BY-4.0".into(),
                credits: String::new(),
                after: p.after.iter().map(&title_of).collect(),
                start: pick(false),
                result: pick(true),
                done: done(&e),
                edition: Some(e),
                title: p.comp.label,
                summary: p.comp.summary,
                task: p.task,
                others: Vec::new(),
                from: "Comes with ProtoStar".into(),
                own: false,
                lacks: 0,
                revision: 0,
                text: String::new(),
            };
            cards.push(card.indexed(&[]));
        }
        for i in &all.installed {
            let mut c = of_package(&i.package, Kind::Installed);
            c.done = c.edition.as_ref().map_or(Done::No, &done);
            let now = i.package.version.to_string();
            c.others = i.editions.iter().map(|e| e.version.clone()).filter(|v| *v != now).collect();
            let origin = i.held().map(|h| h.origin.clone()).unwrap_or_default();
            c.own = origin.kind == "own";
            c.from = match (&origin.publisher, c.own) {
                (Some(p), _) => format!("Published by {p}"),
                (None, true) => "Made on this computer".into(),
                (None, false) if origin.name.is_empty() => "From a file, author unverified".into(),
                (None, false) => format!("From {}, author unverified", origin.name),
            };
            cards.push(c.indexed(&i.package.about.tags));
        }
        for b in &all.broken {
            let mut c = Card {
                id: b.id.clone(),
                kind: Kind::Broken,
                title: "A lesson that can’t be opened".into(),
                version: b.version.clone(),
                from: b.why.clone(),
                author: String::new(),
                summary: "Import its file again to repair it, or remove it.".into(),
                task: String::new(),
                minutes: 0,
                category: String::new(),
                level: String::new(),
                license: String::new(),
                credits: String::new(),
                after: Vec::new(),
                edition: None,
                done: Done::No,
                start: None,
                result: None,
                others: Vec::new(),
                own: false,
                lacks: 0,
                revision: 0,
                text: String::new(),
            };
            c.text = format!("{} {}", b.id, c.title.to_lowercase());
            cards.push(c);
        }
        for k in drafts {
            let d = &k.draft;
            let made = d.package().ok().map(Arc::new);
            let mut c = match &made {
                Some(p) => of_package(p, Kind::Draft),
                None => Card {
                    id: d.id.clone(),
                    kind: Kind::Draft,
                    title: d.title.clone(),
                    author: d.author.clone(),
                    summary: d.summary.clone(),
                    task: d.task.clone(),
                    minutes: d.minutes,
                    category: d.category.clone(),
                    level: d.difficulty.clone(),
                    version: d.version.clone(),
                    license: d.license.clone(),
                    credits: d.credits.clone(),
                    after: d.after.iter().map(&title_of).collect(),
                    edition: None,
                    done: Done::No,
                    start: None,
                    result: None,
                    others: Vec::new(),
                    from: String::new(),
                    own: true,
                    lacks: 0,
                    revision: 0,
                    text: String::new(),
                },
            };
            c.lacks = d.lacks().len();
            c.revision = k.revision;
            c.from = match k.exported.last() {
                Some(e) => format!("Exported as {}", e.version),
                None => "Not exported yet".into(),
            };
            cards.push(c.indexed(&d.tags));
        }
        self.library.cards = cards;
        self.library.seen = Some(all);
        self.library.stale = false;
        self.refresh_learned();
    }

    /// The cards on the shelf that match what is searched for.
    #[must_use]
    pub fn library_rows(&self) -> Vec<&Card> {
        let l = &self.library;
        let words: Vec<String> = l.query.to_lowercase().split_whitespace().map(str::to_owned).collect();
        let fits = |c: &&Card| {
            l.shelf.has(c)
                && words.iter().all(|w| c.text.contains(w))
                && l.category.is_none_or(|k| c.category == k)
                && (!l.to_do || c.done != Done::Yes)
        };
        l.cards.iter().filter(fits).collect()
    }

    /// The whole screen.
    pub(crate) fn library_screen(&mut self, ui: &mut Ui) {
        self.refresh_library();
        let mut asked: Vec<Do> = Vec::new();
        self.library_keys(ui, &mut asked);
        let wide = ui.available_width() > 1080.0;
        let w = ui.available_width();
        let side = egui::Frame::new().fill(token::SURFACE_1);
        if wide {
            egui::Panel::left("library shelves")
                .frame(side.inner_margin(egui::Margin::symmetric(10, 16)))
                .resizable(false)
                .show_separator_line(false)
                .exact_size((w * 0.15).clamp(190.0, 245.0))
                .show(ui, |ui| self.library_nav(ui, true, &mut asked));
        } else {
            egui::Panel::top("library shelves")
                .frame(side.inner_margin(egui::Margin::symmetric(10, 6)))
                .show_separator_line(false)
                .show(ui, |ui| self.library_nav(ui, false, &mut asked));
        }
        egui::Panel::right("library detail")
            .frame(side)
            .resizable(false)
            .show_separator_line(false)
            .exact_size((w * 0.26).clamp(310.0, 470.0))
            .show(ui, |ui| self.library_detail(ui, &mut asked));
        let pad = egui::Margin::symmetric(if wide { 26 } else { 16 }, 18);
        egui::CentralPanel::no_frame()
            .frame(egui::Frame::new().fill(token::WINDOW).inner_margin(pad))
            .show(ui, |ui| self.library_cards(ui, &mut asked));
        let ctx = ui.ctx().clone();
        // A lesson dragged over the window.
        if self.library.dialog.is_none() && ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let r = ctx.content_rect();
            let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop a lesson")));
            p.rect_filled(r, 0.0, Color32::from_black_alpha(150));
            p.rect_stroke(r.shrink(14.0), 12.0, Stroke::new(2.0, token::ACCENT), egui::StrokeKind::Inside);
            p.text(r.center(), Align2::CENTER_CENTER, "Drop the lesson to review it", theme::bold(20.0), token::TEXT);
        }
        self.library_dialog(&ctx, &mut asked);
        for d in asked {
            self.library_do(d);
        }
    }

    fn library_keys(&mut self, ui: &Ui, asked: &mut Vec<Do>) {
        let ctx = ui.ctx();
        if self.library.dialog.is_some() || self.asking() {
            return;
        }
        let typing = ctx.egui_wants_keyboard_input();
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::F)) {
            self.library.search = true;
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            if !self.library.query.is_empty() {
                self.library.query.clear();
            } else if !typing {
                asked.push(Do::Close);
            }
            return;
        }
        // With a card focused, egui's own arrows go between them.
        if typing || ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        let step = ctx.input(|i| {
            let on = i.key_pressed(Key::ArrowRight) || i.key_pressed(Key::ArrowDown);
            let back = i.key_pressed(Key::ArrowLeft) || i.key_pressed(Key::ArrowUp);
            i32::from(on) - i32::from(back)
        });
        let keys: Vec<String> = self.library_rows().iter().map(|c| c.key()).collect();
        if step != 0 && !keys.is_empty() {
            let at = keys.iter().position(|k| Some(k) == self.library.picked.as_ref());
            let to = at.map_or(0, |a| a.saturating_add_signed(step as isize).min(keys.len() - 1));
            (self.library.picked, self.library.find) = (Some(keys[to].clone()), true);
        }
        if ctx.input(|i| i.key_pressed(Key::Enter))
            && let Some(c) = self.library_picked()
        {
            asked.extend(main_of(c));
        }
    }

    /// The card the detail shows.
    #[must_use]
    pub fn library_picked(&self) -> Option<&Card> {
        let rows = self.library_rows();
        let picked = self.library.picked.as_ref();
        rows.iter().find(|c| Some(&c.key()) == picked).or(rows.first()).copied()
    }

    fn library_nav(&mut self, ui: &mut Ui, tall: bool, asked: &mut Vec<Do>) {
        let comp = if self.session.path().is_some() || self.lesson.is_some() {
            format!("Back to {}", self.comp_name())
        } else {
            "Back to your comp".to_owned()
        };
        let mut row = |ui: &mut Ui, shelf: Shelf| {
            let on = self.library.shelf == shelf;
            let n = self.library.cards.iter().filter(|c| shelf.has(c)).count().to_string();
            let font = if on { theme::bold(13.5) } else { egui::FontId::proportional(13.5) };
            let text = ui.painter().layout_no_wrap(shelf.label().to_owned(), font, Color32::PLACEHOLDER);
            let count = ui.painter().layout_no_wrap(n.clone(), theme::mono(), Color32::PLACEHOLDER);
            let w = if tall { ui.available_width() } else { text.size().x + count.size().x + 58.0 };
            let (rect, r) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
            r.widget_info(|| {
                let label = format!("{}, {n}", shelf.label());
                egui::WidgetInfo::selected(egui::Role::Button, true, on, label)
            });
            let ink = if on { token::ACCENT } else { token::TEXT };
            if on || r.hovered() {
                let fill = if on { token::ACCENT.gamma_multiply(0.14) } else { token::SURFACE_2 };
                ui.painter().rect_filled(rect, 6.0, fill);
            }
            if r.has_focus() {
                ui.painter().rect_stroke(rect, 6.0, Stroke::new(1.5, token::TEXT), egui::StrokeKind::Inside);
            }
            let c = rect.left_center() + vec2(19.0, 0.0);
            shelf.draw(ui.painter(), Rect::from_center_size(c, vec2(16.0, 16.0)), ink);
            ui.painter().galley(c + vec2(17.0, -text.size().y / 2.0), text, ink);
            let at = rect.right_center() - vec2(count.size().x + 10.0, count.size().y / 2.0);
            ui.painter().galley(at, count, if on { ink } else { token::MUTED });
            if r.clicked() && !on {
                (self.library.shelf, self.library.picked) = (shelf, None);
            }
        };
        if !tall {
            ui.horizontal(|ui| {
                ui.set_min_height(36.0);
                if ui.button("Back").on_hover_text(&comp).clicked() {
                    asked.push(Do::Close);
                }
                for s in Shelf::ALL {
                    row(ui, s);
                }
            });
            return;
        }
        let back = egui::Button::new(RichText::new(format!("‹  {comp}")).color(token::MUTED)).frame(false).truncate();
        if ui.add(back).on_hover_text("Your comp is as you left it (Esc)").clicked() {
            asked.push(Do::Close);
        }
        ui.add_space(14.0);
        ui.label(RichText::new("LIBRARY").font(theme::mono()).color(token::MUTED));
        ui.add_space(4.0);
        for s in Shelf::ALL {
            row(ui, s);
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            if ui
                .add(egui::Button::new(RichText::new("Check the library").color(token::MUTED)).frame(false))
                .on_hover_text("Reads every installed lesson’s file again, and says which are damaged.")
                .clicked()
            {
                asked.push(Do::Refresh);
            }
            quiet(ui, "One .pslesson file is a whole lesson. Send it, or drop one here.");
            ui.separator();
        });
    }

    fn library_cards(&mut self, ui: &mut Ui, asked: &mut Vec<Do>) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(self.library.shelf.label()).font(theme::bold(22.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Create lesson").clicked() {
                    asked.push(Do::Ask(Dialog::Create { troubles: Vec::new() }));
                }
                let tip = "Choose a .pslesson file. You can also drop one on the window.";
                if ui.button("Import lesson").on_hover_text(tip).clicked() {
                    asked.push(Do::Import);
                }
            });
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let total = self.library_rows().len();
            let hint = "Search lessons, topics or creators";
            let w = (ui.available_width() - 330.0).max(140.0);
            let edit = egui::TextEdit::singleline(&mut self.library.query).hint_text(hint).desired_width(w);
            let back = egui::Frame::new().fill(token::SURFACE_1).corner_radius(theme::RADIUS);
            let back = back.stroke(Stroke::new(1.0, token::LINE)).inner_margin(egui::Margin::symmetric(10, 6));
            let r = ui.add(edit.frame(back)).accessible_name("Search the library");
            if std::mem::take(&mut self.library.search) {
                r.request_focus();
            }
            let now = self.library.category.map_or("Every topic".to_owned(), title_case);
            crate::controls::select(ui, "topic", "Topic", now, 130.0, |ui| {
                ui.selectable_value(&mut self.library.category, None, "Every topic");
                for c in CATEGORIES {
                    ui.selectable_value(&mut self.library.category, Some(c), title_case(c));
                }
            });
            ui.checkbox(&mut self.library.to_do, "Not done yet");
            let n = format!("{total} lesson{}", if total == 1 { "" } else { "s" });
            ui.label(RichText::new(n).color(token::MUTED));
        });
        if let Some(t) = self.library.seen.as_ref().and_then(|s| s.trouble.clone()) {
            ui.add_space(6.0);
            notice(ui, &t, token::WARN);
        }
        ui.add_space(12.0);
        let rows: Vec<Card> = self.library_rows().into_iter().cloned().collect();
        let picked = self.library_picked().map(Card::key);
        if rows.is_empty() {
            let l = &self.library;
            let filtered = !l.query.is_empty() || l.category.is_some() || l.to_do;
            quiet(ui, if filtered { "No matches. Try another word, or fewer filters." } else { l.shelf.empty() });
            return;
        }
        let find = std::mem::take(&mut self.library.find);
        egui::ScrollArea::vertical().id_salt(("library", self.library.shelf.label())).auto_shrink(false).show(
            ui,
            |ui| {
                let gap = 16.0;
                let w = ui.available_width() - 6.0;
                let n = ((w + gap) / (205.0 + gap)).floor().max(1.0);
                let each = (w - gap * (n - 1.0)) / n;
                ui.spacing_mut().item_spacing = vec2(gap, gap);
                for line in rows.chunks(n as usize) {
                    ui.horizontal_top(|ui| {
                        for c in line {
                            let on = picked.as_deref() == Some(&c.key());
                            let r = self.library_card(ui, c, each, on);
                            if on && find {
                                r.scroll_to_me(None);
                            }
                            if r.clicked() || r.gained_focus() {
                                self.library.picked = Some(c.key());
                            }
                            if r.double_clicked() {
                                asked.extend(main_of(c));
                            }
                        }
                    });
                }
            },
        );
    }

    fn library_card(&mut self, ui: &mut Ui, c: &Card, w: f32, on: bool) -> egui::Response {
        let art = (w * 0.53).round();
        let (rect, r) = ui.allocate_exact_size(vec2(w, art + 78.0), Sense::click());
        let done = match &c.done {
            Done::Yes => ", completed",
            Done::Started => ", started",
            _ => "",
        };
        let name = format!("{}{done}", c.heading());
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &name));
        if !ui.is_rect_visible(rect) {
            return r;
        }
        let p = ui.painter();
        let fill = if on { Color32::from_rgb(0x35, 0x31, 0x2A) } else { token::SURFACE_1 };
        p.rect_filled(rect, 9.0, if r.hovered() && !on { token::SURFACE_2 } else { fill });
        let top = Rect::from_min_size(rect.min, vec2(w, art)).shrink(1.0);
        let tex = match (&c.edition, c.result.as_ref().or(c.start.as_ref())) {
            (Some(e), Some(f)) => self.learn.pictures.get(ui.ctx(), e, f),
            _ => None,
        };
        let p = ui.painter();
        paint_picture(p, top, tex.as_ref(), 8);
        if tex.is_none() {
            let shelf = match c.kind {
                Kind::BuiltIn(_) => Shelf::BuiltIn,
                Kind::Draft => Shelf::Drafts,
                _ => Shelf::Installed,
            };
            shelf.draw(p, Rect::from_center_size(top.center(), vec2(38.0, 38.0)), token::LINE);
        }
        let tag = |at: egui::Pos2, text: String, ink: Color32, right: bool| {
            let g = p.layout_no_wrap(text, egui::FontId::monospace(11.0), ink);
            let size = g.size() + vec2(12.0, 6.0);
            let min = if right { at - vec2(size.x, 0.0) } else { at };
            p.rect_filled(Rect::from_min_size(min, size), 4.0, Color32::from_black_alpha(190));
            p.galley(min + vec2(6.0, 3.0), g, ink);
        };
        let what = match c.kind {
            Kind::BuiltIn(n) => format!("{n:02}"),
            Kind::Installed if c.own => "Yours".into(),
            Kind::Installed => "Installed".into(),
            Kind::Draft => "Draft".into(),
            Kind::Broken => "Damaged".into(),
        };
        tag(top.min + vec2(8.0, 8.0), what, Color32::WHITE, false);
        let at = top.right_top() + vec2(-8.0, 8.0);
        match &c.done {
            Done::Yes => tag(at, "✓ Done".into(), token::OK, true),
            Done::Started => tag(at, "Started".into(), token::ACCENT, true),
            Done::Before(v) => tag(at, format!("Done {v}"), token::MUTED, true),
            Done::No => {}
        }
        let inner = Rect::from_min_max(pos2(rect.min.x + 13.0, top.max.y + 10.0), rect.max - vec2(13.0, 11.0));
        let mut job = LayoutJob::simple(c.heading().to_owned(), theme::bold(13.5), token::TEXT, inner.width());
        job.wrap.max_rows = 2;
        p.galley(inner.min, p.layout_job(job), token::TEXT);
        let minutes = if c.minutes > 0 { format!("{} min", c.minutes) } else { "–".into() };
        let g = p.layout_no_wrap(minutes, egui::FontId::proportional(12.0), token::MUTED);
        let y = inner.max.y - g.size().y;
        let room = inner.width() - g.size().x - 10.0;
        p.galley(pos2(inner.max.x - g.size().x, y), g, token::MUTED);
        let by = match c.kind {
            Kind::BuiltIn(_) => "Fundamentals".to_owned(),
            Kind::Draft if c.lacks > 0 => format!("{} to finish", c.lacks),
            Kind::Draft => "Ready to test".into(),
            Kind::Broken => c.version.clone(),
            Kind::Installed => c.author.clone(),
        };
        let mut job = LayoutJob::simple(by, egui::FontId::proportional(12.0), token::MUTED, room);
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        p.galley(pos2(inner.min.x, y), p.layout_job(job), token::MUTED);
        let edge = if on {
            Stroke::new(1.5, token::ACCENT)
        } else if r.has_focus() {
            Stroke::new(1.5, token::TEXT)
        } else {
            Stroke::new(1.0, token::LINE)
        };
        p.rect_stroke(rect, 9.0, edge, egui::StrokeKind::Inside);
        r.on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    fn library_detail(&mut self, ui: &mut Ui, asked: &mut Vec<Do>) {
        let Some(c) = self.library_picked().cloned() else {
            egui::Frame::new().inner_margin(20).show(ui, |ui| {
                ui.label(RichText::new("LESSON DETAILS").font(theme::mono()).color(token::MUTED));
                quiet(ui, "Pick a lesson to see what it is about.");
            });
            return;
        };
        egui::ScrollArea::vertical().id_salt(("detail", c.key())).auto_shrink(false).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(20, 18)).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 7.0;
                ui.label(RichText::new("LESSON DETAILS").font(theme::mono()).color(token::MUTED));
                ui.add_space(4.0);
                let mut start = self.library.start;
                self.before_after(ui, c.edition.as_ref(), c.start.as_deref(), c.result.as_deref(), &mut start);
                self.library.start = start;
                ui.add_space(6.0);
                kicker(
                    ui,
                    &match c.kind {
                        Kind::BuiltIn(n) => format!("Fundamentals / {n:02}"),
                        Kind::Draft => "Draft".into(),
                        _ if c.category.is_empty() => "Installed".into(),
                        _ => format!("Installed / {}", title_case(&c.category)),
                    },
                );
                ui.add(egui::Label::new(RichText::new(c.heading()).font(theme::bold(20.0))).wrap());
                if !c.summary.is_empty() {
                    ui.add(egui::Label::new(&c.summary).wrap());
                }
                let mut facts = vec![match &c.kind {
                    _ if !c.author.is_empty() => c.author.clone(),
                    Kind::Draft => "No author yet".into(),
                    _ => "Author unknown".into(),
                }];
                if c.minutes > 0 {
                    facts.push(format!("{} min", c.minutes));
                }
                if !c.level.is_empty() {
                    facts.push(title_case(&c.level));
                }
                if !c.version.is_empty() {
                    facts.push(format!("v{}", c.version));
                }
                quiet(ui, facts.join("  ·  "));
                if !c.after.is_empty() && c.kind != Kind::Draft {
                    quiet(ui, format!("Better after: {}.", c.after.join(", ")));
                }
                match &c.done {
                    Done::Yes => drop(ui.label(RichText::new("✓ You have completed it.").color(token::OK))),
                    Done::Before(v) => notice(
                        ui,
                        &format!("You completed edition {v}. This one has changed, so it has its own tick."),
                        token::MUTED,
                    ),
                    Done::Started => quiet(ui, "You have started it: it opens at the page you were at."),
                    Done::No => {}
                }
                ui.add_space(4.0);
                self.library_actions(ui, &c, asked);
                if !c.task.is_empty() {
                    ui.add_space(8.0);
                    ui.separator();
                    ui.label(RichText::new("Try it").family(theme::semibold()));
                    rich(ui, &c.task, token::TEXT);
                }
                if c.kind != Kind::Broken {
                    ui.separator();
                    let mut small: Vec<String> = vec![c.from.clone()];
                    if !c.license.is_empty() {
                        small.push(format!("Licence: {}", c.license));
                    }
                    if !c.credits.is_empty() {
                        small.push(c.credits.clone());
                    }
                    quiet(ui, small.join("\n"));
                }
            });
        });
    }

    /// The picture of a lesson's start or result, and the switch between.
    fn before_after(
        &mut self,
        ui: &mut Ui,
        lesson: Option<&Edition>,
        first: Option<&str>,
        last: Option<&str>,
        start: &mut bool,
    ) {
        let both = first.is_some() && last.is_some();
        let file = if *start && both { first } else { last.or(first) };
        let tex = lesson.zip(file).and_then(|(l, f)| self.learn.pictures.get(ui.ctx(), l, f));
        let w = ui.available_width();
        let (rect, r) = ui.allocate_exact_size(vec2(w, (w * 9.0 / 16.0).round()), Sense::hover());
        paint_picture(ui.painter(), rect, tex.as_ref(), 7);
        r.widget_info(|| {
            let which = if *start && both { "The start" } else { "The result" };
            egui::WidgetInfo::labeled(egui::Role::Image, true, which)
        });
        if tex.is_none() {
            let text = if file.is_some() { "Rendering…" } else { "No picture" };
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, theme::body(), token::MUTED);
        }
        if both {
            two_ways(ui, start);
        }
    }

    fn library_actions(&mut self, ui: &mut Ui, c: &Card, asked: &mut Vec<Do>) {
        let wide = |text: &str| theme::main_button(text).min_size(vec2(0.0, 32.0));
        ui.horizontal_wrapped(|ui| match c.kind {
            Kind::Draft => {
                if ui.add(wide("Edit draft")).clicked() {
                    asked.push(Do::Edit(c.id.clone()));
                }
                if ui.button("Duplicate").on_hover_text("A copy, as a lesson of its own.").clicked() {
                    asked.push(Do::Duplicate(c.id.clone()));
                }
                if ui.button("Remove").clicked() {
                    asked.push(Do::Ask(Dialog::Remove {
                        id: c.id.clone(),
                        title: c.heading().to_owned(),
                        version: c.version.clone(),
                        draft: Some(c.revision),
                    }));
                }
            }
            Kind::Broken => {
                if ui.add(wide("Import its file")).clicked() {
                    asked.push(Do::Import);
                }
                if ui.button("Remove").clicked() {
                    asked.push(remove(c));
                }
            }
            Kind::BuiltIn(_) | Kind::Installed => {
                let now = self.lesson.as_ref().is_some_and(|l| l.id == c.id);
                // Only the one that is open has work to go back to.
                if now {
                    if ui.add(wide("Resume")).on_hover_text("Back to your comp, as you left it").clicked() {
                        asked.push(Do::Close);
                    }
                    if ui.button("Start again").on_hover_text("Opens its comp as it begins").clicked() {
                        asked.push(Do::Open(c.id.clone()));
                    }
                } else if ui.add(wide("Open lesson")).clicked() {
                    asked.push(Do::Open(c.id.clone()));
                }
                if c.own {
                    let tip = "Edit it: what you export is this lesson’s next edition.";
                    if ui.button("Edit").on_hover_text(tip).clicked() {
                        asked.push(Do::NextEdition(c.id.clone()));
                    }
                }
                let may = c.license.is_empty() || may_remix(&c.license);
                let r = ui.add_enabled(may, egui::Button::new("Remix"));
                let r = r.on_hover_text("Make a lesson of your own from it. It credits this one.");
                if r.on_disabled_hover_text(format!("{} doesn’t let others change it.", c.license)).clicked() {
                    asked.push(Do::Remix(c.id.clone()));
                }
                let learned = c.done != Done::No;
                if c.kind == Kind::Installed || learned {
                    ui.menu_button("More", |ui| {
                        for v in &c.others {
                            let tip = "Opens that edition from now on. Progress with each is kept.";
                            if ui.button(format!("Use edition {v}")).on_hover_text(tip).clicked() {
                                asked.push(Do::Use {
                                    id: c.id.clone(),
                                    version: v.clone(),
                                    replaces: c.version.clone(),
                                });
                            }
                        }
                        if c.kind == Kind::Installed && ui.button("Export a copy…").clicked() {
                            asked.push(Do::ExportCopy(c.id.clone()));
                        }
                        if learned && ui.button("Forget my progress").clicked() {
                            asked.push(Do::Forget(c.id.clone()));
                        }
                        if c.kind == Kind::Installed {
                            ui.separator();
                            if ui.button("Remove…").clicked() {
                                asked.push(remove(c));
                            }
                        }
                    });
                }
            }
        });
    }

    fn library_do(&mut self, what: Do) {
        match what {
            Do::Close => self.library.on = false,
            Do::Ask(d) => self.library.dialog = Some(d),
            Do::Open(id) => {
                let kept = self.session.unsaved() && self.session.journal;
                let name = self.session.path().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned());
                self.open_lesson(&id);
                if self.lesson.as_ref().is_some_and(|l| l.id == id) {
                    self.library.on = false;
                    if kept {
                        let (text, hint) = match name {
                            Some(n) => (format!("Your changes to {n} are kept."), "They come back when you open it."),
                            None => ("Your comp is kept.".to_owned(), "It is under File, Open a comp never saved."),
                        };
                        self.hint(&text, hint);
                    }
                }
            }
            Do::Edit(id) => match self.try_send(json!({"cmd": "lesson.draft_get", "id": id})) {
                Ok(r) => self.open_studio(&r["draft"], r["revision"].as_u64()),
                Err(e) => self.library_refused("The draft can’t be opened", &e.text, e.hint),
            },
            Do::Duplicate(id) => self.create(json!({"draft": id})),
            Do::Remix(id) => self.create(json!({"lesson": id})),
            Do::NextEdition(id) => {
                let has = self.session.lesson_library().draft(&id).is_ok();
                if has {
                    self.library_do(Do::Edit(id));
                } else {
                    self.create(json!({"lesson": id, "next_edition": true}));
                }
            }
            Do::Create(from) => self.create(from),
            Do::Import => self.ask_for(PathFor::Import),
            Do::ExportCopy(id) => self.ask_for(PathFor::Copy(id)),
            Do::Forget(id) => {
                self.send(json!({"cmd": "lesson.forget", "id": id}));
                self.learn.done.remove(&id);
                self.library.stale = true;
            }
            Do::Use { id, version, replaces } => {
                let r = json!({"cmd": "lesson.activate", "id": id, "version": version, "replaces": replaces});
                if self.send(r).is_some() {
                    self.good(&format!("Edition {version} opens from now on."));
                }
                self.library.stale = true;
            }
            Do::Refresh => {
                if let Some(r) = self.send(json!({"cmd": "lesson.refresh"})) {
                    let bad = r["broken"].as_array().map_or(0, Vec::len);
                    if bad == 0 {
                        self.good("Every installed lesson’s file is whole.");
                    } else {
                        let text = format!("{bad} installed lesson{} damaged.", if bad == 1 { " is" } else { "s are" });
                        self.hint(&text, "Import the file again to repair it.");
                        self.library.shelf = Shelf::Installed;
                    }
                }
                self.library.stale = true;
            }
        }
    }

    fn good(&mut self, text: &str) {
        self.toasts.push(Toast { text: text.into(), hint: None, colour: token::OK, recovered: 0 });
    }

    pub(crate) fn library_refused(&mut self, title: &str, text: &str, hint: Option<String>) {
        let troubles = vec![json!({"message": text, "hint": hint})];
        self.library.dialog = Some(Dialog::Refused { title: title.into(), troubles });
    }

    /// Begins a draft, and opens it in the Creator.
    fn create(&mut self, from: Json) {
        let mut request = from.clone();
        request["cmd"] = json!("lesson.draft_new");
        if from["comp"] == json!(true) {
            // Every reason it can't be one, not only the first.
            if let Ok(r) = self.try_send(json!({"cmd": "lesson.capture", "frame": self.frame.round()}))
                && r["ok"] != json!(true)
            {
                let troubles = r["troubles"].as_array().cloned().unwrap_or_default();
                self.library.dialog = Some(Dialog::Create { troubles });
                return;
            }
        }
        match self.try_send(request) {
            Ok(r) => self.open_studio(&r["draft"], None),
            Err(e) => self.library_refused("This can’t be made into a lesson", &e.text, e.hint),
        }
    }

    /// Reviews a lesson file: it is tried on its own, off this thread, and
    /// nothing is installed.
    pub fn review_lesson(&mut self, path: &Path) {
        self.close_studio();
        if self.studio.is_some() {
            return;
        }
        self.open_library(None);
        let path = path.to_string_lossy().into_owned();
        let Ok(reader) = self.session.reader(None) else { return };
        let stop = reader.stop();
        let (tx, rx) = channel();
        let request = json!({"cmd": "lesson.validate", "path": path});
        std::thread::spawn(move || drop(tx.send(reader.handle(request))));
        self.library.dialog = Some(Dialog::Review(Box::new(Review {
            path,
            stop,
            waiting: Some(rx),
            found: None,
            package: None,
            start: false,
            trouble: None,
        })));
    }

    /// The name a lesson's file is offered: its title, and its edition.
    pub(crate) fn lesson_file_name(&self, what: &PathFor) -> Option<String> {
        let (title, version) = match what {
            PathFor::Copy(id) => {
                let p = self.session.lesson_library().find(id, None).ok()?;
                (p.title().to_owned(), p.version.to_string())
            }
            PathFor::Export => self.studio_title()?,
            _ => return None,
        };
        let plain: String = title.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
        let words: Vec<&str> = plain.split('-').filter(|w| !w.is_empty()).collect();
        let name = if words.is_empty() { "lesson".to_owned() } else { words.join("-").to_lowercase() };
        Some(format!("{name}-{version}.pslesson"))
    }

    /// Writes an installed lesson's very bytes to a file, to pass on.
    pub(crate) fn copy_lesson(&mut self, id: &str, path: &Path) {
        let path = path.with_extension("pslesson");
        let done = self
            .session
            .lesson_library()
            .find(id, None)
            .and_then(|p| protostar_graph::file::write_safely(&path, &p.bytes, false));
        match done {
            Ok(()) => self.good(&format!("A copy is in {}.", path.display())),
            Err(e) => self.library_refused("The copy wasn’t written", &e.message, e.hint),
        }
    }

    /// Whether a lesson file is still being tried.
    #[must_use]
    pub fn reviewing(&self) -> bool {
        matches!(&self.library.dialog, Some(Dialog::Review(r)) if r.waiting.is_some())
    }

    /// What is asked, when the library itself isn't showing.
    pub(crate) fn library_dialogs(&mut self, ctx: &egui::Context) {
        let mut asked = Vec::new();
        self.library_dialog(ctx, &mut asked);
        for d in asked {
            self.library_do(d);
        }
    }

    fn library_dialog(&mut self, ctx: &egui::Context, asked: &mut Vec<Do>) {
        let Some(mut dialog) = self.library.dialog.take() else { return };
        let wide: f32 = if matches!(dialog, Dialog::Create { .. }) { 640.0 } else { 520.0 };
        let mut keep = true;
        let room = ctx.content_rect().height() - 170.0;
        let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(20);
        let out = egui::Modal::new(egui::Id::unique("library dialog")).frame(frame).show(ctx, |ui| {
            ui.set_width(wide.min(ctx.content_rect().width() - 60.0));
            ui.spacing_mut().item_spacing.y = 7.0;
            match &mut dialog {
                Dialog::Review(r) => keep = self.review(ui, r, room),
                Dialog::Create { troubles } => keep = self.create_from(ui, troubles, room, asked),
                Dialog::Remove { id, title, version, draft } => {
                    let heading = if draft.is_some() { "Remove this draft?" } else { "Remove this lesson?" };
                    ui.heading(heading);
                    ui.label(RichText::new(title.as_str()).font(theme::bold(17.0)));
                    quiet(
                        ui,
                        if draft.is_some() {
                            "The draft goes from this computer. Files you exported from it stay."
                        } else {
                            "Comps you saved while doing it, and your progress, stay. You can import its file again."
                        },
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.add(theme::main_button("Remove")).clicked() {
                            let request = match draft {
                                Some(r) => json!({"cmd": "lesson.draft_remove", "id": id, "revision": r}),
                                // A damaged one has no version to be sure of.
                                None if self.session.lesson_library().find(id, None).is_err() => {
                                    json!({"cmd": "lesson.remove", "id": id})
                                }
                                None => json!({"cmd": "lesson.remove", "id": id, "version": version}),
                            };
                            if self.send(request).is_some() {
                                self.good(&format!("{title} is removed."));
                                self.library.picked = None;
                            }
                            self.library.stale = true;
                            keep = false;
                        }
                        keep &= !ui.button("Cancel").clicked();
                    });
                }
                Dialog::Refused { title, troubles } => {
                    ui.heading(title.as_str());
                    scroll(ui, room, |ui| reasons(ui, troubles));
                    keep = !ui.button("Close").clicked();
                }
                Dialog::Exported { path, title } => {
                    ui.heading("Lesson exported");
                    ui.label(RichText::new(title.as_str()).font(theme::bold(17.0)));
                    ui.add(egui::Label::new(RichText::new(path.as_str()).monospace().color(token::MUTED)).wrap());
                    ui.label("Send this file to a learner. They use Import lesson, or drop it on ProtoStar.");
                    quiet(
                        ui,
                        "It holds the guide, the exercise, its answer and your credits. Nothing was sent anywhere.",
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.add(theme::main_button("Review my copy")).clicked() {
                            let p = path.clone();
                            self.review_lesson(Path::new(&p));
                            keep = false;
                        }
                        if ui.button("Show in folder").clicked()
                            && let Some(dir) = Path::new(path.as_str()).parent()
                            && let Err(e) = crate::render::show_folder(dir)
                        {
                            self.hint("Can’t open the folder.", &e.to_string());
                        }
                        keep &= !ui.button("Done").clicked();
                    });
                }
            }
        });
        if out.should_close() {
            keep = false;
        }
        // One opened from within this one stays.
        if keep && self.library.dialog.is_none() {
            self.library.dialog = Some(dialog);
        }
    }

    /// Where a new lesson begins. Whether to keep asking.
    fn create_from(&mut self, ui: &mut Ui, troubles: &[Json], room: f32, asked: &mut Vec<Do>) -> bool {
        if self.library.templates.is_empty() {
            let made = TEMPLATES.iter().filter_map(|t| Some((t.id, Edition::Installed(Arc::new(t.package().ok()?)))));
            self.library.templates = made.collect();
        }
        ui.heading("Create a lesson");
        quiet(ui, "Begin with an exercise that works, and make it yours. Your open comp stays as it is.");
        let mut keep = true;
        scroll(ui, room, |ui| {
            let gap = 12.0;
            let each = (ui.available_width() - 2.0 * gap - 4.0) / 3.0;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for t in &TEMPLATES {
                    let lesson = self.library.templates.iter().find(|(id, _)| *id == t.id).map(|(_, e)| e.clone());
                    let tex = lesson.and_then(|l| self.learn.pictures.get(ui.ctx(), &l, "after.jpg"));
                    let (rect, r) = ui.allocate_exact_size(vec2(each, each * 0.56 + 92.0), Sense::click());
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t.label));
                    let p = ui.painter();
                    p.rect_filled(rect, 8.0, if r.hovered() { token::PICKED } else { token::SURFACE_2 });
                    let top = Rect::from_min_size(rect.min, vec2(each, each * 0.56)).shrink(1.0);
                    paint_picture(p, top, tex.as_ref(), 7);
                    let mut y = top.max.y + 8.0;
                    for (text, font, ink) in [
                        (t.label, theme::bold(13.0), token::TEXT),
                        (t.about, egui::FontId::proportional(12.0), token::MUTED),
                    ] {
                        let g = p.layout(text.to_owned(), font, ink, each - 20.0);
                        let h = g.size().y;
                        p.galley(pos2(rect.min.x + 10.0, y), g, ink);
                        y += h + 4.0;
                    }
                    if r.has_focus() || r.hovered() {
                        p.rect_stroke(rect, 8.0, Stroke::new(1.5, token::ACCENT), egui::StrokeKind::Inside);
                    }
                    if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        asked.push(Do::Create(json!({"template": t.id})));
                        keep = false;
                    }
                }
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                let any = !self.session.comp().graph.nodes.is_empty();
                let r = ui.add_enabled(any, egui::Button::new("Use my open comp"));
                let r = r.on_hover_text(
                    "A copy of it becomes the start. Lessons support a limited set of nodes without file access.",
                );
                if r.on_disabled_hover_text("There is nothing in it yet.").clicked() {
                    asked.push(Do::Create(json!({"comp": true})));
                    keep = false;
                }
                if ui.button("Begin empty").on_hover_text("Build the exercise in the Creator.").clicked() {
                    asked.push(Do::Create(json!({})));
                    keep = false;
                }
                keep &= !ui.button("Cancel").clicked();
            });
            if !troubles.is_empty() {
                ui.separator();
                ui.label(RichText::new("Your open comp can’t be a lesson as it is.").family(theme::semibold()));
                reasons(ui, troubles);
            }
        });
        keep
    }

    /// A lesson file before it is installed. Whether to keep asking.
    fn review(&mut self, ui: &mut Ui, r: &mut Review, room: f32) -> bool {
        if let Some(rx) = &r.waiting {
            match rx.try_recv() {
                Ok(v) => {
                    let ok = v["ok"] == json!(true);
                    r.found = Some(if ok { Ok(v["result"].clone()) } else { Err(v["error"].clone()) });
                    // Its pictures, from the very bytes that were tried.
                    r.package = std::fs::read(&r.path)
                        .ok()
                        .and_then(|b| Package::read(&b).ok())
                        .filter(|p| json!(p.digest) == v["result"]["lesson"]["digest"])
                        .map(Arc::new);
                    r.waiting = None;
                }
                Err(TryRecvError::Empty) => ui.ctx().request_repaint_after(std::time::Duration::from_millis(60)),
                Err(TryRecvError::Disconnected) => {
                    r.found = Some(Err(json!({"message": "The test ended without an answer."})));
                    r.waiting = None;
                }
            }
        }
        let name = Path::new(&r.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let Some(found) = r.found.clone() else {
            ui.heading("Review lesson");
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(format!("Trying {name} on its own: its start, its answer and its checks."));
            });
            quiet(ui, "Nothing is installed, and your comp isn’t touched.");
            return !ui.button("Cancel").clicked();
        };
        let found = match found {
            Ok(v) if v["ok"] == json!(true) => v,
            bad => {
                ui.heading("This lesson can’t be used");
                ui.label(RichText::new(name).monospace().color(token::MUTED));
                let troubles = match bad {
                    Ok(v) => v["troubles"].as_array().cloned().unwrap_or_default(),
                    Err(e) => vec![e],
                };
                scroll(ui, room, |ui| reasons(ui, &troubles));
                quiet(ui, "Your library is as it was.");
                let mut keep = true;
                ui.horizontal(|ui| {
                    keep = !ui.button("Close").clicked();
                    if ui.button("Copy the reasons").on_hover_text("To send to its author.").clicked() {
                        let line = |t: &Json| format!("{} {}", said(&t["at"]), said(&t["message"]));
                        ui.ctx().copy_text(troubles.iter().map(line).collect::<Vec<_>>().join("\n"));
                    }
                });
                return keep;
            }
        };
        let l = &found["lesson"];
        let here = &found["installed"];
        let this = said(&here["this_is"]);
        ui.heading("Review lesson");
        scroll(ui, room - 40.0, |ui| {
            if let Some(p) = r.package.clone() {
                let pick = |solved: bool| p.pictures.iter().find(|x| x.solved == solved).map(|x| x.file.clone());
                let (a, b) = (pick(false), pick(true));
                ui.vertical_centered(|ui| {
                    ui.set_max_width(400.0);
                    let e = Edition::Installed(Arc::clone(&p));
                    self.before_after(ui, Some(&e), a.as_deref(), b.as_deref(), &mut r.start);
                });
            }
            ui.add(egui::Label::new(RichText::new(said(&l["label"])).font(theme::bold(19.0))).wrap());
            let facts = [
                said(&l["author"]),
                format!("v{}", said(&l["version"])),
                format!("{} min", l["minutes"]),
                said(&l["license"]),
            ];
            quiet(ui, facts.join("  ·  "));
            notice(ui, "Local file · author unverified. The name on it is what the file says.", token::MUTED);
            match this.as_str() {
                "newer" => {
                    let text = format!(
                        "This is an update: edition {} takes the place of {}. Your progress with {} is kept, and you \
                         can go back to it.",
                        said(&l["version"]),
                        said(&here["version"]),
                        said(&here["version"]),
                    );
                    notice(ui, &text, token::ACCENT);
                }
                "older" => {
                    let text = format!("Edition {} is installed, and this one is older.", said(&here["version"]));
                    notice(ui, &text, token::WARN);
                }
                "conflict" => notice(
                    ui,
                    "An edition with this very number is here, with other contents. Ask its author for a new edition.",
                    token::ERROR,
                ),
                _ => {}
            }
            if !this.is_empty() && here["author"] != l["author"] {
                let text = format!("The one installed says it is by {}.", said(&here["author"]));
                notice(ui, &text, token::WARN);
            }
            if !this.is_empty() && here["license"] != l["license"] {
                let text = format!("Its licence changes from {} to {}.", said(&here["license"]), said(&l["license"]));
                notice(ui, &text, token::WARN);
            }
            ui.label(RichText::new("Try it").family(theme::semibold()));
            rich(ui, &said(&l["task"]), token::TEXT);
            let n = |k: &str| l[k].as_array().map_or(0, Vec::len);
            let plural = |n: u64, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
            quiet(
                ui,
                format!(
                    "{}, {}, its answer and its hints. Its start fails, and its answer passes.",
                    plural(l["nodes"].as_u64().unwrap_or(0), "node"),
                    plural(n("checks") as u64, "picture check"),
                ),
            );
            for id in l["after"].as_array().into_iter().flatten().filter_map(Json::as_str) {
                let known = self.library.cards.iter().find(|c| c.id == id);
                quiet(
                    ui,
                    match known {
                        Some(c) => format!("Better after: {}.", c.title),
                        None => format!("It suggests a lesson first that isn’t here: {id}."),
                    },
                );
            }
            for w in l["warnings"].as_array().into_iter().flatten() {
                notice(ui, &said(&w["message"]), token::WARN);
            }
            quiet(ui, said(&l["credits"]));
            if let Some(t) = &r.trouble {
                notice(ui, t, token::ERROR);
            }
        });
        ui.add_space(4.0);
        let mut keep = true;
        ui.horizontal(|ui| {
            let id = said(&l["id"]);
            if this == "same" {
                if ui.add(theme::main_button("Show it in the library")).clicked() {
                    self.open_library(Some(id.clone()));
                    keep = false;
                }
                ui.label(RichText::new("It is installed already.").color(token::MUTED));
            } else if this != "conflict" {
                let label = match this.as_str() {
                    "newer" => "Update lesson",
                    "older" => "Install the older one",
                    _ => "Install lesson",
                };
                if ui.add(theme::main_button(label)).clicked() {
                    let request = json!({
                        "cmd": "lesson.install", "path": r.path, "digest": l["digest"], "replaces": here["version"],
                    });
                    match self.try_send(request) {
                        Ok(_) => {
                            let done = if this.is_empty() { "is in your library" } else { "is updated" };
                            self.good(&format!("{} {done}.", said(&l["label"])));
                            self.open_library(Some(id.clone()));
                            self.library.shelf = Shelf::Installed;
                            keep = false;
                        }
                        Err(e) => {
                            r.trouble = Some([Some(e.text), e.hint].into_iter().flatten().collect::<Vec<_>>().join(" "))
                        }
                    }
                }
            }
            if ui.button(if this == "conflict" { "Close" } else { "Cancel" }).clicked() {
                keep = false;
            }
        });
        keep
    }
}

/// What a double click or Enter does with it.
fn main_of(c: &Card) -> Option<Do> {
    match c.kind {
        Kind::Draft => Some(Do::Edit(c.id.clone())),
        Kind::Broken => None,
        _ => Some(Do::Open(c.id.clone())),
    }
}

fn remove(c: &Card) -> Do {
    let (id, title, version) = (c.id.clone(), c.heading().to_owned(), c.version.clone());
    Do::Ask(Dialog::Remove { id, title, version, draft: None })
}

fn scroll(ui: &mut Ui, room: f32, add: impl FnOnce(&mut Ui)) {
    egui::ScrollArea::vertical().max_height(room.max(120.0)).auto_shrink([false, true]).show(ui, add);
}
