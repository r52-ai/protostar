// SPDX-License-Identifier: MIT OR Apache-2.0
//! The Creator (lesson-library.md, Make and share a lesson): a lesson made
//! in the app's own viewer, graph and Properties, with a form for its words
//! and a list of picture checks. It works in a session of its own while the
//! artist's desk is put aside ([`Desk`]), so nothing done here can reach
//! their comp. What it keeps is a draft; every step is a `lesson.*` request.

pub mod checks;
mod form;
pub mod help;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use egui::{Color32, RichText, Ui, vec2};
use protostar_commands::library::draft::{DraftIdea, DraftPicture, DraftShown};
use protostar_commands::library::{Draft, Trouble, Version};
use protostar_graph::Id;
use serde_json::{Value as Json, json};

use crate::app::{App, Desk, PathFor, Refusal, Toast};
use crate::ask::Ask;
use crate::keys::Action;
use crate::layout::Pane;
use crate::library::{Dialog, Shelf, notice, quiet};
use crate::theme::{self, token};

/// How long after the last change a draft is kept, in seconds.
const REST: f64 = 0.8;

/// What the Creator shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// The comp the learner begins with.
    Start,
    /// The same with the task done.
    Answer,
    /// All of it, as the learner has it.
    Learner,
}

impl Stage {
    pub const ALL: [Self; 3] = [Self::Start, Self::Answer, Self::Learner];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Start => "Start",
            Self::Answer => "Answer",
            Self::Learner => "As a learner",
        }
    }

    fn about(self) -> &'static str {
        match self {
            Self::Start => "The comp the learner begins with. Build it here.",
            Self::Answer => "Do the task yourself: what you change is recorded.",
            Self::Learner => "Try the lesson as a learner has it. Nothing you do there changes it.",
        }
    }
}

/// The last test of the lesson.
#[derive(Debug, Default)]
pub enum Test {
    #[default]
    None,
    Running(Box<Running>),
    Passed {
        draft: Box<Draft>,
        digest: String,
    },
    Failed {
        draft: Box<Draft>,
        troubles: Vec<Json>,
        /// They are what the draft still lacks: no test was made.
        lacks: bool,
    },
}

/// A test under way, on a thread of its own.
#[derive(Debug)]
pub struct Running {
    draft: Box<Draft>,
    answer: Receiver<Json>,
    stop: protostar_engine::Stop,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.stop();
    }
}

#[derive(Debug)]
pub struct Studio {
    /// The artist's desk, aside until this is closed.
    pub(crate) desk: Desk,
    pub draft: Draft,
    pub stage: Stage,
    /// The draft as it was last kept, and the revision that has.
    kept: Option<Draft>,
    revision: Option<u64>,
    /// The draft as of the last frame, and when it last changed.
    seen: Draft,
    changed: f64,
    /// Why it couldn't be kept.
    pub trouble: Option<Refusal>,
    /// The comp's revision last taken into the draft, and its nodes' names.
    taken: Option<u64>,
    names: BTreeMap<Id, String>,
    /// What of the comp a lesson can't hold: the draft has it as it was
    /// before.
    pub refused: Vec<Json>,
    /// What isn't taken along, and the words anyone can read.
    left: Vec<String>,
    words: Vec<String>,
    pub test: Test,
    /// What the checks measure at the start and at the answer.
    pub measures: checks::Measures,
    /// The check picked.
    pub check: Option<usize>,
    pub drawing: checks::Drawing,
    /// The field to bring into view.
    find: Option<String>,
    /// The tags as they are typed.
    tags: String,
    /// The editions exported before, and the one installed.
    before: Vec<Version>,
    pub help: help::Help,
}

/// The actions that make sense while a lesson is made: the graph's and the
/// viewer's. Files, workspaces, keys in time and Learn wait.
pub(crate) fn takes(a: Action) -> bool {
    use Action as A;
    !matches!(
        a,
        A::Save
            | A::SaveVersion
            | A::New
            | A::Open
            | A::Learn
            | A::Workspace(_)
            | A::Render
            | A::FocusViewer
            | A::FocusWorkArea
            | A::ViewGraph
            | A::ViewLayers
            | A::ViewSplit
            | A::Curves
            | A::SetKey
            | A::Ease
            | A::EaseIn
            | A::EaseOut
            | A::Group
            | A::ShowProperties
    )
}

fn list(v: &Json) -> Vec<Json> {
    v.as_array().cloned().unwrap_or_default()
}

fn words(v: &Json) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(Json::as_str).map(str::to_owned).collect()
}

/// Where in the form the field a trouble is about stands, from its path in
/// the draft or in the file.
fn place(at: &str) -> String {
    let at = at.strip_prefix("plan.").unwrap_or(at);
    let at = at.strip_prefix("about.").unwrap_or(at);
    match at {
        "comp.label" => "title".into(),
        "comp.summary" => "summary".into(),
        "hints" => "hints[0]".into(),
        a if a.starts_with("guide") => "ideas[0].text".into(),
        a if a.starts_with("comp") => "comp".into(),
        a if a.starts_with("solution") || a == "start" => "answer".into(),
        a => a.to_owned(),
    }
}

/// What the button that goes to `at` says.
fn way_to(at: &str) -> String {
    let at = place(at);
    let (name, rest) = at.split_once('[').unwrap_or((&at, ""));
    let (n, part) = rest.split_once(']').unwrap_or((rest, ""));
    let n = n.parse().map_or(1, |n: usize| n + 1);
    match (name, part) {
        ("ideas", ".title") => format!("Go to Idea {n}"),
        ("ideas", ".text") => format!("Go to Explanation {n}"),
        ("ideas", _) => "Go to Guide".into(),
        ("hints", _) => format!("Go to Hint {n}"),
        ("checks", _) if rest.is_empty() => "Go to Picture checks".into(),
        ("checks", _) => format!("Go to Check {n}"),
        ("comp", _) => "Go to The start".into(),
        ("answer", _) => "Go to The answer".into(),
        ("license", _) => "Go to Licence".into(),
        ("question", _) => "Go to Closing question".into(),
        ("version", _) => "Go to Edition".into(),
        ("title" | "summary" | "author" | "credits" | "minutes" | "task", _) => {
            format!("Go to {}", crate::props::humanize(name))
        }
        _ => "Go there".into(),
    }
}

impl Studio {
    /// Whether the draft is the very one that was tested, and passed.
    #[must_use]
    pub fn ready(&self) -> bool {
        matches!(&self.test, Test::Passed { draft, .. } if **draft == self.draft)
    }

    #[must_use]
    pub fn testing(&self) -> bool {
        matches!(self.test, Test::Running(_))
    }

    /// Whether all of it is kept.
    #[must_use]
    pub fn saved(&self) -> bool {
        self.kept.as_ref() == Some(&self.draft)
    }

    /// Goes to the field, or the check, a trouble is about.
    fn go(&mut self, at: &str) {
        let at = place(at);
        if let Some(i) = at.strip_prefix("checks[").and_then(|r| r.split(']').next()).and_then(|i| i.parse().ok()) {
            self.check = Some(i);
        }
        self.find = Some(at);
    }

    /// The draft's name for the window.
    fn title(&self) -> &str {
        let t = self.draft.title.trim();
        if t.is_empty() { "Untitled lesson" } else { t }
    }

    fn failed(&mut self, troubles: Vec<Json>) {
        self.test = Test::Failed { draft: Box::new(self.draft.clone()), troubles, lacks: false };
    }

    /// What is still to be given, kept up as it is given.
    fn lacking(&mut self) {
        let left: Vec<Json> = self.draft.lacks().iter().map(Trouble::json).collect();
        self.test = if left.is_empty() {
            Test::None
        } else {
            Test::Failed { draft: Box::new(self.draft.clone()), troubles: left, lacks: true }
        };
    }

    /// The start's and the answer's pictures, once there is a comp to make
    /// them of, shown in the first idea.
    fn begin_pictures(&mut self) {
        let node = self.draft.comp.as_ref().and_then(|c| c["view"][0].as_str()).map(str::to_owned);
        let Some(node) = node.filter(|_| self.draft.pictures.is_empty()) else { return };
        for (file, solved) in [("before.jpg", false), ("after.jpg", true)] {
            self.draft.pictures.push(DraftPicture { file: file.into(), node: node.clone(), solved });
        }
        if self.draft.ideas.is_empty() {
            self.draft.ideas.push(DraftIdea::default());
        }
        if self.draft.ideas.iter().all(|i| i.pictures.is_empty()) {
            self.draft.ideas[0].pictures = vec![
                DraftShown { file: "before.jpg".into(), caption: "The start".into() },
                DraftShown { file: "after.jpg".into(), caption: "The answer".into() },
            ];
        }
    }
}

impl App {
    /// Opens a draft in the Creator, with the artist's desk put aside.
    /// `revision` is none for one that isn't kept yet.
    pub fn open_studio(&mut self, draft: &Json, revision: Option<u64>) {
        if self.studio.is_some() {
            return;
        }
        let draft: Draft = match serde_json::from_value(draft.clone()) {
            Ok(d) => d,
            Err(e) => {
                self.library_refused("The draft can’t be opened", &format!("It doesn’t read: {e}."), None);
                return;
            }
        };
        let library = self.session.lesson_library();
        let exported = library.draft(&draft.id).map(|k| k.exported).unwrap_or_default();
        let here = library.find(&draft.id, None).ok().map(|p| p.version);
        let before = exported.iter().filter_map(|e| e.version.parse().ok()).chain(here).collect();
        let mut desk = self.fresh_desk();
        self.swap_desk(&mut desk);
        self.library.on = false;
        self.library.dialog = None;
        self.learn.guide = None;
        self.toasts.clear();
        self.studio = Some(Box::new(Studio {
            desk,
            tags: draft.tags.join(", "),
            stage: Stage::Start,
            kept: revision.map(|_| draft.clone()),
            revision,
            seen: draft.clone(),
            changed: 0.0,
            trouble: None,
            taken: None,
            names: BTreeMap::new(),
            refused: Vec::new(),
            left: Vec::new(),
            words: Vec::new(),
            test: Test::None,
            measures: checks::Measures::default(),
            check: if draft.checks.is_empty() { None } else { Some(0) },
            drawing: checks::Drawing::default(),
            find: None,
            before,
            help: help::Help::default(),
            draft,
        }));
        self.show_stage(Stage::Start);
    }

    /// Shows the start, the answer or the whole lesson.
    pub fn show_stage(&mut self, stage: Stage) {
        self.end_gesture();
        self.take_comp();
        let Some(s) = &mut self.studio else { return };
        if stage == Stage::Learner && !s.draft.lacks().is_empty() {
            s.lacking();
            return;
        }
        // An answer can't set what the start no longer has.
        if s.draft.comp.is_some() {
            let nodes = s.draft.nodes();
            s.draft.answer.retain(|a| nodes.contains(&a.node));
        }
        s.drawing = checks::Drawing::default();
        let request = json!({
            "cmd": "lesson.draft_open", "draft": s.draft,
            "answer": stage == Stage::Answer, "learn": stage == Stage::Learner,
        });
        match self.try_send(request) {
            Ok(r) => {
                let frame = r["lesson"]["frame"].as_f64().or(r["frame"].as_f64());
                self.frame = frame.unwrap_or(self.frame);
                self.learn.done.clear();
                if let Some(s) = &mut self.studio {
                    s.stage = stage;
                    (s.taken, s.refused) = (None, Vec::new());
                    s.names.clear();
                }
                self.graph.frame(Vec::new());
                self.take_comp();
            }
            Err(e) => {
                if let Some(s) = &mut self.studio {
                    s.failed(vec![json!({"message": e.text, "hint": e.hint})]);
                }
            }
        }
    }

    /// Takes the comp into the draft when it has changed: the start as it
    /// is, or what was changed for the answer.
    fn take_comp(&mut self) {
        let rev = self.session.rev();
        let dragging = self.session.in_transaction();
        let Some(s) = &mut self.studio else { return };
        if s.stage == Stage::Learner || dragging || s.taken == Some(rev) {
            return;
        }
        let first = s.taken.is_none();
        s.taken = Some(rev);
        let names: BTreeMap<Id, String> =
            self.session.comp().graph.nodes.iter().map(|(i, n)| (*i, n.name.clone())).collect();
        if s.stage == Stage::Start {
            for (id, name) in &names {
                if let Some(was) = s.names.get(id).filter(|w| *w != name) {
                    s.draft.rename(was, name);
                }
            }
        }
        s.names = names;
        let mut request = json!({"cmd": "lesson.capture"});
        if s.stage == Stage::Start {
            let frame = s.draft.comp.as_ref().and_then(|c| c["frame"].as_f64());
            request["frame"] = json!(frame.unwrap_or(self.frame.round()));
        } else {
            request["start"] = json!(s.draft.comp);
        }
        let reply = self.session.handle(request, "ui");
        let r = &reply["result"];
        let Some(s) = &mut self.studio else { return };
        if r["ok"] != json!(true) {
            let found = list(&r["troubles"]);
            s.refused = if found.is_empty() { vec![reply["error"].clone()] } else { found };
            return;
        }
        s.refused.clear();
        (s.left, s.words) = (words(&r["left"]), words(&r["words"]));
        // Opening it changes nothing: the draft holds what is shown.
        if first && s.draft.comp.is_some() {
            return;
        }
        if s.stage == Stage::Start {
            s.draft.comp = Some(r["comp"].clone());
            s.begin_pictures();
        } else if let Ok(answer) = serde_json::from_value(r["answer"].clone()) {
            s.draft.answer = answer;
        }
    }

    /// The lesson opens at the playhead's frame.
    fn start_here(&mut self) {
        let frame = json!(self.frame.round() as i64);
        if let Some(c) = self.studio.as_mut().and_then(|s| s.draft.comp.as_mut()) {
            c["frame"] = frame;
        }
    }

    /// Keeps the draft. Whether all of it is kept.
    pub(crate) fn save_draft(&mut self) -> bool {
        self.end_gesture();
        self.take_comp();
        let Some(s) = &self.studio else { return true };
        if s.saved() {
            return true;
        }
        let request = json!({"cmd": "lesson.draft_save", "draft": s.draft, "revision": s.revision});
        let done = self.try_send(request);
        let Some(s) = &mut self.studio else { return true };
        match done {
            Ok(r) => {
                // What was exported before becomes the next edition.
                if let Some(v) = r["draft"]["version"].as_str() {
                    v.clone_into(&mut s.draft.version);
                }
                if let Some(id) = r["draft"]["id"].as_str() {
                    id.clone_into(&mut s.draft.id);
                }
                s.revision = r["revision"].as_u64();
                s.seen = s.draft.clone();
                s.kept = Some(s.draft.clone());
                s.trouble = None;
                true
            }
            Err(mut e) => {
                let there = self.session.lesson_library().draft(&s.draft.id).ok().map(|k| k.revision);
                if there != s.revision {
                    e.text = match there {
                        Some(_) => "It was changed in another ProtoStar since you opened it.".into(),
                        None => "It was removed in another ProtoStar since you opened it.".into(),
                    };
                }
                s.trouble = Some(e);
                false
            }
        }
    }

    /// Leaves the Creator, with the draft kept, for the library over the
    /// artist's comp as it was. It stays when the draft can't be kept.
    pub fn close_studio(&mut self) {
        let blank = self.studio.as_ref().is_some_and(|s| s.blank());
        if blank || self.save_draft() {
            self.leave_studio();
        }
    }

    fn leave_studio(&mut self) {
        self.end_gesture();
        let Some(mut s) = self.studio.take() else { return };
        self.swap_desk(&mut s.desk);
        self.learn.guide = None;
        self.open_library(Some(format!("draft {}", s.draft.id)));
        self.library.shelf = Shelf::Drafts;
        self.refresh_learned();
    }

    /// Tries the whole lesson on its own, as whoever installs it will.
    pub fn test_lesson(&mut self) {
        // Kept first: that can make it the next edition.
        self.save_draft();
        let Ok(reader) = self.session.reader(None) else { return };
        let Some(s) = &mut self.studio else { return };
        // What the comp has that a lesson can't hold is said already.
        if !s.draft.lacks().is_empty() {
            s.lacking();
            return;
        }
        if !s.refused.is_empty() {
            return;
        }
        let (tx, answer) = channel();
        let stop = reader.stop();
        let request = json!({"cmd": "lesson.validate", "lesson": s.draft});
        std::thread::spawn(move || drop(tx.send(reader.handle(request))));
        s.test = Test::Running(Box::new(Running { draft: Box::new(s.draft.clone()), answer, stop }));
    }

    fn test_done(&mut self) {
        let Some(s) = &mut self.studio else { return };
        let Test::Running(run) = &mut s.test else { return };
        let v = match run.answer.try_recv() {
            Ok(v) => v,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => json!({"error": {"message": "The test ended without an answer."}}),
        };
        let draft = std::mem::take(&mut run.draft);
        let r = &v["result"];
        s.test = if r["ok"] == json!(true) {
            Test::Passed { draft, digest: r["lesson"]["digest"].as_str().unwrap_or_default().to_owned() }
        } else {
            let found = list(&r["troubles"]);
            let troubles = if found.is_empty() { vec![v["error"].clone()] } else { found };
            Test::Failed { draft, troubles, lacks: false }
        };
    }

    /// The lesson's title and edition, for its file's name.
    pub(crate) fn studio_title(&self) -> Option<(String, String)> {
        self.studio.as_ref().map(|s| (s.title().to_owned(), s.draft.version.clone()))
    }

    /// Writes the tested lesson to a file.
    pub(crate) fn export_lesson(&mut self, path: &Path) {
        if !self.save_draft() {
            return;
        }
        let Some(s) = &self.studio else { return };
        let Test::Passed { digest, .. } = &s.test else { return };
        let path = path.with_extension("pslesson").to_string_lossy().into_owned();
        let title = format!("{}, edition {}", s.title(), s.draft.version);
        let request = json!({"cmd": "lesson.export", "id": s.draft.id, "path": path, "digest": digest});
        match self.try_send(request) {
            Ok(_) => {
                self.library.dialog = Some(Dialog::Exported { path, title });
                if let Some(s) = &mut self.studio
                    && let Ok(v) = s.draft.version.parse()
                {
                    s.before.push(v);
                }
            }
            Err(e) => self.library_refused("The lesson wasn’t exported", &e.text, e.hint),
        }
    }

    // ---- Drawing --------------------------------------------------------

    /// The bar over the Creator.
    pub(crate) fn studio_bar(&mut self, ui: &mut Ui) {
        let Some(s) = &self.studio else { return };
        let (stage, ready, testing) = (s.stage, s.ready(), s.testing());
        let wide = ui.available_width() > 1180.0;
        let lacks = s.draft.lacks().len();
        let listed = matches!(s.test, Test::Failed { lacks: true, .. });
        let state = if s.trouble.is_some() {
            ("Not kept".to_owned(), token::ERROR)
        } else if ready {
            ("Ready to export".to_owned(), token::OK)
        } else {
            match lacks {
                0 => ("Test it next".to_owned(), token::MUTED),
                1 => ("1 issue".to_owned(), token::WARN),
                n => (format!("{n} issues"), token::WARN),
            }
        };
        let kept = if s.saved() { "The draft is kept on this computer." } else { "The draft is being kept." };
        let title = s.title().to_owned();
        let row = ui.available_rect_before_wrap();
        let w = if wide { 310.0 } else { 270.0 };
        let mut to = None;
        let (mut leave, mut test, mut export, mut stop, mut list) = (false, false, false, false, false);
        ui.horizontal_centered(|ui| {
            let tip = "Keeps the draft. Your comp is as you left it.";
            leave = ui.button("‹ Library").on_hover_text(tip).clicked();
            if wide {
                ui.label(RichText::new("Create lesson").color(token::MUTED));
            }
            let room = (row.center().x - w / 2.0 - 10.0 - ui.cursor().min.x).max(40.0);
            ui.allocate_ui_with_layout(vec2(room, 26.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.set_min_width(room);
                let name = egui::Label::new(RichText::new(title).family(theme::semibold())).truncate();
                ui.add(name).on_hover_text(kept);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // What comes next is the one that stands out, and a lesson
                // is sent only as it was tested.
                if ready {
                    let b = theme::main_button("Export lesson…");
                    export = ui.add(b).on_hover_text("Writes one file to send to learners.").clicked();
                }
                if testing {
                    stop = ui.button("Stop").clicked();
                    ui.spinner();
                } else {
                    let b = if ready { egui::Button::new("Test lesson") } else { theme::main_button("Test lesson") };
                    test = ui.add(b).on_hover_text("Tries its start, its answer and its checks.").clicked();
                }
                if lacks > 0 && s.trouble.is_none() {
                    let text = RichText::new(format!("{}   ", state.0)).color(state.1);
                    let tip = if listed { "Hide what is left to do" } else { "What is left to do before it is tested" };
                    let r = ui.add(egui::Button::new(text).frame_when_inactive(false)).on_hover_text(tip);
                    let at = egui::pos2(r.rect.right() - 12.0, r.rect.center().y);
                    crate::controls::caret(ui.painter(), at, state.1);
                    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, listed, &state.0));
                    list = r.clicked();
                } else if wide {
                    ui.label(RichText::new(state.0).color(state.1)).on_hover_text(kept);
                }
            });
        });
        // The stages, in the window's middle.
        let at = egui::Rect::from_center_size(row.center(), vec2(w, 30.0));
        let mut mid = ui.new_child(egui::UiBuilder::new().max_rect(at).id_salt("stages"));
        egui::Frame::new().fill(token::FIELD).corner_radius(6).inner_margin(3).show(&mut mid, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for s in Stage::ALL {
                    let b = egui::Button::selectable(stage == s, s.label()).min_size(vec2((w - 10.0) / 3.0, 24.0));
                    let r = ui.add(b).on_hover_text(s.about());
                    r.widget_info(|| {
                        let name = format!("{} stage", s.label());
                        egui::WidgetInfo::selected(egui::Role::Button, true, stage == s, name)
                    });
                    if r.clicked() {
                        to = Some(s);
                    }
                }
            });
        });
        // A click on the learner's again begins the lesson again.
        if let Some(s) = to.filter(|s| *s != stage || *s == Stage::Learner) {
            self.show_stage(s);
        }
        if test {
            self.test_lesson();
        }
        if let Some(s) = &mut self.studio {
            if stop || (list && listed) {
                s.test = Test::None;
            } else if list {
                s.lacking();
            }
        }
        if export {
            self.ask_for(PathFor::Export);
        }
        if leave {
            self.close_studio();
        }
    }

    /// The Creator, under its bar.
    pub(crate) fn studio_screen(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.test_done();
        self.take_comp();
        self.measure_checks(&ctx);
        self.help_goes_on();
        self.autosave(&ctx);
        let Some(s) = &self.studio else { return };
        let stage = s.stage;
        // A learner has every node.
        self.graph.lesson = stage != Stage::Learner;
        if s.testing() {
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
        }
        self.studio_band(ui);
        if self.studio.is_none() {
            return;
        }
        let w = ui.available_width();
        let gap = |left: i8, right: i8| {
            let margin = egui::Margin { left, right, top: 0, bottom: 6 };
            egui::Frame::new().fill(token::WINDOW).inner_margin(margin)
        };
        let above = egui::Frame::new().inner_margin(egui::Margin { top: 6, ..Default::default() });
        let pane = egui::Frame::new().fill(token::SURFACE_1).corner_radius(theme::RADIUS);
        let reading = self.learn.guide.is_some() || stage == Stage::Learner;
        egui::Panel::left("lesson form")
            .frame(gap(6, 0))
            .resizable(true)
            .show_separator_line(false)
            .default_size((w * 0.27).clamp(300.0, 480.0))
            .size_range(280.0..=620.0)
            .show(ui, |ui| {
                if reading {
                    self.learn_column(ui);
                } else {
                    pane.show(ui, |ui| {
                        ui.set_min_size(ui.available_size());
                        self.lesson_form(ui);
                    });
                }
            });
        let mut asks: Vec<Ask> = Vec::new();
        egui::Panel::right("lesson checks")
            .frame(gap(0, 6))
            .resizable(true)
            .show_separator_line(false)
            .default_size((w * 0.22).clamp(270.0, 400.0))
            .size_range(250.0..=520.0)
            .show(ui, |ui| {
                if stage != Stage::Learner {
                    let h = ui.available_height();
                    egui::Panel::bottom("picture checks")
                        .frame(above)
                        .resizable(true)
                        .show_separator_line(false)
                        .default_size(h * 0.6)
                        .size_range(160.0..=(h - 120.0).max(170.0))
                        .show(ui, |ui| {
                            pane.show(ui, |ui| {
                                ui.set_min_size(ui.available_size());
                                self.checks_panel(ui);
                            });
                        });
                }
                egui::CentralPanel::no_frame().show(ui, |ui| asks.extend(self.pane(ui, Pane::Properties)));
            });
        egui::CentralPanel::no_frame().frame(gap(6, 6)).show(ui, |ui| {
            let h = ui.available_height();
            egui::Panel::bottom("lesson graph")
                .frame(above)
                .resizable(true)
                .show_separator_line(false)
                .default_size(h * 0.42)
                .size_range(140.0..=(h - 160.0).max(150.0))
                .show(ui, |ui| asks.extend(self.pane(ui, Pane::Graph)));
            egui::CentralPanel::no_frame().show(ui, |ui| {
                asks.extend(self.pane(ui, Pane::Viewer));
                self.draw_checks(ui);
            });
        });
        self.answer(asks, &ctx);
        self.library_dialogs(&ctx);
        self.help_window(&ctx);
    }

    /// Keeps the draft once the author has rested a moment.
    fn autosave(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let Some(s) = &mut self.studio else { return };
        if s.draft != s.seen {
            s.seen = s.draft.clone();
            s.changed = now;
        }
        if s.saved() || s.trouble.is_some() || s.blank() {
            return;
        }
        let left = s.changed + REST - now;
        if left <= 0.0 && !self.session.in_transaction() {
            self.save_draft();
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(left.max(0.05)));
        }
    }

    /// What stands in the way, over the panes: a draft that can't be kept,
    /// what of the comp can't be in a lesson, and what the test found.
    fn studio_band(&mut self, ui: &mut Ui) {
        let Some(s) = &mut self.studio else { return };
        if matches!(&s.test, Test::Failed { draft, lacks: true, .. } if **draft != s.draft) {
            s.lacking();
        }
        let empty = s.draft.comp.is_none() && self.session.comp().graph.nodes.is_empty();
        let refused = if empty { Vec::new() } else { s.refused.clone() };
        let trouble = s.trouble.clone();
        let found = match &s.test {
            Test::Failed { troubles, draft, .. } => Some((troubles.clone(), **draft != s.draft)),
            _ => None,
        };
        if trouble.is_none() && found.is_none() && refused.is_empty() {
            return;
        }
        let (mut keep, mut other, mut leave, mut close, mut go) = (false, false, false, false, None);
        let margin = egui::Margin { left: 6, right: 6, top: 0, bottom: 6 };
        let frame = egui::Frame::new().fill(token::WINDOW).inner_margin(margin);
        let heading = |ui: &mut Ui, text: &str, ink: Color32| {
            ui.label(RichText::new(text).family(theme::semibold()).color(ink));
        };
        egui::Panel::top("lesson troubles").frame(frame).show_separator_line(false).show(ui, |ui| {
            let frame = egui::Frame::new().fill(token::SURFACE_1).corner_radius(theme::RADIUS).inner_margin(12);
            frame.show(ui, |ui| {
                ui.set_width(ui.available_width());
                if let Some(t) = &trouble {
                    heading(ui, "The draft isn’t kept", token::ERROR);
                    ui.label(&t.text);
                    ui.horizontal(|ui| {
                        keep = ui.button("Keep mine").on_hover_text("In place of the one that is there.").clicked();
                        other = ui.button("Use the other").on_hover_text("Opens the draft as it is kept.").clicked();
                        leave = ui.button("Leave without keeping").clicked();
                    });
                }
                if !refused.is_empty() {
                    heading(ui, "This isn’t in the lesson yet", token::WARN);
                    reasons(ui, "refused", &refused, &mut None);
                }
                if let Some((troubles, old)) = &found {
                    ui.horizontal(|ui| {
                        let text = if *old { "What the last test found" } else { "Before it can be shared" };
                        heading(ui, text, token::WARN);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            close = ui.button("Hide").clicked();
                        });
                    });
                    reasons(ui, "found", troubles, &mut go);
                }
            });
        });
        let Some(s) = &mut self.studio else { return };
        if close {
            s.test = Test::None;
        }
        if let Some(at) = &go {
            s.go(at);
        }
        let (id, learner) = (s.draft.id.clone(), s.stage == Stage::Learner);
        if keep {
            let now = self.session.lesson_library().draft(&id).ok().map(|k| k.revision);
            if let Some(s) = &mut self.studio {
                (s.revision, s.kept, s.trouble) = (now, None, None);
            }
            self.save_draft();
        } else if other {
            match self.try_send(json!({"cmd": "lesson.draft_get", "id": id})) {
                Ok(r) => {
                    self.leave_studio();
                    self.open_studio(&r["draft"], r["revision"].as_u64());
                }
                Err(e) => self.toasts.push(Toast { text: e.text, hint: e.hint, colour: token::ERROR, recovered: 0 }),
            }
        } else if leave {
            self.leave_studio();
        } else if go.is_some() && learner {
            self.show_stage(Stage::Start);
        }
    }
}

impl Studio {
    /// A new one with nothing in it yet.
    fn blank(&self) -> bool {
        self.revision.is_none() && self.draft.comp.is_none() && self.draft.title.trim().is_empty()
    }
}

/// Every reason, each with a way to what it is about.
fn reasons(ui: &mut Ui, id: &str, troubles: &[Json], go: &mut Option<String>) {
    let each = |ui: &mut Ui| {
        for t in troubles {
            ui.horizontal(|ui| {
                let at = t["at"].as_str().unwrap_or_default();
                let shows = !at.is_empty() && id == "found";
                if shows {
                    let b = egui::Button::new(way_to(at)).min_size(vec2(150.0, 0.0));
                    if ui.add(b).clicked() {
                        *go = Some(at.to_owned());
                    }
                }
                if !shows {
                    ui.label(RichText::new("•").color(token::WARN));
                }
                let mut text = t["message"].as_str().unwrap_or("It was refused.").to_owned();
                if let Some(h) = t["hint"].as_str() {
                    text = format!("{text} {h}");
                }
                ui.add(egui::Label::new(text).wrap());
            });
        }
    };
    egui::ScrollArea::vertical().id_salt(id).max_height(130.0).auto_shrink([false, true]).show(ui, each);
}

/// A heading of the form: its number, and what it is.
fn part(ui: &mut Ui, n: &str, title: &str) {
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(n).font(theme::mono()).color(token::ACCENT));
        ui.label(RichText::new(title).font(theme::bold(15.0)));
    });
}

/// A small card in a pane.
fn card<R>(ui: &mut Ui, edge: Color32, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, edge))
        .corner_radius(theme::RADIUS)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}
