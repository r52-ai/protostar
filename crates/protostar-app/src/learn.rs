// SPDX-License-Identifier: MIT OR Apache-2.0
//! Learn mode: a column beside the comp with the open lesson as pages, its
//! task, and every lesson to pick from (ADR 0060; the mockup is
//! `design/ux/2026-12-17-learn-mode.html`, arrangement A).

use std::collections::{BTreeSet, HashMap};

use egui::{Color32, RichText, Ui, vec2};
use protostar_commands::lessons::LESSONS;
use protostar_commands::library::Edition;
use serde_json::json;

use crate::app::App;
use crate::command_bar::Run;
use crate::theme::{self, token};

/// The size of the text read in the column.
const BODY: f32 = 14.5;

/// A run of text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Span {
    Text(String),
    Strong(String),
    /// In backticks: a node's name, or a value.
    Code(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Para(Vec<Span>),
    /// A list, numbered or not.
    Items {
        numbered: bool,
        items: Vec<Vec<Span>>,
    },
    /// Pictures next to each other in the text: file and caption.
    Pictures(Vec<(String, String)>),
    Pre(String),
    /// A heading inside a page.
    Head(String),
    /// Folded away until opened.
    Aside(String, Vec<Block>),
}

/// One page of a lesson.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub title: String,
    /// The page with the lesson's task, to do in the comp.
    pub task: bool,
    pub blocks: Vec<Block>,
}

/// Text with `**strong**`, `` `code` `` and `[links](to)`, whose words are
/// kept and address dropped.
#[must_use]
pub fn spans(text: &str) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    let flush = |plain: &mut String, out: &mut Vec<Span>| {
        if !plain.is_empty() {
            out.push(Span::Text(std::mem::take(plain)));
        }
    };
    while let Some(c) = rest.chars().next() {
        let tail = &rest[c.len_utf8()..];
        if let Some(after) = rest.strip_prefix("**")
            && let Some(end) = after.find("**")
        {
            flush(&mut plain, &mut out);
            out.push(Span::Strong(after[..end].to_owned()));
            rest = &after[end + 2..];
        } else if c == '`'
            && let Some(end) = tail.find('`')
        {
            flush(&mut plain, &mut out);
            out.push(Span::Code(tail[..end].to_owned()));
            rest = &tail[end + 1..];
        } else if c == '['
            && let Some(end) = tail.find("](")
            && let Some(close) = tail[end..].find(')')
        {
            // The words may hold strong or code too.
            flush(&mut plain, &mut out);
            out.extend(spans(&tail[..end]));
            rest = &tail[end + close + 1..];
        } else {
            plain.push(c);
            rest = tail;
        }
    }
    flush(&mut plain, &mut out);
    out
}

/// A heading's words, without its `{#anchor}`.
fn heading(line: &str) -> Option<(usize, String)> {
    let level = line.chars().take_while(|c| *c == '#').count();
    let words = line.get(level..)?.strip_prefix(' ')?;
    let words = words.find(" {#").map_or(words, |at| &words[..at]);
    (level > 0).then(|| (level, words.trim().to_owned()))
}

fn picture(line: &str) -> Option<(String, String)> {
    let alt = line.strip_prefix("![")?;
    let (alt, file) = alt.split_once("](")?;
    Some((file.strip_suffix(')')?.to_owned(), alt.to_owned()))
}

fn numbered(line: &str) -> Option<&str> {
    let (n, rest) = line.split_once(". ")?;
    (!n.is_empty() && n.chars().all(|c| c.is_ascii_digit())).then_some(rest)
}

/// The blocks of some lines of markdown, none a heading.
fn blocks(lines: &[&str]) -> Vec<Block> {
    let mut out = Vec::new();
    let mut para = String::new();
    // The list being read: numbered or not, and its items so far.
    let mut list: Option<(bool, Vec<String>)> = None;
    let end = |para: &mut String, list: &mut Option<(bool, Vec<String>)>, out: &mut Vec<Block>| {
        if !para.is_empty() {
            out.push(Block::Para(spans(&std::mem::take(para))));
        }
        if let Some((numbered, items)) = list.take() {
            out.push(Block::Items { numbered, items: items.iter().map(|i| spans(i)).collect() });
        }
    };
    let mut lines = lines.iter();
    while let Some(raw) = lines.next() {
        let line = raw.trim();
        if line.starts_with("```") {
            end(&mut para, &mut list, &mut out);
            let pre: Vec<&str> = lines.by_ref().take_while(|l| !l.trim_start().starts_with("```")).copied().collect();
            out.push(Block::Pre(pre.join("\n")));
        } else if let Some(row) = line.strip_prefix('|') {
            // A table's row as a line of a list: its first cell, then the rest.
            if !para.is_empty() {
                end(&mut para, &mut list, &mut out);
            }
            let cells: Vec<&str> = row.trim_end_matches('|').split('|').map(str::trim).collect();
            let rule = cells.iter().all(|c| !c.is_empty() && c.chars().all(|c| c == '-' || c == ':'));
            let items = &mut list.get_or_insert_with(|| (false, Vec::new())).1;
            match cells.split_first() {
                // The line under the headings: they say what the cells show.
                Some(_) if rule => drop(items.pop()),
                Some((first, rest)) => {
                    // Its second cell is often the first again, as a term.
                    let rest: Vec<&str> =
                        rest.iter().copied().filter(|c| !c.is_empty() && !c.eq_ignore_ascii_case(first)).collect();
                    items.push(format!("**{}** {}", first.replace("**", ""), rest.join(" · ")));
                }
                None => {}
            }
        } else if line.is_empty() {
            end(&mut para, &mut list, &mut out);
        } else if let Some(p) = picture(line) {
            end(&mut para, &mut list, &mut out);
            match out.last_mut() {
                Some(Block::Pictures(ps)) => ps.push(p),
                _ => out.push(Block::Pictures(vec![p])),
            }
        } else if let Some(item) =
            line.strip_prefix("- ").map(|i| (false, i)).or_else(|| numbered(line).map(|i| (true, i)))
        {
            if !para.is_empty() || list.as_ref().is_some_and(|l| l.0 != item.0) {
                end(&mut para, &mut list, &mut out);
            }
            list.get_or_insert_with(|| (item.0, Vec::new())).1.push(item.1.to_owned());
        } else if let Some((_, items)) = &mut list
            && let Some(last) = items.last_mut()
        {
            last.push(' ');
            last.push_str(line);
        } else {
            if !para.is_empty() {
                para.push(' ');
            }
            para.push_str(line);
        }
    }
    end(&mut para, &mut list, &mut out);
    out
}

/// A lesson's text as pages: what comes before its first idea goes with
/// it, each idea is a page, then the task, then the questions to think
/// about with the other apps' names folded under them. What is for
/// developers stays in the book.
#[must_use]
pub fn pages(markdown: &str) -> Vec<Page> {
    // Each heading and the lines under it; the title's first.
    let mut sections: Vec<(usize, String, Vec<&str>)> = vec![(1, String::new(), Vec::new())];
    let mut fenced = false;
    for line in markdown.lines() {
        fenced ^= line.trim_start().starts_with("```");
        match heading(line).filter(|_| !fenced) {
            Some((level, words)) => sections.push((level, words, Vec::new())),
            None => sections.last_mut().map_or((), |s| s.2.push(line)),
        }
    }
    let mut out: Vec<Page> = Vec::new();
    let (mut intro, mut title, mut aside) = (Vec::new(), String::new(), None);
    for (level, words, lines) in sections {
        let body = blocks(&lines);
        match (level, words.as_str()) {
            (1, _) => {
                title = words;
                intro.extend(body);
            }
            (2, "The ideas") => intro.extend(body),
            (2, "For developers") => {}
            (2, "In other apps") => aside = Some(Block::Aside(words, body)),
            (2, "Try it") => out.push(Page { title: words, task: true, blocks: Vec::new() }),
            _ => out.push(Page { title: words, task: false, blocks: body }),
        }
    }
    if !intro.is_empty() {
        match out.first_mut().filter(|p| !p.task) {
            Some(first) => first.blocks.splice(0..0, intro).for_each(drop),
            None => out.insert(0, Page { title, task: false, blocks: intro }),
        }
    }
    if let Some(a) = aside {
        match out.iter_mut().rfind(|p| !p.task) {
            Some(p) => p.blocks.push(a),
            None => out.push(Page { title: "In other apps".into(), task: false, blocks: vec![a] }),
        }
    }
    out
}

/// A node's guide as one page: what its settings do and the ideas behind
/// them. What it was checked against stays in the source.
#[must_use]
pub fn guide(markdown: &str) -> Page {
    let mut page = Page { title: String::new(), task: false, blocks: Vec::new() };
    let (mut part, mut fenced, mut skip): (Vec<&str>, bool, bool) = (Vec::new(), false, false);
    for line in markdown.lines() {
        fenced ^= line.trim_start().starts_with("```");
        let Some((level, words)) = heading(line).filter(|_| !fenced) else {
            part.push(line);
            continue;
        };
        if !skip {
            page.blocks.extend(blocks(&part));
        }
        part.clear();
        if level <= 2 {
            skip = matches!(words.as_str(), "Checked against" | "For developers");
        }
        match level {
            1 => page.title = words,
            _ if !skip => page.blocks.push(Block::Head(words)),
            _ => {}
        }
    }
    if !skip {
        page.blocks.extend(blocks(&part));
    }
    page
}

/// What Learn mode keeps while the app runs.
#[derive(Default)]
pub struct Learn {
    /// The column is showing.
    pub on: bool,
    /// It lists every lesson, not the open one.
    pub listing: bool,
    /// A node's guide is open over the lessons.
    pub guide: Option<Page>,
    /// The lessons whose checks have passed, at the edition that opens.
    pub done: BTreeSet<String>,
    pub pictures: crate::art::Art,
    /// Which of a row of pictures shows, by page and block.
    picked: HashMap<(usize, usize), usize>,
}

impl std::fmt::Debug for Learn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Learn")
            .field("on", &self.on)
            .field("listing", &self.listing)
            .field("done", &self.done)
            .finish_non_exhaustive()
    }
}

/// What a click in the column asks for.
#[derive(Default)]
struct Asked {
    page: Option<usize>,
    hint: bool,
    check: bool,
    read: bool,
    list: Option<bool>,
    open: Option<String>,
    library: bool,
    node: Option<String>,
    show_me: bool,
    /// Show both ends of the wire to make, or go back from there.
    both: bool,
}

impl App {
    /// Turns the column on or off.
    pub fn toggle_learn(&mut self) {
        self.learn.on = !self.learn.on;
        if self.lesson.is_none() {
            self.learn.listing = true;
        }
    }

    /// Opens a node type's guide in the column. The comp stays open.
    pub(crate) fn read_guide(&mut self, ty: &str) {
        let r = self.receive(json!({"cmd": "guide.get", "of": ty}), "ui");
        if let Some(text) = r["result"]["markdown"].as_str() {
            self.learn.guide = Some(guide(text));
            self.learn.on = true;
        }
    }

    /// The Learn button in the header.
    pub(crate) fn learn_button(&mut self, ui: &mut Ui) {
        let on = self.learn.on;
        let text = RichText::new("Lessons").color(if on { token::ACCENT } else { token::TEXT });
        let button = egui::Button::selectable(on, text).frame_when_inactive(false);
        let tip = if on { "Hide the lessons (L)" } else { "Lessons beside your comp (L)" };
        if ui.add(button).on_hover_text(tip).clicked() {
            self.toggle_learn();
        }
    }

    /// The column, as a pane like the others.
    pub(crate) fn learn_column(&mut self, ui: &mut Ui) {
        let pane = egui::Frame::new().fill(token::SURFACE_1).corner_radius(theme::RADIUS);
        let mut asked = Asked::default();
        pane.show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            if let Some(page) = self.learn.guide.clone() {
                self.guide_page(ui, &page, &mut asked);
                return;
            }
            let listing = self.learn.listing || self.lesson.is_none();
            let top = egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 6));
            top.show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Learn").family(theme::semibold()).color(token::TEXT));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.studio.is_some() {
                            return;
                        }
                        if listing {
                            let tip = "Every lesson, the ones you were sent, and the ones you make.";
                            asked.library = ui.small_button("Library").on_hover_text(tip).clicked();
                        }
                        if let Some(open) = &self.lesson {
                            if open.book.is_some()
                                && ui
                                    .small_button("Read it")
                                    .on_hover_text("Opens the lesson in your browser.")
                                    .clicked()
                            {
                                asked.read = true;
                            }
                            let back = format!("Back to {}", open.plan.comp.label);
                            let label = if listing { back.as_str() } else { "All lessons" };
                            if ui.small_button(label).clicked() {
                                asked.list = Some(!listing);
                            }
                        }
                    });
                });
            });
            if listing {
                self.lesson_list(ui, &mut asked);
            } else {
                self.lesson_pages(ui, &mut asked);
            }
        });
        self.asked(asked, ui.ctx());
    }

    fn guide_page(&mut self, ui: &mut Ui, page: &Page, asked: &mut Asked) {
        egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 6)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Node guide").family(theme::semibold()).color(token::TEXT));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Close").on_hover_text("Back to the lessons").clicked() {
                        self.learn.guide = None;
                        // It opened the column by itself: it closes it too.
                        self.learn.on = self.lesson.is_some();
                    }
                });
            });
        });
        egui::ScrollArea::vertical().id_salt(("guide", &page.title)).auto_shrink(false).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin { left: 16, right: 16, top: 4, bottom: 12 }).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.label(RichText::new(&page.title).size(20.0).family(theme::semibold()).color(token::TEXT));
                for (b, block) in page.blocks.iter().enumerate() {
                    self.block(ui, None, (usize::MAX, b), block, &BTreeSet::new(), asked);
                }
            });
        });
    }

    fn lesson_list(&mut self, ui: &mut Ui, asked: &mut Asked) {
        let now = self.lesson.as_ref().map(|l| l.id.clone());
        let installed = self.session.lesson_library().catalogue();
        let built_in = LESSONS.iter().filter_map(|l| Some((l.id, l.plan().ok()?)));
        let sent = installed.installed.iter().map(|i| (i.package.id.as_str(), i.package.plan.clone()));
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.add_space(2.0);
            for (i, (id, p)) in built_in.chain(sent).enumerate() {
                if i == LESSONS.len() {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.add_space(10.0);
                        ui.label(RichText::new("Installed").color(token::MUTED));
                    });
                }
                let done = self.learn.done.contains(id);
                let fill = if now.as_deref() == Some(id) { token::SURFACE_2 } else { Color32::TRANSPARENT };
                let row = egui::Frame::new().fill(fill).corner_radius(6).inner_margin(egui::Margin::symmetric(10, 7));
                let r = row
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let mark = if done {
                                RichText::new("✓").color(token::OK)
                            } else if i < LESSONS.len() {
                                RichText::new(format!("{}", i + 1)).color(token::MUTED)
                            } else {
                                RichText::new("·").color(token::MUTED)
                            };
                            ui.add_sized(vec2(18.0, 18.0), egui::Label::new(mark));
                            ui.vertical(|ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(&p.comp.label).family(theme::semibold()).color(token::TEXT));
                                    ui.label(RichText::new(format!("{} min", p.minutes)).color(token::MUTED));
                                });
                                ui.add(egui::Label::new(RichText::new(&p.comp.summary).color(token::MUTED)).wrap());
                            });
                        });
                    })
                    .response;
                let r = ui.interact(r.rect, ui.scope_id().with(("lesson row", id)), egui::Sense::click());
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &p.comp.label));
                if r.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if r.clicked() {
                    if now.as_deref() == Some(id) {
                        asked.list = Some(false);
                    } else {
                        asked.open = Some(id.to_owned());
                    }
                }
            }
        });
    }

    fn lesson_pages(&mut self, ui: &mut Ui, asked: &mut Asked) {
        let Some(open) = self.lesson.clone() else { return };
        let place = LESSONS.iter().position(|l| l.id == open.id);
        let last = open.pages.len().saturating_sub(1);
        let at = open.page.min(last);
        let done = self.learn.done.contains(&open.id);
        let names: BTreeSet<String> = self.session.comp().graph.nodes.values().map(|n| n.name.clone()).collect();
        let pad = egui::Margin::symmetric(14, 10);
        egui::Panel::bottom("learn foot")
            .frame(egui::Frame::new().fill(token::SURFACE_1).inner_margin(pad))
            .show_separator_line(false)
            .show(ui, |ui| {
                let step = format!("Step {} of {}", at + 1, open.pages.len());
                ui.label(RichText::new(step).size(12.0).color(token::MUTED));
                // A dot a page, to go to it.
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    let n = open.pages.len().max(1) as f32;
                    let w = ((ui.available_width() - 5.0 * (n - 1.0)) / n).max(4.0);
                    for (i, p) in open.pages.iter().enumerate() {
                        let (rect, r) = ui.allocate_exact_size(vec2(w, 12.0), egui::Sense::click());
                        let colour = match i.cmp(&at) {
                            std::cmp::Ordering::Equal => token::ACCENT,
                            std::cmp::Ordering::Less => Color32::from_rgb(0x8A, 0x6A, 0x3D),
                            std::cmp::Ordering::Greater => token::SURFACE_2,
                        };
                        let bar = egui::Rect::from_center_size(rect.center(), vec2(w, 4.0));
                        ui.painter().rect_filled(bar, 2.0, if r.hovered() { token::PICKED } else { colour });
                        let r = r.on_hover_text(&p.title);
                        if r.clicked() {
                            asked.page = Some(i);
                        }
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if at > 0 && ui.button("Back").clicked() {
                        asked.page = Some(at - 1);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let task = open.pages.get(at).is_some_and(|p| p.task);
                        let waiting = task && !done && !open.plan.checks.is_empty();
                        if at < last {
                            let next = if waiting { egui::Button::new("Next") } else { theme::main_button("Next") };
                            if ui.add(next).clicked() {
                                asked.page = Some(at + 1);
                            }
                        } else if let Some(n) =
                            place.and_then(|p| LESSONS.get(p + 1)).and_then(|l| Some((l.id, l.plan().ok()?)))
                        {
                            if ui.add(theme::main_button(&format!("Next lesson: {}", n.1.comp.label))).clicked() {
                                asked.open = Some(n.0.to_owned());
                            }
                        } else if self.studio.is_some() {
                        } else if place.is_none() {
                            asked.library = ui.add(theme::main_button("Back to the library")).clicked();
                        } else if ui.add(theme::main_button("All lessons")).clicked() {
                            asked.list = Some(true);
                        }
                        if task && !open.plan.checks.is_empty() {
                            let text = "Check result";
                            let b = if done { egui::Button::new(text) } else { theme::main_button(text) };
                            asked.check = ui.add(b).on_hover_text("Looks at your picture.").clicked();
                        }
                        if task && open.hints < open.plan.hints.len() {
                            asked.hint = ui.button("Hint").clicked();
                        }
                    });
                });
            });
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let id = ui.scope_id().with(("learn page", &open.id, at));
            egui::ScrollArea::vertical().id_salt(id).auto_shrink(false).show(ui, |ui| {
                egui::Frame::new().inner_margin(egui::Margin { left: 16, right: 16, top: 4, bottom: 12 }).show(
                    ui,
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 8.0;
                        let lesson = match (place, open.edition.package()) {
                            (Some(p), _) => format!("Lesson {} · {}", p + 1, open.plan.comp.label),
                            (None, Some(p)) => format!("{} · by {} · {}", p.title(), p.author, p.version),
                            _ => open.plan.comp.label.clone(),
                        };
                        ui.add(egui::Label::new(RichText::new(lesson).color(token::MUTED)).wrap());
                        if let Some(v) = open.done_before.as_ref().filter(|_| !done) {
                            let said = format!("You completed edition {v}. This one has changed since.");
                            ui.add(egui::Label::new(RichText::new(said).color(token::MUTED)).wrap());
                        }
                        let Some(page) = open.pages.get(at) else { return };
                        ui.label(RichText::new(&page.title).size(20.0).family(theme::semibold()).color(token::TEXT));
                        ui.add_space(2.0);
                        for (b, block) in page.blocks.iter().enumerate() {
                            self.block(ui, Some(&open.edition), (at, b), block, &names, asked);
                        }
                        if page.task {
                            self.task(ui, &open, done, &names, asked);
                        }
                    },
                );
            });
        });
    }

    fn task(
        &mut self,
        ui: &mut Ui,
        open: &crate::lessons::Open,
        done: bool,
        names: &BTreeSet<String>,
        asked: &mut Asked,
    ) {
        let r = egui::Frame::new()
            .inner_margin(egui::Margin { left: 12, right: 0, top: 2, bottom: 2 })
            .show(ui, |ui| words(ui, &spans(&open.plan.task), token::TEXT, names, asked))
            .response;
        let x = r.rect.left() + 1.5;
        ui.painter().line_segment([egui::pos2(x, r.rect.top()), egui::pos2(x, r.rect.bottom())], (3.0, token::ACCENT));
        // Both ends of the wire it is about. The learner makes it.
        let wire = self.session.comp().graph_at(self.graph.level()).ok().and_then(|g| open.wire(g));
        if self.graph.moved() {
            asked.both = ui.button("Back to my view").on_hover_text("The graph as it was").clicked();
        } else if wire.is_some() {
            let tip = "Brings both into view in the graph, with the two ports to join lit.";
            asked.both = ui.button("Show both nodes").on_hover_text(tip).clicked();
        }
        for h in open.plan.hints.iter().take(open.hints) {
            let mut s = vec![Span::Text("Hint: ".into())];
            s.extend(spans(h));
            words(ui, &s, token::MUTED, names, asked);
        }
        // An answer about the comp as it was isn't one about it now.
        let stale = open.checked.is_some() && open.checked_at != self.session.rev();
        if let Some(c) = &open.checked {
            for row in c["checks"].as_array().into_iter().flatten() {
                let label = row["label"].as_str().unwrap_or_default();
                let (text, colour) = match (row["hint"].as_str(), stale) {
                    (None, false) => (format!("Done: {label}."), token::OK),
                    (Some(h), false) => (format!("Not yet: {label}. {h}"), token::WARN),
                    (None, true) => (format!("At the last check, done: {label}."), token::MUTED),
                    (Some(_), true) => (format!("At the last check, not yet: {label}."), token::MUTED),
                };
                words(ui, &spans(&text), colour, names, asked);
            }
            if stale {
                words(ui, &spans("The comp has changed since. Check it again."), token::MUTED, names, asked);
            }
        }
        // Once the learner has tried, or asked for help: the answer, staged
        // beside their comp and compared, for them to apply or not.
        let tried = open.hints > 0 || open.checked.as_ref().is_some_and(|c| c["done"] != json!(true));
        let waiting = self.session.changesets().next().is_some();
        if tried && !done && !waiting && !open.plan.solution.is_empty() {
            let tip = "Stages the answer and compares it with your comp. Nothing changes until you apply it.";
            asked.show_me |= ui.button("Show me").on_hover_text(tip).clicked();
        }
        if done && !stale {
            let s = spans("That is the whole of it. The last page has questions to think about.");
            words(ui, &s, token::TEXT, names, asked);
        } else if open.plan.checks.is_empty() {
            words(ui, &spans("Nothing to check here: try it, and look."), token::MUTED, names, asked);
        }
    }

    fn block(
        &mut self,
        ui: &mut Ui,
        lesson: Option<&Edition>,
        at: (usize, usize),
        block: &Block,
        names: &BTreeSet<String>,
        asked: &mut Asked,
    ) {
        match block {
            Block::Head(t) => {
                ui.add_space(4.0);
                ui.label(RichText::new(t).size(16.0).family(theme::semibold()).color(token::TEXT));
            }
            Block::Para(s) => words(ui, s, token::TEXT, names, asked),
            Block::Items { numbered, items } => {
                for (i, item) in items.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let mark = if *numbered { format!("{}.", i + 1) } else { "•".into() };
                        ui.add_sized(
                            vec2(16.0, 18.0),
                            egui::Label::new(RichText::new(mark).size(BODY).color(token::MUTED)),
                        );
                        ui.vertical(|ui| words(ui, item, token::TEXT, names, asked));
                    });
                }
            }
            Block::Pre(text) => {
                egui::Frame::new().fill(token::FIELD).corner_radius(6).inner_margin(8).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(text).font(theme::mono()).color(token::TEXT));
                });
            }
            Block::Aside(title, inner) => {
                egui::CollapsingHeader::new(RichText::new(title).color(token::MUTED)).id_salt(at).show(ui, |ui| {
                    for (i, b) in inner.iter().enumerate() {
                        self.block(ui, lesson, (at.0, 1000 + i), b, names, asked);
                    }
                });
            }
            Block::Pictures(ps) => self.pictures(ui, lesson, at, ps),
        }
    }

    /// One picture, or a row of them to compare: the one whose name is
    /// pointed at or was clicked shows.
    fn pictures(&mut self, ui: &mut Ui, lesson: Option<&Edition>, at: (usize, usize), ps: &[(String, String)]) {
        let picked = self.learn.picked.get(&at).copied().unwrap_or_default().min(ps.len().saturating_sub(1));
        let mut shown = picked;
        let slot = ui.available_width();
        let mut get = |i: usize| self.learn.pictures.get(ui.ctx(), lesson?, &ps.get(i)?.0);
        let tex = get(picked);
        let height = tex.as_ref().map_or(slot * 9.0 / 16.0, |t| slot * t.resolution_vec2().y / t.resolution_vec2().x);
        let (rect, _) = ui.allocate_exact_size(vec2(slot, height), egui::Sense::hover());
        if ps.len() > 1 {
            ui.horizontal_wrapped(|ui| {
                for (i, (_, alt)) in ps.iter().enumerate() {
                    let r = ui.selectable_label(i == picked, RichText::new(alt).size(12.5));
                    if r.hovered() {
                        shown = i;
                    }
                    if r.clicked() {
                        self.learn.picked.insert(at, i);
                    }
                }
            });
        } else if let Some((_, alt)) = ps.first() {
            ui.label(RichText::new(alt).size(12.5).color(token::MUTED));
        }
        let tex = if shown == picked {
            tex
        } else {
            lesson.and_then(|l| self.learn.pictures.get(ui.ctx(), l, &ps.get(shown)?.0))
        };
        match tex {
            Some(t) => {
                egui::Image::from_texture(egui::load::SizedTexture::from_handle(&t))
                    .corner_radius(6)
                    .paint_at(ui, rect);
            }
            None => {
                ui.painter().rect_filled(rect, 6.0, token::FIELD);
            }
        }
    }

    fn asked(&mut self, asked: Asked, ctx: &egui::Context) {
        if let Some(l) = &mut self.lesson {
            if let Some(p) = asked.page {
                l.page = p;
            }
            if asked.hint {
                l.hints += 1;
            }
        }
        if asked.page.is_some() || asked.hint {
            self.note_lesson();
        }
        if asked.page.is_some() {
            self.frame_lesson();
        }
        if asked.read
            && let Some(open) = &self.lesson
            && let Some(b) = &open.book
        {
            ctx.open_url(egui::OpenUrl::new_tab(crate::lessons::book_url(b, &open.id)));
        }
        if let Some(l) = asked.list {
            self.learn.listing = l;
        }
        if asked.check {
            self.check_lesson();
        }
        if asked.both {
            let wire = self.lesson.as_ref().and_then(|l| {
                let g = self.session.comp().graph_at(self.graph.level()).ok()?;
                l.wire(g)
            });
            if self.graph.moved() {
                self.graph.back();
            } else if let Some((from, node, input)) = wire {
                self.graph.show_both(from, node, &input);
                self.show_pane(crate::layout::Pane::Graph);
            }
        }
        if asked.show_me
            && let Some(open) = &self.lesson
        {
            let label = format!("The answer to {}", open.plan.comp.label);
            let solution = open.plan.solution.clone();
            self.stage(&label, solution);
            // The answer is right of the line: give it the room.
            self.viewer.preview_at = 0.2;
        }
        if let Some(id) = asked.open {
            self.open_lesson(&id);
        }
        if asked.library {
            let at = self.lesson.as_ref().map(|l| l.id.clone());
            self.open_library(at);
        }
        if let Some(name) = asked.node
            && let Some(id) = self.session.comp().graph.nodes.iter().find(|(_, n)| n.name == name).map(|(id, _)| *id)
        {
            self.run(Run::Select(id), ctx);
        }
    }

    /// Opens the lesson's comp with Learn mode on its first page.
    pub(crate) fn learn_opened(&mut self) {
        if self.lesson.is_some() {
            self.learn.on = true;
            self.learn.listing = false;
            self.learn.picked.clear();
        }
    }

    /// Notes a passed check.
    pub(crate) fn learn_checked(&mut self) {
        if let Some(l) = &self.lesson
            && l.checked.as_ref().is_some_and(|c| c["done"] == json!(true))
        {
            self.learn.done.insert(l.id.clone());
            self.library.stale = true;
        }
    }
}

/// Text that wraps, with the names of the comp's nodes as links to them.
fn words(ui: &mut Ui, spans: &[Span], colour: Color32, names: &BTreeSet<String>, asked: &mut Asked) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for s in spans {
            match s {
                Span::Text(t) => {
                    ui.label(RichText::new(t).size(BODY).color(colour));
                }
                Span::Strong(t) => {
                    ui.label(RichText::new(t).size(BODY).family(theme::semibold()).color(colour));
                }
                Span::Code(t) if names.contains(t) => {
                    let text = RichText::new(format!(" {t} "))
                        .size(BODY - 0.5)
                        .color(token::ACCENT)
                        .background_color(token::SURFACE_2);
                    let r = ui.add(egui::Label::new(text).sense(egui::Sense::click()));
                    let r = r.on_hover_text("Show me this node").on_hover_cursor(egui::CursorIcon::PointingHand);
                    if r.clicked() {
                        asked.node = Some(t.clone());
                    }
                }
                Span::Code(t) => {
                    ui.label(
                        RichText::new(format!(" {t} "))
                            .size(BODY - 0.5)
                            .color(colour)
                            .background_color(token::SURFACE_2),
                    );
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Span {
        Span::Text(s.into())
    }

    #[test]
    fn spans_keep_words_and_drop_addresses() {
        let s = spans("Raise **Size** of `Shrink`. See [Erode](../erode.md) and [`Keyer`](k.md).");
        assert_eq!(
            s,
            [
                text("Raise "),
                Span::Strong("Size".into()),
                text(" of "),
                Span::Code("Shrink".into()),
                text(". See "),
                text("Erode"),
                text(" and "),
                Span::Code("Keyer".into()),
                text("."),
            ]
        );
        assert_eq!(spans("a * b and ` alone"), [text("a * b and ` alone")]);
    }

    #[test]
    fn a_lesson_is_cut_into_pages() {
        let md = "# Mattes\n\nA **matte** says what to keep.\n\n## The ideas {#ideas}\n\n### Where from {#from}\n\n- A render\n- A drawing that\n  moves\n\n### The edge {#edge}\n\n![Rim](rim.jpg)\n![Clean](clean.jpg)\n\nShrink it.\n\n```\nshot/\n## not a heading\n```\n\n## Try it {#try}\n\nDo it.\n\n## In other apps {#aka}\n\nNuke: Erode\n\n## Check yourself {#check}\n\n1. Why?\n2. Why not?\n\n## For developers {#dev}\n\nRequests.\n";
        let p = pages(md);
        let titles: Vec<&str> = p.iter().map(|p| p.title.as_str()).collect();
        assert_eq!(titles, ["Where from", "The edge", "Try it", "Check yourself"]);
        assert_eq!(
            p[0].blocks[0],
            Block::Para(vec![text("A "), Span::Strong("matte".into()), text(" says what to keep.")])
        );
        assert_eq!(
            p[0].blocks[1],
            Block::Items { numbered: false, items: vec![vec![text("A render")], vec![text("A drawing that moves")]] }
        );
        assert_eq!(
            p[1].blocks[0],
            Block::Pictures(vec![("rim.jpg".into(), "Rim".into()), ("clean.jpg".into(), "Clean".into())])
        );
        assert_eq!(p[1].blocks[2], Block::Pre("shot/\n## not a heading".into()));
        assert!(p[2].task && p[2].blocks.is_empty());
        assert!(matches!(&p[3].blocks[0], Block::Items { numbered: true, items } if items.len() == 2));
        assert!(matches!(&p[3].blocks[1], Block::Aside(t, _) if t == "In other apps"));
    }

    #[test]
    fn every_lesson_has_pages_a_task_and_its_pictures() {
        for l in LESSONS {
            let p = pages(l.markdown);
            assert!(p.len() >= 3, "{} has {} pages", l.id, p.len());
            assert_eq!(p.iter().filter(|p| p.task).count(), 1, "{}", l.id);
            for page in &p {
                assert!(!page.title.is_empty() && (page.task || !page.blocks.is_empty()), "{}: {}", l.id, page.title);
                for b in &page.blocks {
                    if let Block::Pictures(ps) = b {
                        for (f, _) in ps {
                            assert!(
                                crate::art::PICTURES.iter().any(|(i, n, _)| *i == l.id && n == f),
                                "{} is missing {f}",
                                l.id
                            );
                        }
                    }
                }
            }
        }
    }
}
