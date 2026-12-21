// SPDX-License-Identifier: MIT OR Apache-2.0
//! TimeOffset in Properties. Both lanes use the shot's frame axis. Only a
//! real source frame gets a connector. Endpoint holds are output states.

use egui::{Align, Align2, FontId, Layout, RichText, Sense, Stroke, Ui, pos2, vec2};
use protostar_graph::comp::Frames;
use protostar_graph::{Id, Node, ParamValue, Plain};

use super::{Footage, Timing};
use crate::ask::Ask;
use crate::controls;
use crate::fields::{Face, Fields, Number, Out};
use crate::props::{PropScene, Row};
use crate::theme::{self, token};
use crate::time::Axis;

pub(crate) fn is_offset(scene: &PropScene<'_>, row: &Row) -> bool {
    row.param == "frames" && scene.comp.node(row.node).is_some_and(|n| n.ty.is("protostar.time-offset"))
}

/// Leave the slider's scale fixed throughout a drag, even for a shot
/// numbered well beyond the manifest's usual ±100 frames.
pub(crate) fn rail_range(scene: &PropScene<'_>, default: [f64; 2]) -> [f64; 2] {
    let Some(f) = scene.footage.filter(|f| f.whole.is_none()) else { return default };
    let shift = scene.comp.settings.frames.first.abs_diff(f.first) as f64;
    let span = (shift * 1.2 / 100.0).ceil() * 100.0;
    [default[0].min(-span), default[1].max(span)]
}

fn help_key(node: Id) -> egui::Id {
    egui::Id::unique(("offset calculation", node))
}

pub(crate) fn info(ui: &mut Ui, node: Id) {
    let (rect, r) = ui.allocate_exact_size(vec2(19.0, 24.0), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Frame calculation"));
    let key = help_key(node);
    let open = ui.data(|d| d.get_temp::<bool>(key).unwrap_or_default());
    let ink = if open || r.hovered() || r.has_focus() { token::STAGED } else { token::MUTED };
    ui.painter().circle_stroke(rect.center(), 5.8, Stroke::new(1.2, ink));
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, "i", theme::bold(10.0), ink);
    if r.on_hover_text("Show the frame calculation").clicked() {
        ui.data_mut(|d| d.insert_temp(key, !open));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Sample {
    Frame(i64),
    Hold(i64),
    Black,
    Missing,
}

fn sample(f: &Footage, read: &Node, request: i64) -> Sample {
    if (f.first..=f.last).contains(&request) {
        if f.sparse.as_ref().is_some_and(|frames| frames.binary_search(&request).is_err()) {
            return Sample::Missing;
        }
        return Sample::Frame(request);
    }
    let side = if request < f.first { "before" } else { "after" };
    if read.params.get(side).and_then(|v| v.at(request as f64)).is_some_and(|v| v.as_str() == Some("black")) {
        return Sample::Black;
    }
    Sample::Hold(request.clamp(f.first, f.last))
}

#[derive(Clone, Copy, Debug)]
struct Map<'a> {
    clip: &'a Footage,
    shot: Frames,
    here: i64,
    by: i64,
    request: i64,
    result: Sample,
    fixed: bool,
}

impl Map<'_> {
    /// A keyed or expression-driven shift at the playhead need not apply
    /// to any other frame. Never extend it across the shot.
    fn outside(&self) -> Option<&'static str> {
        if !self.fixed {
            None
        } else if self.clip.last.saturating_add(self.by) < self.shot.first {
            Some("Ends before the shot starts")
        } else if self.clip.first.saturating_add(self.by) > self.shot.last {
            Some("Starts after the shot ends")
        } else {
            None
        }
    }

    fn edge(&self, comp: i64) -> String {
        let n = comp.saturating_sub(self.by);
        if self.fixed && (self.clip.first..=self.clip.last).contains(&n) { n.to_string() } else { String::new() }
    }

    fn summary(&self) -> (String, Option<String>) {
        let state = match self.result {
            Sample::Frame(n) => return (format!("Comp {} → Input {n}", self.here), None),
            Sample::Hold(n) => format!("Holding frame {n}"),
            Sample::Black => "Returning black".into(),
            Sample::Missing => "Missing source frame".into(),
        };
        (format!("Requested {}", self.request), Some(state))
    }

    fn lanes(&self, ui: &mut Ui, asks: &mut Vec<Ask>) {
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width().max(20.0), 64.0), Sense::click_and_drag());
        let Frames { first, last } = self.shot;
        let font = FontId::monospace(11.5);
        let edge = [first.to_string(), last.to_string(), self.edge(first), self.edge(last)];
        let chars = edge.iter().map(String::len).max().unwrap_or(0) as f32;
        let pad = chars * 7.0 + 9.0;
        let labels = rect.width() >= 2.0 * pad + 42.0;
        let line = rect.shrink2(vec2(if labels { pad } else { 5.0 }, 0.0));
        let axis = Axis::over(line.x_range(), first, last);
        let x_at = |x| axis.frame(x).round().clamp(first as f64, last as f64);
        let range = [first as f64, last as f64];
        if let Some(to) = controls::rail_adjust(ui, &response, "Scrub comp frame", self.here as f64, range, true, true)
        {
            if to.is_finite() {
                asks.push(Ask::Frame(to.round().clamp(range[0], range[1])));
            }
        } else if response.is_pointer_button_down_on()
            && let Some(p) = response.interact_pointer_pos()
        {
            asks.push(Ask::Frame(x_at(p.x)));
        }
        if let Some(p) = response.hover_pos() {
            response.clone().on_hover_text(format!("Comp {}", x_at(p.x)));
        }
        let p = &ui.painter_at(rect);
        if response.has_focus() {
            p.rect_stroke(rect, 4., Stroke::new(1., token::ACCENT), egui::StrokeKind::Inside);
        }
        let (top, bottom) = (rect.top() + 15.0, rect.bottom() - 15.0);
        let ticks = |y: f32, sign: f32| {
            p.hline(line.x_range(), y, Stroke::new(2.0, token::RAIL));
            let divisions = (line.width() / 18.0).clamp(2.0, 20.0) as i32;
            for i in 0..=divisions {
                let x = line.left() + line.width() * i as f32 / divisions as f32;
                let h = if i % 5 == 0 { 6.0 } else { 3.0 };
                p.line_segment([pos2(x, y), pos2(x, y + sign * h)], Stroke::new(1.0, token::FIELD_HOVER));
            }
        };
        let ends = |y, i: usize| {
            if labels {
                p.text(pos2(line.left() - 9.0, y), Align2::RIGHT_CENTER, &edge[i], font.clone(), token::MUTED);
                p.text(pos2(line.right() + 9.0, y), Align2::LEFT_CENTER, &edge[i + 1], font.clone(), token::MUTED);
            }
        };
        ticks(top, -1.0);
        ends(top, 0);
        if let Some(reason) = self.outside() {
            let short = if self.request > self.clip.last { "Before shot" } else { "After shot" };
            let text = if rect.width() < 190.0 { short } else { reason };
            let label =
                p.text(pos2(rect.left(), bottom), Align2::LEFT_CENTER, text, FontId::proportional(12.0), token::MUTED);
            if label.right() + 10.0 < rect.right() {
                p.hline(label.right() + 10.0..=rect.right(), bottom, Stroke::new(1.0, token::LINE));
            }
        } else {
            ticks(bottom, 1.0);
            ends(bottom, 2);
            if self.fixed {
                let start = self.clip.first.saturating_add(self.by).max(first);
                let end = self.clip.last.saturating_add(self.by).min(last);
                let tint = token::STAGED.gamma_multiply(0.6);
                let paint = |a: i64, b: i64| {
                    let x1 = axis.start(a as f64);
                    let x2 = axis.start(b as f64 + 1.0);
                    p.hline(x1..=x2, bottom, Stroke::new(3.0, tint));
                };
                if let Some(files) = &self.clip.sparse {
                    // Visit only the visible files and batch contiguous runs.
                    let lo = files.partition_point(|n| n.saturating_add(self.by) < start);
                    let hi = files.partition_point(|n| n.saturating_add(self.by) <= end);
                    for run in files[lo..hi].chunk_by(|a, b| a.checked_add(1) == Some(*b)) {
                        paint(run[0].saturating_add(self.by), run[run.len() - 1].saturating_add(self.by));
                    }
                } else {
                    paint(start, end);
                }
            }
        }
        if (first..=last).contains(&self.here) {
            let x = axis.at(self.here as f64);
            if matches!(self.result, Sample::Frame(_)) {
                p.vline(x, top..=bottom, Stroke::new(1.6, token::STAGED));
                p.circle_filled(pos2(x, bottom), 6.0, inset());
                p.circle_filled(pos2(x, bottom), 4.5, token::STAGED);
            }
            let tip = pos2(x, top);
            let points = [(-5., -12.), (5., -12.), (5., -7.), (0., -2.), (-5., -7.)];
            p.add(egui::Shape::convex_polygon(
                points.map(|(a, b)| tip + vec2(a, b)).to_vec(),
                token::ACCENT,
                Stroke::NONE,
            ));
            p.vline(x, top - 3.0..=top + 3.0, Stroke::new(1.8, token::ACCENT));
        }
    }
}

fn playhead(ui: &mut Ui, fields: &mut Fields, row: &Row, map: &Map<'_>, asks: &mut Vec<Ask>) {
    let key = format!("timing.{}", row.node);
    let number = Number { value: map.here as f64, speed: 1.0, whole: true };
    let (out, _) = fields.show(ui, &key, "Comp frame", &map.here.to_string(), Face::number(54.0), Some(number));
    let target = match out {
        Out::Quiet => return,
        Out::Typed(t) => match t.trim().parse::<i64>() {
            Ok(f) => {
                fields.taken(&key);
                f
            }
            Err(_) => {
                fields.refused(&key, "Enter a whole frame number.".into());
                return;
            }
        },
        Out::Dragged(v) | Out::Stepped(v) => v.round() as i64,
    };
    asks.push(Ask::Frame(target.clamp(map.shot.first, map.shot.last) as f64));
}

fn inset() -> egui::Color32 {
    token::SURFACE_1.lerp_to_gamma(token::WINDOW, 0.6)
}

fn footer(ui: &mut Ui, scene: &PropScene<'_>, row: &Row, map: &Map<'_>, disabled: bool, asks: &mut Vec<Ask>) {
    let (request, state) = map.summary();
    let target = map.shot.first.checked_sub(map.clip.first);
    // Reserve the same space for a held and a valid frame. Scrubbing
    // across the cut must not move the alignment button under the pointer.
    let narrow = ui.available_width() < 460.0;
    let action = |ui: &mut Ui| {
        ui.set_min_height(26.);
        if disabled {
            ui.colored_label(token::MUTED, "Bypassed");
        } else if row.stored.has_expr() {
            ui.colored_label(token::MUTED, "Expression · At playhead");
        } else if let Some(by) = target {
            if map.by == by {
                let label = if map.fixed { "Aligned to shot" } else { "Aligned here" };
                if !narrow {
                    ui.colored_label(token::OK, label);
                } else {
                    ui.add_space((ui.available_width() - 126.).max(0.) * 0.5);
                }
                let (rect, _) = ui.allocate_exact_size(vec2(14., 16.), Sense::hover());
                let p = rect.center();
                let stroke = Stroke::new(1.6, token::OK);
                ui.painter().line_segment([p + vec2(-5., 0.), p + vec2(-2., 3.)], stroke);
                ui.painter().line_segment([p + vec2(-2., 3.), p + vec2(5., -4.)], stroke);
                if narrow {
                    ui.colored_label(token::OK, label);
                }
            } else {
                let label = if map.fixed { "Align to shot" } else { "Set at playhead" };
                let tip = if map.fixed {
                    format!(
                        "Show source {} at comp {}. Set the offset to {by:+} frames.",
                        map.clip.first, map.shot.first
                    )
                } else {
                    format!("Key {by:+} frames at {}. Keep the other keys.", map.here)
                };
                let mut text = egui::text::LayoutJob::default();
                text.append(label, 0., egui::TextFormat::simple(theme::bold(12.), token::TEXT));
                text.append(&format!("  {by:+}f"), 0., egui::TextFormat::simple(theme::mono(), token::STAGED));
                let button =
                    egui::Button::new(text).min_size(vec2(if narrow { ui.available_width() } else { 0. }, 26.));
                if ui.add(button).on_hover_text(tip).clicked() {
                    asks.push(Ask::send(row.set(&Plain::Int(by), scene.frame)));
                }
            }
        }
    };
    let status = |ui: &mut Ui| {
        ui.colored_label(if state.is_none() { token::STAGED } else { token::MUTED }, &request);
        if let Some(s) = &state {
            if matches!(map.result, Sample::Hold(_)) {
                let (rect, _) = ui.allocate_exact_size(vec2(10., 14.), Sense::hover());
                for dx in [-2., 2.] {
                    ui.painter().vline(rect.center().x + dx, rect.y_range().shrink(2.), Stroke::new(2., token::ACCENT));
                }
            }
            ui.colored_label(token::ACCENT, s);
        }
    };
    if narrow {
        let needed = ui.painter().layout_no_wrap(request.clone(), theme::body(), token::TEXT).size().x
            + state
                .as_ref()
                .map_or(0., |s| ui.painter().layout_no_wrap(s.clone(), theme::body(), token::TEXT).size().x + 28.);
        ui.horizontal_wrapped(|ui| {
            ui.add_space((ui.available_width() - needed).max(0.) * 0.5);
            status(ui);
        });
        ui.horizontal(action);
    } else {
        ui.horizontal(|ui| {
            status(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), action);
        });
    }
}

/// If the input is not a plain Read, keep the actual input request visible.
/// In particular, never offer a second placement over an already placed Read.
pub(crate) fn panel(
    ui: &mut Ui,
    scene: &PropScene<'_>,
    node: &Node,
    row: &Row,
    fields: &mut Fields,
    asks: &mut Vec<Ask>,
) {
    let Some(value) = row.value.as_ref().and_then(Plain::as_f64) else { return };
    let frame = scene.frame;
    let by = if node.disabled { 0 } else { value.round() as i64 };
    let input = node.inputs.get("in").and_then(Option::as_ref).and_then(|s| scene.comp.node(s.node));
    let detail = Timing::Shift(by).detail(node, frame);
    let outside = node.time.is_some_and(|t| frame < t.first as f64 || frame > t.last as f64);
    let local = frame - if node.disabled { 0. } else { node.time.map_or(0., |t| t.offset as f64) };
    let source = local - if outside { 0. } else { by as f64 };
    let f = scene.footage.filter(|f| f.whole.is_none());
    let read = input.filter(|i| i.ty.is("protostar.read") && !i.disabled);
    if let (Some(clip), Some(read)) = (f, read)
        && read.time.is_none()
        && node.time.is_none()
    {
        let request = source.round() as i64;
        let map = Map {
            clip,
            shot: scene.comp.settings.frames,
            here: frame.round() as i64,
            by,
            request,
            result: sample(clip, read, request),
            fixed: node.disabled || matches!(row.stored, ParamValue::Const(_)),
        };
        ui.add_space(7.);
        egui::Frame::new().fill(inset()).corner_radius(6.).inner_margin(10).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(7., 5.);
            ui.horizontal(|ui| {
                let width = if ui.available_width() >= 400.0 { 118. } else { 106. };
                ui.allocate_ui_with_layout(vec2(width, 64.), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing.y = 8.;
                    ui.horizontal(|ui| {
                        ui.label("Comp");
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            playhead(ui, fields, row, &map, asks);
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.set_min_height(26.);
                        ui.label("Source");
                        let (show, ink) = match map.result {
                            Sample::Frame(n) => (n.to_string(), token::STAGED),
                            _ if map.outside().is_some() => (format!("{}–{}", clip.first, clip.last), token::MUTED),
                            _ => ("—".into(), token::MUTED),
                        };
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add(egui::Label::new(RichText::new(show).font(theme::mono()).color(ink)).truncate());
                        });
                    });
                });
                map.lanes(ui, asks);
            });
            fields.show_error(ui, &format!("timing.{}", row.node));
            ui.separator();
            footer(ui, scene, row, &map, node.disabled, asks);
        });
    } else {
        ui.colored_label(token::STAGED, detail);
        if input.is_none() {
            ui.small("Connect a Read or another image to shift its frames.");
        } else if let Some(read) = read
            && let Some(t) = read.time
        {
            let outside = source < t.first as f64 || source > t.last as f64;
            if by != 0 && (outside || t.offset != 0) {
                let result = if outside {
                    format!("Input {} falls outside {}–{} and is transparent.", source.round() as i64, t.first, t.last)
                } else {
                    format!("Together they request source frame {}.", (source - t.offset as f64).round() as i64)
                };
                let text = format!(
                    "{} already has a placement ({:+}f). {result} Reset placement on that Read to use TimeOffset alone.",
                    read.name, t.offset
                );
                ui.add(egui::Label::new(RichText::new(text).small().color(token::WARN)).wrap());
            } else {
                ui.small(format!("{} has a placement of {:+}f · Active {}–{}", read.name, t.offset, t.first, t.last));
            }
        } else if input.is_some_and(|n| n.disabled && n.ty.is("protostar.read")) {
            ui.colored_label(token::WARN, "Read is disabled · Transparent");
        } else if !node.disabled && node.time.is_none() {
            ui.small("Offset = destination frame − original frame. For 1 at 1001, enter 1000.");
        }
    }
    if ui.data(|d| d.get_temp::<bool>(help_key(row.node)).unwrap_or_default()) {
        if node.disabled || outside {
            ui.small("The offset is bypassed at this frame.");
        } else {
            let operand = if by < 0 { format!("({by})") } else { by.to_string() };
            ui.small(format!(
                "Input frame = {} − {operand} = {}. Positive offsets move action later.",
                local.round() as i64,
                source.round() as i64
            ));
        }
    }
}
