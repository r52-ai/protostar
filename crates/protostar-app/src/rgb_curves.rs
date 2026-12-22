// SPDX-License-Identifier: MIT OR Apache-2.0
//! Scene-linear RGB transfer curves in Properties. Only selection and the
//! editor viewport are local. All changes go through param.set, including
//! every sample of a drag, so preview, undo and scripting stay in step.

use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use protostar_graph::curve;
use protostar_nodes::curves::{CHANNELS, Transfer};

use crate::ask::Ask;
use crate::controls;
use crate::fields::{Face, Fields, Number, Out, show_number};
use crate::props::{Row, touch};
use crate::theme::token;

const INK: [Color32; 4] = [token::TEXT, Color32::from_rgb(255, 132, 125), token::OK, Color32::from_rgb(122, 178, 255)];
const LABELS: [&str; 4] = ["RGB", "Red", "Green", "Blue"];

#[derive(Clone, Copy, Default, PartialEq)]
enum View {
    #[default]
    Unit,
    Hdr,
    Fit,
}

#[derive(Clone, Default)]
struct Editor {
    channel: usize,
    selected: usize,
    view: View,
    /// Keep the plot still during a drag, even in Fit.
    dragging: Option<[f64; 2]>,
}

fn bounds(view: View, pts: &[[f64; 2]]) -> [f64; 2] {
    match view {
        View::Unit => [0., 1.],
        View::Hdr => [-1., 4.],
        View::Fit => pts.iter().flatten().fold([0_f64, 1_f64], |[lo, hi], v| [lo.min(*v), hi.max(*v)]),
    }
}

fn nearest(pts: &[[f64; 2]], pos: Pos2, screen: impl Fn([f64; 2]) -> Pos2) -> Option<usize> {
    pts.iter()
        .enumerate()
        .map(|(i, p)| (i, screen(*p).distance(pos)))
        .filter(|&(_, d)| d <= 9.)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

fn insert(pts: &mut Vec<[f64; 2]>, p: [f64; 2]) -> Option<usize> {
    if pts.len() >= curve::MAX_POINTS {
        return None;
    }
    let i = pts.partition_point(|q| q[0] < p[0]);
    pts.insert(i, p);
    if curve::points(&curve::value(pts)).is_err() {
        pts.remove(i);
        return None;
    }
    Some(i)
}

fn constrain(pts: &[[f64; 2]], i: usize, p: [f64; 2]) -> [f64; 2] {
    // Stay far enough apart that neighbouring inputs remain distinct
    // after conversion to f32 in both renderers.
    let gap = |x: f64| (2. * curve::MIN_STEP).max(x.abs() * f64::from(f32::EPSILON));
    let mut x = p[0].clamp(-curve::LIMIT, curve::LIMIT);
    if i > 0 {
        let left = pts[i - 1][0];
        x = x.max((left + gap(left)).min(pts[i][0]));
    }
    if i + 1 < pts.len() {
        let right = pts[i + 1][0];
        x = x.min((right - gap(right)).max(pts[i][0]));
    }
    [x, p[1].clamp(-curve::LIMIT, curve::LIMIT)]
}

struct Panel<'a> {
    row: &'a Row,
    frame: f64,
    smooth: bool,
    outside: &'a str,
    panel_height: f32,
}

impl Panel<'_> {
    fn send(&self, pts: &[[f64; 2]], fields: &mut Fields, asks: &mut Vec<Ask>, drag: bool) {
        touch(self.row, fields);
        let request = self.row.set(&curve::value(pts), self.frame);
        let what = format!("{} curve", self.row.label());
        asks.push(if drag { Ask::Drag { what, request } } else { Ask::send(request) });
    }

    fn plot(&self, ui: &mut Ui, state: &mut Editor, pts: &mut Vec<[f64; 2]>, fields: &mut Fields, asks: &mut Vec<Ask>) {
        let width = ui.available_width().max(60.);
        // Leave room for channel tabs, point actions and precise entry in Flow.
        let height = (width * 0.72).min(self.panel_height - 92.).clamp(124., 266.);
        let (outer, response) = ui.allocate_exact_size(vec2(width, height), Sense::click_and_drag());
        let response = response.accessible_name("Curve plot").on_hover_cursor(egui::CursorIcon::Crosshair);
        let range = state.dragging.unwrap_or_else(|| bounds(state.view, pts));
        let [lo, hi] = range;
        let rect = Rect::from_min_max(outer.min + vec2(35., 11.), outer.max - vec2(14., 22.));
        let unit = |x: f64| ((x - lo) / (hi - lo)) as f32;
        let screen =
            |[x, y]: [f64; 2]| pos2(rect.left() + rect.width() * unit(x), rect.bottom() - rect.height() * unit(y));
        let coord = |pos: Pos2| {
            let inverse = |t: f32| (lo + f64::from(t.clamp(0., 1.)) * (hi - lo)).clamp(-curve::LIMIT, curve::LIMIT);
            [inverse((pos.x - rect.left()) / rect.width()), inverse((rect.bottom() - pos.y) / rect.height())]
        };
        if response.drag_started() {
            state.dragging = None;
            if let Some(i) = ui.input(|i| i.pointer.press_origin()).and_then(|p| nearest(pts, p, screen)) {
                state.selected = i;
                state.dragging = Some(range);
                touch(self.row, fields);
            }
        }
        if response.dragged()
            && state.dragging.is_some()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let mut point = coord(pos);
            // An end point can be lifted vertically without shifting black or white.
            if state.selected == 0 || state.selected + 1 == pts.len() {
                point[0] = pts[state.selected][0];
            }
            let p = constrain(pts, state.selected, point);
            if p != pts[state.selected] {
                pts[state.selected] = p;
                self.send(pts, fields, asks, true);
            }
        }
        if !response.dragged() {
            state.dragging = None;
        }
        if response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            if let Some(i) = nearest(pts, pos, screen) {
                state.selected = i;
                touch(self.row, fields);
            } else if rect.contains(pos)
                && let Some(i) = insert(pts, coord(pos))
            {
                state.selected = i;
                self.send(pts, fields, asks, false);
            }
        }
        let paint = ui.painter_at(outer);
        paint.rect_filled(outer, 4., token::FIELD);
        let divisions = if state.view == View::Hdr { 5 } else { 4 };
        for n in 0..=divisions {
            let v = lo + (hi - lo) * f64::from(n) / f64::from(divisions);
            let p = screen([v, v]);
            let line =
                Stroke::new(1., if n == 0 || n == divisions || v == 0. { token::RAIL } else { token::SURFACE_2 });
            paint.vline(p.x, rect.y_range(), line);
            paint.hline(rect.x_range(), p.y, line);
            if n == 0 || n == divisions || (n * 2 == divisions && width >= 220.) || (state.view == View::Hdr && v == 0.)
            {
                let label = show_number(v, 2);
                let font = FontId::monospace(10.);
                paint.text(pos2(rect.left() - 10., p.y), Align2::RIGHT_CENTER, &label, font.clone(), token::MUTED);
                let align = if n == divisions { Align2::RIGHT_TOP } else { Align2::CENTER_TOP };
                paint.text(pos2(p.x, rect.bottom() + 4.), align, label, font, token::MUTED);
            }
        }
        let graph = ui.painter_at(rect.expand(0.5));
        graph.line_segment([rect.left_bottom(), rect.right_top()], Stroke::new(1., token::RAIL_FILL));
        let active = screen(pts[state.selected]);
        if rect.contains(active) {
            graph.vline(active.x, rect.y_range(), Stroke::new(1., token::RAIL));
            graph.hline(rect.x_range(), active.y, Stroke::new(1., token::RAIL));
        }
        let colour = INK[state.channel];
        let curve = Transfer::new(pts);
        let mut xs: Vec<f64> = (0..=256).map(|i| lo + (hi - lo) * f64::from(i) / 256.).collect();
        xs.extend(pts.iter().map(|p| p[0]).filter(|x| (lo..=hi).contains(x)));
        xs.sort_unstable_by(f64::total_cmp);
        let line =
            xs.into_iter().map(|x| screen([x, f64::from(curve.sample(x as f32, self.smooth, self.outside))])).collect();
        graph.add(egui::Shape::line(line, Stroke::new(1.8, colour)));
        for (i, p) in pts.iter().enumerate() {
            let at = screen(*p);
            if !rect.expand(0.5).contains(at) {
                continue;
            }
            if i == state.selected {
                paint.circle(at, 5., token::ACCENT, Stroke::new(1.5, token::FIELD));
                paint.circle_stroke(at, 6., Stroke::new(1., token::ACCENT));
            } else {
                paint.circle(at, 4., token::FIELD, Stroke::new(1.6, colour));
            }
        }
        if let Some(pos) = response.hover_pos().filter(|p| rect.contains(*p)) {
            let [x, y] = coord(pos);
            response
                .on_hover_text(format!("Input {x:.4}   Output {y:.4}\nClick to add a point. Drag a point to move it."));
        }
    }

    fn values(&self, ui: &mut Ui, state: &mut Editor, pts: &[[f64; 2]], fields: &mut Fields, asks: &mut Vec<Ask>) {
        let i = state.selected;
        let mut errors = Vec::new();
        let w = ((ui.available_width() - 106.) / 2.).clamp(52., 105.);
        ui.horizontal_wrapped(|ui| {
            for (axis, name) in ["Input", "Output"].iter().enumerate() {
                let key = format!("curve.{}.{}.{i}.{axis}", self.row.node, self.row.param);
                let value = pts[i][axis];
                let number = Number { value, speed: 0.002, whole: false };
                ui.label(*name);
                let (out, response) = fields.show(
                    ui,
                    &key,
                    &format!("Curve {name}"),
                    &show_number(value, 5),
                    Face::number(w),
                    Some(number),
                );
                if response.has_focus() {
                    touch(self.row, fields);
                }
                let mut changed = pts.to_vec();
                let request = |v: f64| {
                    let mut p = pts[i];
                    p[axis] = v;
                    let mut values = pts.to_vec();
                    values[i] = constrain(pts, i, p);
                    self.row.set(&curve::value(&values), self.frame)
                };
                match out {
                    Out::Typed(text) => {
                        if let Ok(v) = text.trim().parse::<f64>()
                            && v.is_finite()
                            && v.abs() <= curve::LIMIT
                        {
                            changed[i][axis] = v;
                            let value = curve::value(&changed);
                            match curve::points(&value) {
                                Ok(_) => {
                                    let [lo, hi] = bounds(state.view, pts);
                                    if !(lo..=hi).contains(&v) {
                                        state.view = View::Fit;
                                    }
                                    asks.push(Ask::Typed {
                                        field: key.clone(),
                                        request: self.row.set(&value, self.frame),
                                    });
                                }
                                Err(e) => fields.refused(&key, e),
                            }
                        } else {
                            fields.refused(
                                &key,
                                format!("Enter a number between −{} and {}.", curve::LIMIT, curve::LIMIT),
                            );
                        }
                    }
                    Out::Dragged(v) => asks.push(Ask::Drag { what: key.clone(), request: request(v) }),
                    Out::Stepped(v) => asks.push(Ask::Step { what: key.clone(), request: request(v) }),
                    Out::Quiet => {}
                }
                if fields.error(&key).is_some() {
                    errors.push(key);
                }
            }
        });
        for k in errors {
            fields.show_error(ui, &k);
        }
    }
}

pub(crate) fn show(
    ui: &mut Ui,
    rows: &[Row],
    visible: &[&Row],
    frame: f64,
    panel_height: f32,
    fields: &mut Fields,
    asks: &mut Vec<Ask>,
) {
    let id = ui.make_persistent_id(("rgb curves", visible[0].node));
    let mut state = ui.data_mut(|d| d.get_temp::<Editor>(id)).unwrap_or_default();
    let channel = |k: usize| visible.iter().copied().find(|r| r.param == CHANNELS[k]);
    if channel(state.channel).is_none() {
        state.channel = CHANNELS.iter().position(|&n| n == visible[0].param).unwrap_or(0);
        state.selected = 0;
    }
    let width = ui.available_width();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.;
        for (i, label) in LABELS.iter().enumerate() {
            let Some(r) = channel(i) else { continue };
            let text = if width < 300. && i > 0 { &label[..1] } else { *label };
            let label = if r.changed() { format!("{text} •") } else { text.into() };
            let b = ui.selectable_label(state.channel == i, RichText::new(label).color(INK[i]));
            if b.on_hover_text(r.spec.tip.as_deref().unwrap_or_default()).clicked() {
                state.channel = i;
                state.selected = 0;
                touch(r, fields);
            }
        }
        let label = match state.view {
            View::Unit => "0–1",
            View::Hdr => "HDR",
            View::Fit => "Fit",
        };
        controls::select(ui, "curve range", "Curve range", label, 68., |ui| {
            ui.selectable_value(&mut state.view, View::Unit, "0–1");
            ui.selectable_value(&mut state.view, View::Hdr, "HDR  −1 to 4");
            ui.selectable_value(&mut state.view, View::Fit, "Fit points");
        })
        .on_hover_text("Change the editor scale without changing any pixels.");
    });
    let Some(row) = channel(state.channel) else { return };
    let Some(mut pts) = row.value.as_ref().and_then(|v| curve::points(v).ok()) else {
        ui.colored_label(token::WARN, "Invalid points. Reset the node to restore the diagonal.");
        return;
    };
    state.selected = state.selected.min(pts.len() - 1);
    let setting = |key: &str| rows.iter().find(|r| r.param == key).and_then(|r| r.value.as_ref()?.as_str());
    let panel = Panel {
        row,
        frame,
        panel_height,
        smooth: setting("interpolation") != Some("linear"),
        outside: setting("outside").unwrap_or("offset"),
    };
    panel.plot(ui, &mut state, &mut pts, fields, asks);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.;
        if ui.small_button("‹").accessible_name("Previous curve point").clicked() {
            state.selected = (state.selected + pts.len() - 1) % pts.len();
        }
        ui.label(RichText::new(format!("{} / {}", state.selected + 1, pts.len())).small().color(token::MUTED));
        if ui.small_button("›").accessible_name("Next curve point").clicked() {
            state.selected = (state.selected + 1) % pts.len();
        }
        if ui
            .add_enabled(pts.len() < curve::MAX_POINTS, egui::Button::new("Add").small())
            .on_hover_text("Insert a point in the widest interval")
            .clicked()
        {
            let span = |pair: &[[f64; 2]]| pair[1][0] - pair[0][0];
            if let Some(pair) = pts.windows(2).max_by(|a, b| span(a).total_cmp(&span(b))) {
                let x = (pair[0][0] + pair[1][0]) * 0.5;
                let y = Transfer::new(&pts).sample(x as f32, panel.smooth, panel.outside);
                if let Some(index) = insert(&mut pts, [x, f64::from(y)]) {
                    state.selected = index;
                    panel.send(&pts, fields, asks, false);
                }
            }
        }
        if ui
            .add_enabled(pts.len() > 2, egui::Button::new("Remove").small())
            .on_hover_text("Remove the selected point")
            .clicked()
        {
            pts.remove(state.selected);
            state.selected = state.selected.min(pts.len() - 1);
            panel.send(&pts, fields, asks, false);
        }
        if ui
            .add_enabled(row.changed(), egui::Button::new("Reset").small())
            .on_hover_text("Restore this channel's diagonal")
            .clicked()
        {
            state.selected = 0;
            pts = vec![[0., 0.], [1., 1.]];
            panel.send(&pts, fields, asks, false);
        }
    });
    panel.values(ui, &mut state, &pts, fields, asks);
    ui.data_mut(|d| d.insert_temp(id, state));
}
