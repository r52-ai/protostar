// SPDX-License-Identifier: MIT OR Apache-2.0
//! The Creator's form: the lesson's words and details, as fields. The guide
//! is written from them, so its author sees no markup.

use egui::{RichText, Ui};
use protostar_commands::lessons::LESSONS;
use protostar_commands::library::draft::{DraftIdea, DraftPicture, DraftShown, may_remix};
use protostar_commands::library::package::{CATEGORIES, LEVELS, MAX_HINTS, MAX_PICTURES};
use protostar_commands::library::{Draft, Version};
use serde_json::{Value as Json, json};

use super::{Stage, Studio, card, notice, part, quiet};
use crate::app::App;
use crate::library::title_case;
use crate::theme::{self, token};

/// The licences offered, and what each lets others do.
const LICENCES: [(&str, &str); 6] = [
    ("CC-BY-4.0", "Others may share and change it, and must credit you."),
    ("CC-BY-SA-4.0", "The same, and what they make from it stays under this licence."),
    ("CC-BY-NC-4.0", "Others may share and change it with credit, but not sell it."),
    ("CC0-1.0", "Anyone may do anything with it, without credit."),
    ("CC-BY-ND-4.0", "Others may share it with credit, but not change it."),
    ("All rights reserved", "Only those you give it to may use it, as it is."),
];

/// A field for words.
#[derive(Clone, Copy)]
pub(super) struct Field<'a> {
    /// Where it is in the draft, such as `hints[0]`.
    pub at: &'a str,
    pub label: &'a str,
    pub hint: &'a str,
    pub rows: usize,
    pub most: usize,
    /// It can have several paragraphs.
    pub lines: bool,
    /// It can name nodes, and the assistant can write it.
    pub speaks: bool,
}

impl<'a> Field<'a> {
    /// A line of plain words.
    fn line(at: &'a str, label: &'a str, hint: &'a str, most: usize) -> Self {
        Self { at, label, hint, rows: 1, most, lines: false, speaks: false }
    }

    /// A sentence or more to the learner.
    pub fn speech(at: &'a str, label: &'a str, hint: &'a str, rows: usize, most: usize) -> Self {
        Self { at, label, hint, rows, most, lines: false, speaks: true }
    }

    fn paragraphs(self) -> Self {
        Self { lines: true, ..self }
    }
}

/// What a field's buttons ask for: the field to write, and its name.
pub(super) type Wants = Option<(String, String)>;

/// Draws a field over one of the studio's draft's texts.
macro_rules! over {
    ($s:expr, $ui:expr, $wants:expr, $f:expr, $($place:tt)+) => {{
        let mut v = std::mem::take(&mut $s.$($place)+);
        $s.field($ui, &$f, &mut v, $wants);
        $s.$($place)+ = v;
    }};
}

impl Studio {
    /// Draws a field.
    pub(super) fn field(&mut self, ui: &mut Ui, f: &Field<'_>, value: &mut String, wants: &mut Wants) {
        let id = egui::Id::unique(("lesson field", f.at));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(f.label).color(token::MUTED));
            let n = value.chars().count();
            if n * 10 > f.most * 8 {
                let ink = if n > f.most { token::ERROR } else { token::MUTED };
                ui.label(RichText::new(format!("{n} of {}", f.most)).small().color(ink));
            }
            if !f.speaks {
                return;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let nodes = self.draft.nodes();
                if !nodes.is_empty() {
                    let r = ui.menu_button(RichText::new("+ Node").small(), |ui| {
                        for n in &nodes {
                            if ui.button(n).clicked() {
                                insert(ui, id, value, &format!("`{n}`"));
                                ui.close();
                            }
                        }
                    });
                    r.response.on_hover_text("Names a node. A learner can click the name to find it.");
                }
                let tip = "Asks the assistant to write this. You see what it costs before it is asked, and what it \
                           wrote before it is used.";
                let b = egui::Button::new(RichText::new("Suggest").small().color(token::STAGED)).frame(false);
                if ui.add(b).on_hover_text(tip).clicked() {
                    *wants = Some((f.at.to_owned(), f.label.to_owned()));
                }
            });
        });
        let edit = if f.lines || f.rows > 1 {
            egui::TextEdit::multiline(value).desired_rows(f.rows)
        } else {
            egui::TextEdit::singleline(value)
        };
        let edit = edit.id(id).hint_text(f.hint).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(8, 5));
        let r = ui.add(edit).accessible_name(f.label);
        if !f.lines && value.contains(['\n', '\r']) {
            *value = value.split(['\n', '\r']).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
        }
        if self.find.as_deref() == Some(f.at) {
            self.find = None;
            r.request_focus();
            r.scroll_to_me(Some(egui::Align::Center));
        }
    }

    /// Brings a part that isn't a field into view, when it is looked for.
    fn found(&mut self, ui: &Ui, at: &str) {
        if self.find.as_deref() == Some(at) {
            self.find = None;
            ui.scroll_to_cursor(Some(egui::Align::Center));
        }
    }
}

/// Puts `text` where the field's cursor is, or at its end.
fn insert(ui: &Ui, id: egui::Id, value: &mut String, text: &str) {
    let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
    let n = value.chars().count();
    let at = state.cursor.char_range().map_or(n, |r| r.primary.index.0.min(n));
    let byte = value.char_indices().nth(at).map_or(value.len(), |(b, _)| b);
    let space = byte > 0 && !value[..byte].ends_with(char::is_whitespace);
    let text = if space { format!(" {text}") } else { text.to_owned() };
    value.insert_str(byte, &text);
    let after = egui::text::CCursor::new(at + text.chars().count());
    state.cursor.set_char_range(Some(egui::text::CCursorRange::one(after)));
    state.store(ui.ctx(), id);
    ui.memory_mut(|m| m.request_focus(id));
}

/// A choice out of some words, or none.
fn choice(ui: &mut Ui, name: &str, value: &mut String, all: &[&str]) {
    let now = if value.is_empty() { "Not said".to_owned() } else { title_case(value) };
    crate::controls::select(ui, name, name, now, 180.0, |ui| {
        ui.selectable_value(value, String::new(), "Not said");
        for a in all {
            ui.selectable_value(value, (*a).to_owned(), title_case(a));
        }
    });
}

fn label(ui: &mut Ui, text: &str) {
    theme::label_cell(ui, RichText::new(text).color(token::MUTED), 86.0);
}

/// A setting's value, in short.
fn shown(v: &Json) -> String {
    match v {
        Json::Number(n) => n.as_f64().map_or_else(|| n.to_string(), |x| format!("{}", (x * 1000.0).round() / 1000.0)),
        Json::String(s) => format!("“{s}”"),
        Json::Array(a) => a.iter().map(shown).collect::<Vec<_>>().join(", "),
        Json::Bool(b) => (if *b { "on" } else { "off" }).to_owned(),
        other => other.to_string(),
    }
}

/// What a step of the answer changes, in words.
fn step(d: &Draft, i: usize) -> String {
    let a = &d.answer[i];
    let nodes = d.comp.as_ref().and_then(|c| c["nodes"].as_array());
    let node = nodes.into_iter().flatten().find(|n| n["name"] == json!(a.node));
    let was = match node.map(|n| &n["params"][&a.param]) {
        Some(Json::Null) | None => "as it comes".to_owned(),
        Some(v) => shown(v),
    };
    format!("{}: {was} → {}", crate::props::humanize(&a.param), shown(&json!(a.value)))
}

impl App {
    /// The form, in its pane.
    pub(super) fn lesson_form(&mut self, ui: &mut Ui) {
        // Taken out, so that its fields can be drawn over it.
        let Some(mut s) = self.studio.take() else { return };
        let mut wants: Wants = None;
        let (mut to, mut here) = (None, false);
        egui::ScrollArea::vertical().id_salt("lesson form").auto_shrink(false).show(ui, |ui| {
            let margin = egui::Margin { left: 14, right: 16, top: 4, bottom: 18 };
            egui::Frame::new().inner_margin(margin).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                s.details(ui, &mut wants);
                part(ui, "02", "Exercise");
                self.exercise_part(ui, &mut s, &mut to, &mut here);
                s.guide(ui, &mut wants);
                s.practice(ui, &mut wants);
                self.sharing(ui, &mut s);
            });
        });
        self.studio = Some(s);
        if here {
            self.start_here();
        }
        if let Some(stage) = to {
            self.show_stage(stage);
        }
        if let Some((at, label)) = wants {
            self.ask_help(&at, &label, &ui.ctx().clone());
        }
    }

    /// The start and the answer, and what each holds.
    fn exercise_part(&mut self, ui: &mut Ui, s: &mut Studio, to: &mut Option<Stage>, here: &mut bool) {
        s.found(ui, "comp");
        let nodes = s.draft.nodes();
        let back = egui::Layout::right_to_left(egui::Align::Center);
        card(ui, if s.stage == Stage::Start { token::ACCENT } else { token::LINE }, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("The start").family(theme::semibold()));
                ui.with_layout(back, |ui| {
                    if s.stage == Stage::Start {
                        ui.label(RichText::new("● Recording").color(token::ACCENT));
                    } else if ui.button("Change the start").clicked() {
                        *to = Some(Stage::Start);
                    }
                });
            });
            if nodes.is_empty() {
                quiet(ui, "Build what the learner begins with: press Tab over the graph, or use the shelf above it.");
                return;
            }
            quiet(ui, format!("{}. It is taken as you build it.", nodes.join(", ")));
            if let Some(f) = s.draft.comp.as_ref().and_then(|c| c["frame"].as_i64()) {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("It opens at frame {f}.")).color(token::MUTED));
                    let now = self.frame.round();
                    if s.stage == Stage::Start
                        && (now - f as f64).abs() > 0.5
                        && ui.small_button(format!("Open at {now}")).clicked()
                    {
                        *here = true;
                    }
                });
            }
            if !s.words.is_empty() {
                egui::CollapsingHeader::new("What goes into the file").id_salt("travels").show(ui, |ui| {
                    quiet(ui, "The nodes, their settings and wires. Anyone who has the file can read these words:");
                    ui.add(egui::Label::new(s.words.join(" · ")).wrap());
                    for l in &s.left {
                        quiet(ui, format!("Left out: {l}"));
                    }
                    quiet(ui, "No file paths, history, chats or keys go in.");
                });
            }
        });
        s.found(ui, "answer");
        card(ui, if s.stage == Stage::Answer { token::ACCENT } else { token::LINE }, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("The answer").family(theme::semibold()));
                ui.with_layout(back, |ui| {
                    if s.stage == Stage::Answer {
                        ui.label(RichText::new("● Recording").color(token::ACCENT));
                    } else {
                        let text = if s.draft.answer.is_empty() { "Record the answer" } else { "Change the answer" };
                        if ui.add_enabled(!nodes.is_empty(), egui::Button::new(text)).clicked() {
                            *to = Some(Stage::Answer);
                        }
                    }
                });
            });
            if s.draft.answer.is_empty() {
                let text = if s.stage == Stage::Answer {
                    "Do the task: change settings in Properties or on the nodes."
                } else {
                    "Do the task yourself on a copy of the start. The settings you change are the answer."
                };
                quiet(ui, text);
            }
            let mut gone = None;
            for i in 0..s.draft.answer.len() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&s.draft.answer[i].node).font(theme::mono()).color(token::ACCENT));
                    ui.label(step(&s.draft, i));
                    let tip = "Leave this out of the answer";
                    if s.stage != Stage::Answer && ui.small_button("×").on_hover_text(tip).clicked() {
                        gone = Some(i);
                    }
                });
            }
            if let Some(i) = gone {
                s.draft.answer.remove(i);
            }
        });
    }

    /// Who made it, under what licence, and for whom.
    fn sharing(&mut self, ui: &mut Ui, s: &mut Studio) {
        part(ui, "05", "Sharing");
        let wants = &mut None;
        over!(s, ui, wants, Field::line("author", "Author", "Your name, or the name you go by", 80), draft.author);
        ui.add_space(4.0);
        s.found(ui, "license");
        ui.horizontal(|ui| {
            label(ui, "Licence");
            let now = if s.draft.license.is_empty() { "Choose one" } else { &s.draft.license }.to_owned();
            crate::controls::select(ui, "licence", "Licence", now, 180.0, |ui| {
                for (l, about) in LICENCES {
                    ui.selectable_value(&mut s.draft.license, l.to_owned(), l).on_hover_text(about);
                }
            });
        });
        if let Some((_, about)) = LICENCES.iter().find(|(l, _)| *l == s.draft.license) {
            quiet(ui, *about);
        }
        if let Some(b) = &s.draft.based_on {
            let from = b.license.to_uppercase();
            if from.contains("-SA") && s.draft.license != b.license {
                notice(ui, &format!("What it is made from is {}: yours must be too.", b.license), token::WARN);
            } else if from.contains("-NC") && !s.draft.license.contains("-NC") {
                notice(ui, &format!("What it is made from is {}: it may not be sold.", b.license), token::WARN);
            }
        }
        if !s.draft.license.is_empty() && !may_remix(&s.draft.license) {
            quiet(ui, "ProtoStar won’t offer to remix it.");
        }
        let hint = "Where it comes from. If all of it is yours, say that.";
        let f = Field { rows: 2, ..Field::line("credits", "Credits", hint, 1000).paragraphs() };
        over!(s, ui, wants, f, draft.credits);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            label(ui, "Topic");
            choice(ui, "Topic", &mut s.draft.category, &CATEGORIES);
        });
        ui.horizontal(|ui| {
            label(ui, "Level");
            choice(ui, "Level", &mut s.draft.difficulty, &LEVELS);
        });
        ui.horizontal(|ui| {
            label(ui, "Language");
            let r = ui.add(egui::TextEdit::singleline(&mut s.draft.language).hint_text("en").desired_width(60.0));
            r.accessible_name("Language").on_hover_text("Its code, such as en, es or pt-BR.");
        });
        ui.horizontal(|ui| {
            label(ui, "Tags");
            let edit = egui::TextEdit::singleline(&mut s.tags).hint_text("glow, light").desired_width(f32::INFINITY);
            let r = ui.add(edit);
            if r.changed() {
                let all = s.tags.split(',').map(str::trim).filter(|t| !t.is_empty());
                s.draft.tags = all.take(8).map(|t| t.chars().take(30).collect()).collect();
            }
            r.accessible_name("Tags");
        });
        self.prerequisites(ui, s);
        s.edition(ui);
    }

    /// The lessons better done first.
    fn prerequisites(&mut self, ui: &mut Ui, s: &mut Studio) {
        let all = self.session.lesson_library().catalogue();
        let built_in = LESSONS.iter().filter_map(|l| Some((l.id.to_owned(), l.plan().ok()?.comp.label)));
        let sent = all.installed.iter().map(|i| (i.package.id.clone(), i.package.title().to_owned()));
        let all: Vec<(String, String)> = built_in.chain(sent).filter(|(id, _)| *id != s.draft.id).collect();
        ui.horizontal_wrapped(|ui| {
            label(ui, "Better after");
            s.draft.after.retain(|id| {
                let title = all.iter().find(|(i, _)| i == id).map_or(id.as_str(), |(_, t)| t);
                !ui.button(format!("{title}  ×")).on_hover_text("Take it off").clicked()
            });
            if s.draft.after.len() < 16 {
                ui.menu_button("+ Lesson", |ui| {
                    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        let left: Vec<_> = all.iter().filter(|(id, _)| !s.draft.after.contains(id)).collect();
                        for (id, title) in left {
                            if ui.button(title).clicked() {
                                s.draft.after.push(id.clone());
                                ui.close();
                            }
                        }
                    });
                });
            }
        });
    }
}

impl Studio {
    fn details(&mut self, ui: &mut Ui, wants: &mut Wants) {
        part(ui, "01", "Lesson");
        over!(self, ui, wants, Field::line("title", "Title", "What it is called", 80), draft.title);
        let f = Field::speech("summary", "What the learner will do", "In a sentence", 2, 300);
        over!(self, ui, wants, f, draft.summary);
        ui.add_space(4.0);
        self.found(ui, "minutes");
        ui.horizontal(|ui| {
            label(ui, "Takes about");
            let r = ui.add(egui::DragValue::new(&mut self.draft.minutes).range(0..=600).suffix(" min"));
            r.accessible_name("Minutes");
        });
    }

    fn guide(&mut self, ui: &mut Ui, wants: &mut Wants) {
        part(ui, "03", "Guide");
        self.found(ui, "ideas");
        quiet(ui, "Explain what the learner needs to know. Each idea is a page of its own.");
        let mut gone = None;
        let mut ideas = std::mem::take(&mut self.draft.ideas);
        let many = ideas.len() > 1;
        for (i, idea) in ideas.iter_mut().enumerate() {
            let (a, b) = (format!("ideas[{i}].title"), format!("ideas[{i}].text"));
            let (head, body) = (format!("Idea {}", i + 1), format!("Explanation {}", i + 1));
            ui.push_id(("idea", i), |ui| {
                card(ui, token::LINE, |ui| {
                    self.field(ui, &Field::line(&a, &head, "Its heading", 80), &mut idea.title, wants);
                    let hint = "A few sentences. Leave an empty line between paragraphs.";
                    let f = Field::speech(&b, &body, hint, 4, 4000).paragraphs();
                    self.field(ui, &f, &mut idea.text, wants);
                    self.shown_pictures(ui, idea);
                    if many && ui.small_button("Remove this idea").clicked() {
                        gone = Some(i);
                    }
                });
            });
        }
        if let Some(i) = gone {
            ideas.remove(i);
        }
        if ideas.len() < 12 && ui.button("+ Idea").clicked() {
            ideas.push(DraftIdea::default());
        }
        self.draft.ideas = ideas;
        self.pictures(ui);
    }

    /// Which of the lesson's pictures an idea shows, and what it says under
    /// each.
    fn shown_pictures(&self, ui: &mut Ui, idea: &mut DraftIdea) {
        for p in &self.draft.pictures {
            ui.horizontal(|ui| {
                let at = idea.pictures.iter().position(|s| s.file == p.file);
                let mut on = at.is_some();
                let name = format!("{} of {}", if p.solved { "Answer" } else { "Start" }, p.node);
                if ui.checkbox(&mut on, name).on_hover_text("Show this picture here").changed() {
                    if let Some(i) = at {
                        idea.pictures.remove(i);
                    } else {
                        let caption = if p.solved { "The answer" } else { "The start" };
                        idea.pictures.push(DraftShown { file: p.file.clone(), caption: caption.into() });
                    }
                }
                if let Some(s) = idea.pictures.iter_mut().find(|s| s.file == p.file) {
                    let edit = egui::TextEdit::singleline(&mut s.caption).hint_text("Caption");
                    ui.add(edit.desired_width(f32::INFINITY)).accessible_name("Caption");
                }
            });
        }
    }

    /// The pictures ProtoStar makes of the start and of the answer.
    fn pictures(&mut self, ui: &mut Ui) {
        let nodes = self.draft.nodes();
        if nodes.is_empty() {
            return;
        }
        let head = egui::CollapsingHeader::new(format!("Pictures ({})", self.draft.pictures.len()));
        head.id_salt("pictures").show(ui, |ui| {
            quiet(ui, "They are rendered from the lesson’s own nodes when it opens, so the file holds none.");
            let mut gone = None;
            for (i, p) in self.draft.pictures.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    let now = if p.solved { "The answer" } else { "The start" };
                    crate::controls::select(ui, ("picture of", i), "Picture of", now, 95.0, |ui| {
                        ui.selectable_value(&mut p.solved, false, "The start");
                        ui.selectable_value(&mut p.solved, true, "The answer");
                    });
                    ui.label(RichText::new("from").color(token::MUTED));
                    node_box(ui, &format!("picture node {i}"), &mut p.node, &nodes);
                    if ui.small_button("×").on_hover_text("Remove this picture").clicked() {
                        gone = Some(i);
                    }
                });
            }
            if let Some(i) = gone {
                let p = self.draft.pictures.remove(i);
                self.draft.ideas.iter_mut().for_each(|x| x.pictures.retain(|s| s.file != p.file));
            }
            if self.draft.pictures.len() < MAX_PICTURES && ui.button("+ Picture").clicked() {
                let free = |n: &usize| !self.draft.pictures.iter().any(|p| p.file == format!("picture-{n}.jpg"));
                let file = format!("picture-{}.jpg", (1..).find(free).unwrap_or(1));
                let view = self.draft.comp.as_ref().and_then(|c| c["view"][0].as_str());
                let node = view.unwrap_or(&nodes[0]).to_owned();
                self.draft.pictures.push(DraftPicture { file, node, solved: false });
            }
        });
    }

    fn practice(&mut self, ui: &mut Ui, wants: &mut Wants) {
        part(ui, "04", "Practice");
        let hint = "What to change, and how it should look when it is right";
        over!(self, ui, wants, Field::speech("task", "Task", hint, 3, 1000), draft.task);
        let mut hints = std::mem::take(&mut self.draft.hints);
        if hints.is_empty() {
            hints.push(String::new());
        }
        let mut gone = None;
        let many = hints.len() > 1;
        for (i, h) in hints.iter_mut().enumerate() {
            let (at, label) = (format!("hints[{i}]"), format!("Hint {}", i + 1));
            let hint = if i == 0 { "Where to look" } else { "A little more help than the one before" };
            self.field(ui, &Field::speech(&at, &label, hint, 2, 400), h, wants);
            if many && ui.small_button("Remove this hint").clicked() {
                gone = Some(i);
            }
        }
        if let Some(i) = gone {
            hints.remove(i);
        }
        if hints.len() < MAX_HINTS && ui.button("+ Hint").on_hover_text("They show one at a time.").clicked() {
            hints.push(String::new());
        }
        // One left empty isn't one.
        if hints.len() == 1 && hints[0].is_empty() {
            hints.clear();
        }
        self.draft.hints = hints;
        let hint = "Something to think about afterwards";
        let f = Field::speech("question", "Closing question", hint, 2, 2000).paragraphs();
        over!(self, ui, wants, f, draft.question);
        let hint = "What these nodes are called in other apps. Leave it empty if you like.";
        let f = Field::speech("others", "In other apps", hint, 2, 2000).paragraphs();
        over!(self, ui, wants, f, draft.others);
    }

    /// The edition the file will be.
    fn edition(&mut self, ui: &mut Ui) {
        ui.add_space(6.0);
        self.found(ui, "version");
        let last = self.before.iter().max().copied();
        ui.horizontal(|ui| {
            label(ui, "Edition");
            let Some(Version([a, b, c])) = last else {
                ui.label(format!("{}, its first", self.draft.version));
                return;
            };
            let may = [
                (Version([a, b, c + 1]), "Corrections"),
                (Version([a, b + 1, 0]), "New material"),
                (Version([a + 1, 0, 0]), "Another exercise"),
            ];
            let now = self.draft.version.clone();
            crate::controls::select(ui, "edition", "Edition", now, 180.0, |ui| {
                for (v, what) in may {
                    ui.selectable_value(&mut self.draft.version, v.to_string(), format!("{v}  {what}"));
                }
            });
        });
        if let Some(last) = last {
            let text = if last.to_string() == self.draft.version {
                format!("You have shared {last}. Your next change makes a new edition.")
            } else {
                format!("Who has {last} is offered this one as an update.")
            };
            quiet(ui, text);
        }
    }
}

/// One of the comp's nodes.
pub(super) fn node_box(ui: &mut Ui, id: &str, value: &mut String, nodes: &[String]) {
    let text = if value.is_empty() { "Choose a node" } else { value.as_str() };
    let text = RichText::new(text).font(theme::mono());
    let text = if nodes.contains(value) { text } else { text.color(token::WARN) };
    crate::controls::select(ui, id, id, text, 130.0, |ui| {
        for n in nodes {
            ui.selectable_value(value, n.clone(), n);
        }
    });
}

/// The text of the draft's field `at`.
pub(super) fn text_at<'a>(d: &'a mut Draft, at: &str) -> Option<&'a mut String> {
    let inner = |k: &str| at.strip_prefix(k)?.split(']').next()?.parse::<usize>().ok();
    match at {
        "title" => return Some(&mut d.title),
        "summary" => return Some(&mut d.summary),
        "task" => return Some(&mut d.task),
        "question" => return Some(&mut d.question),
        "others" => return Some(&mut d.others),
        _ => {}
    }
    if let Some(i) = inner("ideas[") {
        let idea = d.ideas.get_mut(i)?;
        return Some(if at.ends_with("title") { &mut idea.title } else { &mut idea.text });
    }
    if let Some(i) = inner("hints[") {
        // The form shows a first hint before there is one.
        if i == 0 && d.hints.is_empty() {
            d.hints.push(String::new());
        }
        return d.hints.get_mut(i);
    }
    let c = d.checks.get_mut(inner("checks[")?)?;
    Some(if at.ends_with("label") { &mut c.label } else { &mut c.hint })
}
