// SPDX-License-Identifier: MIT OR Apache-2.0
//! The open lesson: what it says, how far the learner is, and what
//! `lesson.check` says of their picture. Learn mode shows it.

use std::path::{Path, PathBuf};

use egui::Ui;
use protostar_commands::lessons::{LESSONS, Plan};
use protostar_commands::library::Edition;
use protostar_graph::{Id, Source};
use serde_json::{Value as Json, json};

use crate::app::{App, Toast};
use crate::theme::token;

/// The lesson whose comp is open.
#[derive(Clone, Debug)]
pub struct Open {
    pub id: String,
    /// The edition that is open, whatever the library has by now.
    pub edition: Edition,
    /// The edition the learner completed before this one, when they haven't
    /// this one.
    pub done_before: Option<String>,
    pub plan: Plan,
    /// Its text, a page at a time.
    pub pages: Vec<crate::learn::Page>,
    /// The page shown.
    pub page: usize,
    /// How many of its hints have been asked for.
    pub hints: usize,
    /// Where to read it, if the book is here.
    pub book: Option<PathBuf>,
    /// The last check's answer.
    pub checked: Option<Json>,
    /// The comp's revision it was an answer about.
    pub checked_at: u64,
}

impl Open {
    /// The wire its answer makes between two nodes that are there, until it
    /// is made.
    pub(crate) fn wire(&self, g: &protostar_graph::Graph) -> Option<(Source, Id, String)> {
        let id = |name: &str| g.nodes.iter().find(|(_, n)| n.name == name).map(|(i, _)| *i);
        self.plan.solution.iter().filter(|r| r["cmd"] == json!("node.connect")).find_map(|r| {
            let source = r["source"].as_str()?;
            let (from, port) = source.split_once('.').unwrap_or((source, "out"));
            let (from, node) = (Source { node: id(from)?, port: port.to_owned() }, id(r["node"].as_str()?)?);
            let input = r["input"].as_str().unwrap_or("in");
            let made = g.nodes[&node].inputs.get(input).and_then(Option::as_ref) == Some(&from);
            (!made).then(|| (from, node, input.to_owned()))
        })
    }

    /// The names in backticks on the page shown, with the task's and its
    /// hints' on the page that sets it.
    fn named(&self) -> Vec<String> {
        use crate::learn::{Block, Span, spans};
        fn of(blocks: &[Block], out: &mut Vec<Span>) {
            for b in blocks {
                match b {
                    Block::Para(s) => out.extend(s.iter().cloned()),
                    Block::Items { items, .. } => out.extend(items.iter().flatten().cloned()),
                    Block::Aside(_, inner) => of(inner, out),
                    Block::Pictures(_) | Block::Pre(_) | Block::Head(_) => {}
                }
            }
        }
        let Some(page) = self.pages.get(self.page) else { return Vec::new() };
        let mut all = Vec::new();
        of(&page.blocks, &mut all);
        if page.task {
            all.extend(spans(&self.plan.task));
            all.extend(self.plan.hints.iter().flat_map(|h| spans(h)));
        }
        all.into_iter().filter_map(|s| if let Span::Code(c) = s { Some(c) } else { None }).collect()
    }
}

/// File, Open a lesson: the built-in one picked. The library has them all.
pub(crate) fn menu(ui: &mut Ui) -> Option<&'static str> {
    let mut picked = None;
    ui.menu_button("Open a lesson", |ui| {
        for (i, l) in LESSONS.iter().enumerate() {
            let Ok(p) = l.plan() else { continue };
            let text = format!("{}. {}", i + 1, p.comp.label);
            let about = format!("{} About {} minutes.", p.comp.summary, p.minutes);
            if ui.button(text).on_hover_text(about).clicked() {
                picked = Some(l.id);
            }
        }
    });
    picked
}

/// The lessons as a book: `lessons.html` beside the installed app, or
/// `lessons/book.html` in the source tree it was built in.
pub(crate) fn book() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let installed = exe.with_file_name("lessons.html");
    let built = exe.ancestors().skip(1).take(8).map(|d| d.join("lessons").join("book.html"));
    std::iter::once(installed).chain(built).find(|p| p.is_file())
}

pub(crate) fn book_url(book: &Path, id: &str) -> String {
    let path = book.to_string_lossy().replace('\\', "/").replace('%', "%25").replace(' ', "%20").replace('#', "%23");
    format!("file:///{}#{id}", path.trim_start_matches('/'))
}

impl App {
    /// Opens a lesson's comp, with Learn mode beside it.
    pub fn open_lesson(&mut self, id: &str) {
        if let Some(r) = self.send(json!({"cmd": "lesson.open", "id": id})) {
            self.frame = r["lesson"]["frame"].as_f64().unwrap_or(self.frame);
        }
    }

    /// Notes which lesson is open, whoever opened it. One not yet done opens
    /// at the page it was left at.
    pub(crate) fn lesson_opened(&mut self) {
        let kept = self.session.lesson_library().progress();
        self.lesson = self.session.open_lesson().cloned().and_then(|l| {
            let pages = crate::learn::pages(l.markdown());
            let plan = l.plan().ok()?;
            let before = kept.of(l.id(), l.key()).filter(|r| !r.done && self.studio.is_none());
            let last = pages.len().saturating_sub(1);
            Some(Open {
                id: l.id().to_owned(),
                done_before: kept.done_before(l.id(), l.key()).map(|r| r.version.clone()),
                page: before.map_or(0, |r| r.page.min(last)),
                hints: before.map_or(0, |r| r.hints.min(plan.hints.len())),
                // The book has the built-in ones.
                book: if l.package().is_none() { book() } else { None },
                plan,
                pages,
                edition: l,
                checked: None,
                checked_at: 0,
            })
        });
        self.learn_opened();
    }

    /// Goes on with the lesson a saved comp is a try at.
    pub(crate) fn resume_lesson(&mut self, attempt: &Json) {
        let Some(id) = attempt["id"].as_str() else { return };
        if attempt["here"] != json!(true) {
            let text = match attempt["version"].as_str() {
                Some(v) => format!("This comp is a try at a lesson that isn't installed any more, edition {v}."),
                None => "This comp is a try at a lesson that isn't here.".to_owned(),
            };
            self.hint(&text, "Your work is all here. To go on with the lesson, import its file in Learn, Library.");
            return;
        }
        let request = json!({"cmd": "lesson.resume", "id": id, "version": attempt["digest"]});
        if self.session.handle(request, "ui")["ok"] == json!(true) {
            self.lesson_opened();
        }
    }

    /// Keeps the page and the hints the learner is at. A library that can't
    /// be written doesn't stop the lesson.
    pub(crate) fn note_lesson(&mut self) {
        if let Some(l) = &self.lesson
            && self.session.lesson_library().folder().is_some()
        {
            let _ = self.session.handle(json!({"cmd": "lesson.note", "page": l.page, "hints": l.hints}), "ui");
        }
    }

    /// Reads again which lessons are done, at the editions that open now.
    pub(crate) fn refresh_learned(&mut self) {
        let library = self.session.lesson_library();
        // Without a folder there is only what this run has seen.
        if library.folder().is_none() {
            return;
        }
        let (kept, all) = (library.progress(), library.catalogue());
        let built_in = LESSONS.iter().map(Edition::BuiltIn);
        let sent = all.installed.iter().map(|i| Edition::Installed(std::sync::Arc::clone(&i.package)));
        let done = |l: &Edition| kept.of(l.id(), l.key()).is_some_and(|r| r.done);
        self.learn.done = built_in.chain(sent).filter(done).map(|l| l.id().to_owned()).collect();
    }

    /// Brings the part of the graph the lesson's page is about into view:
    /// the nodes it names, and on the task's page what they are wired to.
    /// Every node, when it names none.
    pub(crate) fn frame_lesson(&mut self) {
        let Some(open) = &self.lesson else { return };
        let Ok(graph) = self.session.comp().graph_at(self.graph.level()) else { return };
        let names = open.named();
        let named = |n: &protostar_graph::Node| names.contains(&n.name);
        let mut ids: Vec<_> = graph.nodes.iter().filter(|(_, n)| named(n)).map(|(i, _)| *i).collect();
        if ids.len() == 1 && open.pages.get(open.page).is_some_and(|p| p.task) {
            let near = graph.nodes.values().filter(|n| named(n)).flat_map(|n| n.inputs.values().flatten());
            ids.extend(near.map(|s| s.node));
        }
        self.graph.frame(ids);
    }

    /// Opens the book of lessons in the browser, at the open lesson.
    pub(crate) fn open_book(&mut self, ctx: &egui::Context) {
        let Some(b) = book() else {
            let hint = Some("It is lessons.html beside the app, or lessons/book.html in the source.".into());
            self.toasts.push(Toast {
                text: "The book of lessons isn't here.".into(),
                hint,
                colour: token::WARN,
                recovered: 0,
            });
            return;
        };
        let at = self.lesson.as_ref().map_or("", |l| &l.id);
        ctx.open_url(egui::OpenUrl::new_tab(book_url(&b, at)));
    }

    /// Measures the comp against the open lesson.
    pub fn check_lesson(&mut self) {
        let Some(id) = self.lesson.as_ref().map(|l| l.id.clone()) else { return };
        match self.try_send(json!({"cmd": "lesson.check", "id": id})) {
            Ok(r) => {
                let rev = self.session.rev();
                if let Some(l) = &mut self.lesson {
                    (l.checked, l.checked_at) = (Some(r), rev);
                }
                self.learn_checked();
            }
            Err(e) => self.toasts.push(Toast { text: e.text, hint: e.hint, colour: token::ERROR, recovered: 0 }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_books_address_survives_odd_folders() {
        let url = book_url(Path::new("C:\\My work\\50% #1\\lessons\\book.html"), "mattes");
        assert_eq!(url, "file:///C:/My%20work/50%25%20%231/lessons/book.html#mattes");
    }
}
