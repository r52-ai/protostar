// SPDX-License-Identifier: MIT OR Apache-2.0
//! The Creator's picture checks: regions drawn in the viewer, and what each
//! measures at the start and at the answer. They look at the picture, never
//! at the settings, so another way to the same picture passes too.

use std::sync::mpsc::{Receiver, TryRecvError, channel};

use egui::{Color32, CursorIcon, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, vec2};
use protostar_commands::library::Draft;
use protostar_commands::library::draft::DraftCheck;
use protostar_commands::library::package::MAX_CHECKS;
use serde_json::{Value as Json, json};

use super::form::{Field, Wants, node_box};
use super::{Stage, Studio, quiet};
use crate::app::App;
use crate::overlay::{P, View, readout};
use crate::theme::{self, token};

/// Less change than this between the start and the answer is none.
const SAME: f64 = 0.002;

/// What the checks measure, worked out on a thread of its own.
#[derive(Debug, Default)]
pub struct Measures {
    /// What the rows are about: the comp, the answer and the checks.
    of: Option<Draft>,
    running: Option<(Draft, Receiver<Json>)>,
    start: Vec<Json>,
    answer: Vec<Json>,
    trouble: Option<String>,
    /// The check whose distance is still to be set from what it measures.
    fresh: Option<usize>,
}

impl Measures {
    /// What a check measures at the start and at the answer, when it is
    /// known for the checks as they are.
    #[must_use]
    pub fn row(&self, i: usize) -> Option<(&Json, &Json)> {
        self.start.get(i).zip(self.answer.get(i))
    }

    #[must_use]
    pub fn busy(&self) -> bool {
        self.running.is_some()
    }
}

/// A region being drawn, moved or resized.
#[derive(Debug, Default)]
pub struct Drawing {
    /// The next drag in the viewer draws one.
    pub on: bool,
    /// In place of this check's.
    again: Option<usize>,
    from: Option<P>,
    /// The corner held, or 4 for all of it; where; and the region then.
    held: Option<(usize, P, [u32; 4])>,
}

/// What a check asks of the picture.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Rule {
    Near,
    AtLeast,
    AtMost,
    Between,
}

impl Rule {
    const ALL: [Self; 4] = [Self::Near, Self::AtLeast, Self::AtMost, Self::Between];

    fn of(c: &DraftCheck) -> Self {
        match (c.within, c.min, c.max) {
            (Some(_), _, _) | (None, None, None) => Self::Near,
            (None, Some(_), None) => Self::AtLeast,
            (None, None, Some(_)) => Self::AtMost,
            (None, Some(_), Some(_)) => Self::Between,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Near => "Near the answer",
            Self::AtLeast => "At least this bright",
            Self::AtMost => "At most this bright",
            Self::Between => "Between two colours",
        }
    }

    fn about(self) -> &'static str {
        match self {
            Self::Near => "Every pixel is compared with the answer’s, and the average difference must be small.",
            Self::AtLeast => "The region’s average colour must reach these values.",
            Self::AtMost => "The region’s average colour must stay under these values.",
            Self::Between => "The region’s average colour must lie between these values.",
        }
    }
}

/// Two digits that matter are enough for a limit.
fn tidy(x: f64) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return 0.0;
    }
    let scale = 10f64.powi(1 - x.abs().log10().floor() as i32);
    (x * scale).round() / scale
}

/// The limits that let the answer through, and where they can, not the
/// start: half way between the two, a channel at a time.
fn limits(start: [f64; 3], answer: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let slack = |a: f64| (a.abs() * 0.1).max(0.01);
    let min = std::array::from_fn(|i| {
        let (s, a) = (start[i], answer[i]);
        tidy(if a - s > SAME { (s + a) / 2.0 } else { a - slack(a) })
    });
    let max = std::array::from_fn(|i| {
        let (s, a) = (start[i], answer[i]);
        tidy(if s - a > SAME { (s + a) / 2.0 } else { a + slack(a) })
    });
    (min, max)
}

fn mean(row: &Json) -> Option<[f64; 3]> {
    let m = row["value"]["mean"].as_array()?;
    Some([m.first()?.as_f64()?, m.get(1)?.as_f64()?, m.get(2)?.as_f64()?])
}

/// What a draft's checks are measured on.
fn measured_part(d: &Draft) -> Draft {
    let checks = d.checks.iter().map(|c| DraftCheck { label: String::new(), hint: String::new(), ..c.clone() });
    Draft { comp: d.comp.clone(), answer: d.answer.clone(), checks: checks.collect(), ..Draft::default() }
}

/// A region with its corners in order, inside the picture.
fn region(a: P, b: P, [w, h]: [u32; 2]) -> [u32; 4] {
    let at = |v: f64, most: u32| v.clamp(0.0, f64::from(most));
    let low = |v: f64, most: u32| at(v, most).floor() as u32;
    let high = |v: f64, most: u32| at(v, most).ceil() as u32;
    let (x0, y0) = (low(a[0].min(b[0]), w).min(w - 1), low(a[1].min(b[1]), h).min(h - 1));
    [x0, y0, high(a[0].max(b[0]), w).max(x0 + 1), high(a[1].max(b[1]), h).max(y0 + 1)]
}

fn on_screen(v: &View, [x0, y0, x1, y1]: [u32; 4]) -> Rect {
    let at = |x: u32, y: u32| v.to_screen([f64::from(x), f64::from(y)]);
    Rect::from_min_max(at(x0, y0), at(x1, y1))
}

/// Whether the pass is as it should be: at the start, a check may fail.
fn mark(row: Option<(&Json, &Json)>) -> (&'static str, Color32) {
    match row {
        None => ("·", token::MUTED),
        Some((_, a)) if a["pass"] != json!(true) => ("!", token::ERROR),
        Some((s, _)) if s["pass"] == json!(true) => ("○", token::MUTED),
        Some(_) => ("✓", token::OK),
    }
}

impl App {
    /// Measures the checks again when the comp, the answer or a region has
    /// changed.
    pub(super) fn measure_checks(&mut self, ctx: &egui::Context) {
        let dragging = self.session.in_transaction();
        let Some(s) = &mut self.studio else { return };
        let m = &mut s.measures;
        let now = measured_part(&s.draft);
        if let Some((of, rx)) = &m.running {
            match rx.try_recv() {
                Ok(v) => {
                    let of = of.clone();
                    m.running = None;
                    let rows = |k: &str| v["result"][k]["checks"].as_array().cloned().unwrap_or_default();
                    (m.start, m.answer) = (rows("start"), rows("answer"));
                    m.trouble = v["error"]["message"].as_str().map(str::to_owned);
                    if of != now {
                        // About a region that has moved on.
                        (m.start, m.answer) = (Vec::new(), Vec::new());
                    }
                    m.of = Some(of);
                }
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(50));
                    return;
                }
                Err(TryRecvError::Disconnected) => m.running = None,
            }
        }
        // How far off may be: a quarter of the way from the start.
        if let Some(i) = m.fresh
            && m.of.as_ref() == Some(&now)
        {
            m.fresh = None;
            let off = m.start.get(i).and_then(|r| r["value"]["off"].as_f64());
            if let (Some(off), Some(c)) = (off, s.draft.checks.get_mut(i))
                && c.within.is_some()
            {
                c.within = Some(tidy((off / 4.0).max(SAME)));
                return;
            }
        }
        if m.of.as_ref() == Some(&now) || dragging || s.drawing.held.is_some() || s.stage == Stage::Learner {
            return;
        }
        (m.start, m.answer, m.trouble) = (Vec::new(), Vec::new(), None);
        if now.comp.is_none() || now.checks.is_empty() {
            m.of = Some(now);
            return;
        }
        let Ok(reader) = self.session.reader(None) else { return };
        let (tx, rx) = channel();
        let (request, ctx) = (json!({"cmd": "lesson.measure", "lesson": now}), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(reader.handle(request));
            ctx.request_repaint();
        });
        m.running = Some((now, rx));
    }

    /// The name of the node the viewer shows.
    fn shown_node(&self) -> Option<String> {
        let comp = self.session.comp();
        let id = comp.viewer.slots.get(&self.viewer.shown.to_string())?;
        comp.node(*id).map(|n| n.name.clone())
    }

    /// The regions over the viewer, and the one being drawn.
    pub(super) fn draw_checks(&mut self, ui: &mut Ui) {
        let (Some(rect), Some(view)) = (self.viewer.image_rect, self.viewer.view_at) else { return };
        let node = self.shown_node();
        let f = self.session.comp().settings.format;
        let size = [f.width.max(1), f.height.max(1)];
        let frame = self.frame.round() as i64;
        let Some(s) = &mut self.studio else { return };
        if s.stage == Stage::Learner {
            return;
        }
        let painter = ui.painter_at(rect);
        let opens = s.draft.comp.as_ref().and_then(|c| c["frame"].as_i64()).unwrap_or(frame);
        for (i, c) in s.draft.checks.iter().enumerate() {
            if node.as_ref() != Some(&c.node) || c.frame.unwrap_or(opens) != frame || s.drawing.again == Some(i) {
                continue;
            }
            let on = s.check == Some(i);
            let r = on_screen(&view, c.area);
            let ink = if on { token::ACCENT } else { token::TEXT };
            painter.rect_stroke(r, 0.0, Stroke::new(3.0, Color32::from_black_alpha(130)), StrokeKind::Middle);
            painter.rect_stroke(r, 0.0, Stroke::new(if on { 2.0 } else { 1.0 }, ink), StrokeKind::Middle);
            let g = painter.layout_no_wrap(format!("{}", i + 1), theme::bold(12.0), token::ACCENT_INK);
            let tag = Rect::from_min_size(r.min - vec2(1.0, 18.0), g.size() + vec2(10.0, 4.0));
            painter.rect_filled(tag, 3.0, ink);
            painter.galley(tag.min + vec2(5.0, 2.0), g, token::ACCENT_INK);
        }
        if s.drawing.on {
            let Some(node) = node else { return };
            s.draw_new(ui, rect, &view, size, node, frame, opens);
        } else {
            s.move_picked(ui, rect, &view, size, node.as_deref());
        }
    }

    /// The list of checks, in its pane.
    pub(super) fn checks_panel(&mut self, ui: &mut Ui) {
        let shown = self.shown_node();
        let frame = self.frame;
        let Some(mut s) = self.studio.take() else { return };
        let mut wants: Wants = None;
        let mut look = None;
        egui::Frame::new().inner_margin(egui::Margin { left: 14, right: 12, top: 10, bottom: 8 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Picture checks").font(theme::bold(15.0)));
                if s.measures.busy() {
                    ui.spinner();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let may = shown.as_ref().is_some_and(|n| s.draft.nodes().contains(n))
                        && s.draft.checks.len() < MAX_CHECKS;
                    let text = if s.drawing.on { "Cancel" } else { "Draw a check" };
                    let b = if s.draft.checks.is_empty() && !s.drawing.on {
                        theme::main_button(text)
                    } else {
                        egui::Button::new(text)
                    };
                    let r = ui.add_enabled(may || s.drawing.on, b);
                    let why = if s.draft.checks.len() >= MAX_CHECKS {
                        "Twelve is the most."
                    } else {
                        "Put a node in the viewer first: click its eye."
                    };
                    if r.on_disabled_hover_text(why).clicked() {
                        s.drawing = Drawing { on: !s.drawing.on, ..Drawing::default() };
                    }
                });
            });
            if s.drawing.on {
                ui.label(RichText::new("Drag a box in the viewer, over what should change.").color(token::ACCENT));
            }
            egui::ScrollArea::vertical().id_salt("checks").auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                if s.draft.checks.is_empty() {
                    quiet(
                        ui,
                        "A check looks at a part of the learner’s picture, so any way of getting there passes. The \
                         start must fail one of them, and the answer must pass them all.",
                    );
                }
                if let Some(t) = s.measures.trouble.clone() {
                    crate::library::notice(ui, &t, token::WARN);
                }
                // One can be removed as it is drawn.
                let mut i = 0;
                while i < s.draft.checks.len() {
                    if let Some(to) = s.check_card(ui, i, shown.as_deref(), frame, &mut wants) {
                        look = Some(to);
                    }
                    i += 1;
                }
                s.verdict(ui);
            });
        });
        self.studio = Some(s);
        if let Some((node, at)) = look {
            let comp = self.session.comp();
            let id = comp.graph.nodes.iter().find(|(_, n)| n.name == node).map(|(id, _)| *id);
            if let Some(id) = id
                && shown.as_ref() != Some(&node)
            {
                let slot = self.viewer.shown.to_string();
                self.send(json!({"cmd": "viewer.set_slot", "slot": slot, "node": id}));
            }
            self.frame = at;
        }
        if let Some((at, label)) = wants {
            self.ask_help(&at, &label, &ui.ctx().clone());
        }
    }
}

impl Studio {
    /// A drag in the viewer draws a region: a check of the node shown.
    #[expect(clippy::too_many_arguments, reason = "where the viewer is, and what it shows")]
    fn draw_new(&mut self, ui: &Ui, rect: Rect, view: &View, size: [u32; 2], node: String, frame: i64, opens: i64) {
        let r = ui.interact(rect, ui.scope_id().with("draw a check"), Sense::click_and_drag());
        let r = r.on_hover_cursor(CursorIcon::Crosshair);
        let Some(p) = r.interact_pointer_pos().or(ui.input(|i| i.pointer.latest_pos())) else { return };
        if r.drag_started() {
            let from = ui.input(|i| i.pointer.press_origin()).unwrap_or(p);
            self.drawing.from = Some(view.to_image(from));
        }
        let Some(from) = self.drawing.from else { return };
        let area = region(from, view.to_image(p), size);
        let shape = on_screen(view, area);
        let painter = ui.painter_at(rect);
        painter.rect_filled(shape, 0.0, token::ACCENT.gamma_multiply(0.18));
        painter.rect_stroke(shape, 0.0, Stroke::new(2.0, token::ACCENT), StrokeKind::Middle);
        readout(&painter, p, format!("{} × {}", area[2] - area[0], area[3] - area[1]));
        if !r.drag_stopped() {
            return;
        }
        let again = self.drawing.again;
        self.drawing = Drawing::default();
        // A slip of the hand isn't a region.
        if shape.width().min(shape.height()) < 4.0 {
            return;
        }
        let frame = (frame != opens).then_some(frame);
        match again.and_then(|i| self.draft.checks.get_mut(i)) {
            Some(c) => (c.area, c.node, c.frame) = (area, node, frame),
            None => {
                let i = self.draft.checks.len();
                let c = DraftCheck { node, frame, area, within: Some(0.0), ..DraftCheck::default() };
                self.draft.checks.push(c);
                self.check = Some(i);
                self.measures.fresh = Some(i);
                self.find = Some(format!("checks[{i}].label"));
            }
        }
    }

    /// The picked check's region is moved by its inside and resized by its
    /// corners.
    fn move_picked(&mut self, ui: &Ui, rect: Rect, view: &View, size: [u32; 2], node: Option<&str>) {
        let Some(c) = self.check.and_then(|i| self.draft.checks.get_mut(i)) else { return };
        if node != Some(c.node.as_str()) {
            return;
        }
        let r = on_screen(view, c.area);
        let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()];
        let painter = ui.painter_at(rect);
        let id = ui.scope_id().with("the picked check");
        let grab = |k: usize, area: Rect, look: CursorIcon| {
            let r = ui.interact(area.intersect(rect), id.with(k), Sense::drag()).on_hover_cursor(look);
            let at = r.interact_pointer_pos();
            let from = ui.input(|i| i.pointer.press_origin()).or(at);
            (r.drag_started(), r.dragged(), r.drag_stopped(), from, at)
        };
        let mut done = vec![(4, grab(4, r, CursorIcon::Move))];
        for (k, p) in corners.iter().enumerate() {
            let look = if k % 2 == 0 { CursorIcon::ResizeNwSe } else { CursorIcon::ResizeNeSw };
            done.push((k, grab(k, Rect::from_center_size(*p, vec2(14.0, 14.0)), look)));
            painter.rect(
                Rect::from_center_size(*p, vec2(8.0, 8.0)),
                1.0,
                token::ACCENT,
                Stroke::new(1.0, token::BG),
                StrokeKind::Middle,
            );
        }
        for (k, (started, dragged, stopped, from, at)) in done {
            let at: Option<Pos2> = at;
            if started && let Some(p) = from {
                self.drawing.held = Some((k, view.to_image(p), c.area));
            }
            if let Some((held, from, [x0, y0, x1, y1])) = self.drawing.held
                && held == k
                && dragged
                && let Some(p) = at
            {
                let to = view.to_image(p);
                let by = [to[0] - from[0], to[1] - from[1]];
                let [x0, y0, x1, y1] = [x0, y0, x1, y1].map(f64::from);
                let [w, h] = size.map(f64::from);
                c.area = if k == 4 {
                    // All of it, kept whole inside the picture.
                    let (dx, dy) = (by[0].round().clamp(-x0, w - x1), by[1].round().clamp(-y0, h - y1));
                    region([x0 + dx, y0 + dy], [x1 + dx, y1 + dy], size)
                } else {
                    let still = [[x1, y1], [x0, y1], [x0, y0], [x1, y0]][k];
                    let moved = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]][k];
                    region(still, [(moved[0] + by[0]).round(), (moved[1] + by[1]).round()], size)
                };
                let [a, b, c, d] = c.area;
                readout(&painter, p, format!("{} × {}", c - a, d - b));
            }
            if stopped && self.drawing.held.is_some_and(|h| h.0 == k) {
                self.drawing.held = None;
            }
        }
    }

    /// A check: its name, and when it is picked, all there is to it. Gives
    /// the node and the frame to look at.
    fn check_card(
        &mut self,
        ui: &mut Ui,
        i: usize,
        shown: Option<&str>,
        frame: f64,
        wants: &mut Wants,
    ) -> Option<(String, f64)> {
        let on = self.check == Some(i);
        let opens = self.draft.comp.as_ref().and_then(|c| c["frame"].as_f64()).unwrap_or(frame);
        let mut look = None;
        let mut gone = false;
        super::card(ui, if on { token::ACCENT } else { token::LINE }, |ui| {
            let (sign, ink) = mark(self.measures.row(i));
            let c = &self.draft.checks[i];
            let name = if c.label.trim().is_empty() { "A check to name" } else { c.label.trim() }.to_owned();
            let head = ui
                .horizontal(|ui| {
                    ui.label(RichText::new(format!("{}", i + 1)).font(theme::mono()).color(token::ACCENT));
                    let back = egui::Layout::right_to_left(egui::Align::Center);
                    ui.with_layout(back, |ui| {
                        ui.label(RichText::new(sign).color(ink));
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            let text = RichText::new(&name).family(theme::semibold());
                            let r = ui.add(egui::Label::new(text).truncate().sense(Sense::click()));
                            r.widget_info(|| {
                                let name = format!("Check {}: {name}", i + 1);
                                egui::WidgetInfo::selected(egui::Role::Button, true, on, name)
                            });
                            r
                        })
                        .inner
                    })
                    .inner
                })
                .inner
                .on_hover_cursor(CursorIcon::PointingHand);
            if head.clicked() {
                self.check = if on { None } else { Some(i) };
                if !on {
                    let c = &self.draft.checks[i];
                    look = Some((c.node.clone(), c.frame.map_or(opens, |f| f as f64)));
                }
            }
            if !on {
                return;
            }
            let mut c = std::mem::take(&mut self.draft.checks[i]);
            let (a, b) = (format!("checks[{i}].label"), format!("checks[{i}].hint"));
            let f = Field::speech(&a, "What it looks for", "The light spills on the bricks", 1, 120);
            self.field(ui, &f, &mut c.label, wants);
            let f = Field::speech(&b, "When it fails, say", "What to look at, not the answer", 2, 300);
            self.field(ui, &f, &mut c.hint, wants);
            ui.add_space(4.0);
            let nodes = self.draft.nodes();
            ui.horizontal(|ui| {
                ui.label(RichText::new("On").color(token::MUTED));
                node_box(ui, &format!("check node {i}"), &mut c.node, &nodes);
                let at = c.frame.map_or(opens, |f| f as f64);
                if let Some(f) = c.frame {
                    ui.label(RichText::new(format!("at frame {f}")).color(token::MUTED));
                }
                let away = shown != Some(c.node.as_str()) || (at - frame).abs() > 0.5;
                if away && ui.small_button("Look at it").clicked() {
                    look = Some((c.node.clone(), at));
                }
            });
            self.region_row(ui, i, &mut c);
            self.rule(ui, i, &mut c);
            self.reading(ui, i, &c);
            if ui.small_button("Remove this check").clicked() {
                gone = true;
            }
            self.draft.checks[i] = c;
        });
        if gone {
            self.draft.checks.remove(i);
            self.check = None;
            self.measures.fresh = None;
        }
        look
    }

    /// The region in numbers, for the keyboard, and drawn again.
    fn region_row(&mut self, ui: &mut Ui, i: usize, c: &mut DraftCheck) {
        let f = self.draft.comp.as_ref().map(|c| &c["settings"]["format"]);
        let side = |k: &str, or: u32| f.and_then(|f| f[k].as_u64()).and_then(|v| u32::try_from(v).ok()).unwrap_or(or);
        let (w, h) = (side("width", 1920), side("height", 1080));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(RichText::new("Region").color(token::MUTED));
            let [x0, y0, x1, y1] = &mut c.area;
            for (v, range, name) in [
                (&mut *x0, 0..=w.saturating_sub(1), "Left"),
                (&mut *y0, 0..=h.saturating_sub(1), "Top"),
                (&mut *x1, 1..=w, "Right"),
                (&mut *y1, 1..=h, "Bottom"),
            ] {
                let r = ui.add(egui::DragValue::new(v).range(range));
                r.on_hover_text(name).accessible_name(name);
            }
            (*x1, *y1) = ((*x1).max(*x0 + 1), (*y1).max(*y0 + 1));
            let tip = "Drag a new box in the viewer, on the node it shows.";
            if ui.small_button("Draw again").on_hover_text(tip).clicked() {
                self.drawing = Drawing { on: true, again: Some(i), ..Drawing::default() };
            }
        });
    }

    /// What it asks, and the limits.
    fn rule(&mut self, ui: &mut Ui, i: usize, c: &mut DraftCheck) {
        let now = Rule::of(c);
        let mut to = now;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Must be").color(token::MUTED));
            crate::controls::select(ui, ("rule", i), "Must be", now.label(), ui.available_width().min(170.0), |ui| {
                for r in Rule::ALL {
                    ui.selectable_value(&mut to, r, r.label()).on_hover_text(r.about());
                }
            });
        });
        if to != now {
            let means = self.measures.row(i).and_then(|(s, a)| Some((mean(s)?, mean(a)?)));
            let (min, max) = means.map_or(([0.0; 3], [1.0; 3]), |(s, a)| limits(s, a));
            (c.within, c.min, c.max) = match to {
                Rule::Near => (Some(0.0), None, None),
                Rule::AtLeast => (None, Some(min), None),
                Rule::AtMost => (None, None, Some(max)),
                Rule::Between => (None, Some(min), Some(max)),
            };
            self.measures.fresh = (to == Rule::Near).then_some(i);
        }
        if let Some(w) = &mut c.within {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Off by at most").color(token::MUTED));
                let r = ui.add(egui::DragValue::new(w).range(0.0..=1000.0).speed(0.001).max_decimals(4));
                r.accessible_name("Off by at most").on_hover_text(
                    "The average difference from the answer, where 1 is as bright as white paper. Smaller is stricter.",
                );
            });
        }
        for (name, v) in [("At least", &mut c.min), ("At most", &mut c.max)] {
            let Some(v) = v else { continue };
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(RichText::new(name).color(token::MUTED));
                for (x, k) in v.iter_mut().zip(["R", "G", "B"]) {
                    let r = ui.add(egui::DragValue::new(x).speed(0.002).max_decimals(4).prefix(format!("{k} ")));
                    r.accessible_name(format!("{name} {k}"));
                }
            });
        }
    }

    /// What it measures now, at the start and at the answer.
    fn reading(&self, ui: &mut Ui, i: usize, c: &DraftCheck) {
        let Some((start, answer)) = self.measures.row(i) else {
            let text = if self.measures.busy() { "Measuring…" } else { "Not measured yet." };
            quiet(ui, text);
            return;
        };
        let value = |r: &Json| match (r["value"]["off"].as_f64(), mean(r)) {
            (Some(off), _) => format!("off by {}", tidy(off)),
            (None, Some(m)) => m.map(|x| format!("{:.3}", x)).join(" "),
            _ => r["hint"].as_str().unwrap_or("can’t be measured").to_owned(),
        };
        let passes = |r: &Json| r["pass"] == json!(true);
        let line = |ui: &mut Ui, what: &str, r: &Json, said: &str, ink: Color32| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(what).color(token::MUTED));
                ui.label(RichText::new(value(r)).font(theme::mono()));
                ui.label(RichText::new(said).color(ink));
            });
        };
        let (said, ink) =
            if passes(start) { ("passes already", token::MUTED) } else { ("fails, as it should", token::OK) };
        line(ui, "Start", start, said, ink);
        let (said, ink) = if passes(answer) { ("passes", token::OK) } else { ("fails: loosen it", token::ERROR) };
        line(ui, "Answer", answer, said, ink);
        let same = match c.within {
            Some(_) => start["value"]["off"].as_f64().is_some_and(|o| o < SAME),
            None => mean(start).zip(mean(answer)).is_some_and(|(s, a)| (0..3).all(|i| (s[i] - a[i]).abs() < SAME)),
        };
        if same && !self.draft.answer.is_empty() {
            quiet(ui, "The answer hardly changes this part. That is good for what should stay as it is.");
        }
    }

    /// How the checks do together.
    fn verdict(&self, ui: &mut Ui) {
        let n = self.draft.checks.len();
        if n == 0 || self.measures.start.len() != n {
            return;
        }
        let all = |rows: &[Json]| rows.iter().all(|r| r["pass"] == json!(true));
        let (text, ink) = if self.draft.answer.is_empty() {
            ("Record the answer to see what the checks make of it.", token::MUTED)
        } else if !all(&self.measures.answer) {
            ("The answer must pass every check.", token::ERROR)
        } else if all(&self.measures.start) {
            ("The start passes already: draw a check over something the answer changes.", token::WARN)
        } else {
            ("The start fails and the answer passes.", token::OK)
        };
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(text).color(ink)).wrap());
    }
}

#[cfg(test)]
mod tests {
    use egui::pos2;

    use super::*;

    #[test]
    fn a_region_is_whole_pixels_inside_the_picture() {
        assert_eq!(region([10.2, 5.9], [4.1, 20.0], [100, 50]), [4, 5, 11, 20]);
        assert_eq!(region([-9.0, 60.0], [200.0, 70.0], [100, 50]), [0, 49, 100, 50]);
        assert_eq!(region([3.0, 3.0], [3.0, 3.0], [100, 50]), [3, 3, 4, 4]);
    }

    #[test]
    fn limits_let_the_answer_through_and_not_the_start() {
        let (start, answer) = ([0.1, 0.5, 0.2], [0.5, 0.1, 0.2]);
        let (min, max) = limits(start, answer);
        assert!((0..3).all(|i| min[i] <= answer[i] && answer[i] <= max[i]), "{min:?} {max:?}");
        assert!(start[0] < min[0] && start[1] > max[1]);
        assert_eq!((tidy(0.012_345), tidy(123.4), tidy(0.0)), (0.012, 120.0, 0.0));
    }

    #[test]
    fn a_region_lies_where_it_was_drawn() {
        let vp = protostar_gpu::Viewport { width: 800, height: 600, zoom: 2.0, centre: [50.0, 25.0] };
        let v = View { rect: Rect::from_min_size(pos2(10.0, 10.0), vec2(400.0, 300.0)), ppp: 2.0, vp };
        let r = on_screen(&v, [10, 10, 30, 20]);
        assert_eq!(region(v.to_image(r.min), v.to_image(r.max), [100, 50]), [10, 10, 30, 20]);
    }
}
