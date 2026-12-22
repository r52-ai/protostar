// SPDX-License-Identifier: MIT OR Apache-2.0
//! One complete turn of hue. The editor remembers only selection and
//! sampling state. Curve values live on the node, including during drags.
use crate::{
    ask::Ask,
    fields::{Face, Fields, Number, Out, show_number},
    props::{Row, touch},
    theme::token,
};
use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use protostar_graph::{Id, curve};
use protostar_nodes::hue_correct::{AXES, polar, sample, wheel};

#[derive(Clone, Default)]
struct Editor {
    axis: usize,
    index: usize,
    moving: bool,
    note: Option<String>,
    // Splitting a smooth segment changes its slope. Keep a sample as a
    // proposed point until an actual edit, even on a previously graded shot.
    pick: Option<Pick>,
}

#[derive(Clone)]
struct Pick {
    axis: usize,
    angle: f64,
    base: Vec<[f64; 2]>,
}

fn pick_id(node: Id) -> egui::Id {
    egui::Id::unique(("sample hue", node))
}

pub(crate) fn picked(ctx: &egui::Context, node: Id, rgb: [f32; 3]) {
    ctx.data_mut(|d| d.insert_temp(pick_id(node), rgb));
}

fn colour(deg: f32) -> Color32 {
    let [r, g, b] = wheel(deg).map(|x| (48. + 196. * x) as u8);
    Color32::from_rgb(r, g, b)
}

fn find(pts: &[[f64; 2]], x: f64) -> Option<usize> {
    pts.iter().position(|p| {
        let d = (p[0] - x).abs();
        d.min(360. - d) < 0.25
    })
}

fn add(pts: &mut Vec<[f64; 2]>, p: [f64; 2]) -> usize {
    let i = pts.partition_point(|n| n[0] < p[0]);
    pts.insert(i, p);
    i
}

fn target(pts: &mut Vec<[f64; 2]>, x: f64, neutral: f64) -> Option<usize> {
    // Bracket the first pick on a flat curve. Subsequent picks leave
    // existing adjustments and the artist's neighbouring handles alone.
    if find(pts, x).is_none() && pts.len() == curve::MAX_POINTS {
        return None;
    }
    if pts.len() + 3 <= curve::MAX_POINTS && pts.iter().all(|p| p[1] == neutral) {
        for x in [(x - 30.).rem_euclid(360.), (x + 30.).rem_euclid(360.)] {
            if find(pts, x).is_none() {
                add(pts, [x, neutral]);
            }
        }
    }
    Some(find(pts, x).unwrap_or_else(|| {
        let y = sample(&floats(pts), x as f32);
        add(pts, [x, f64::from(y)])
    }))
}
fn floats(pts: &[[f64; 2]]) -> Vec<[f32; 2]> {
    pts.iter().map(|p| p.map(|v| v as f32)).collect()
}

pub(crate) fn show(
    ui: &mut Ui,
    visible: &[&Row],
    frame: f64,
    height: f32,
    connected: bool,
    fields: &mut Fields,
    asks: &mut Vec<Ask>,
) {
    let node = visible[0].node;
    let id = egui::Id::unique(("hue editor", node));
    let mut state = ui.data_mut(|d| d.get_temp::<Editor>(id)).unwrap_or_default();
    let row = |i: usize| visible.iter().copied().find(|r| r.param == AXES[i]);
    if row(state.axis).is_none() {
        state.axis = (0..3).find(|&i| row(i).is_some()).unwrap_or(0);
        state.index = 0;
    }
    let width = ui.available_width();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 3.;
        let labels = if width < 350. { ["Sat", "Hue", "Luma"] } else { ["Saturation", "Hue shift", "Luminance"] };
        for (i, text) in labels.iter().enumerate() {
            let Some(r) = row(i) else {
                continue;
            };
            let name = if r.changed() { format!("{text} •") } else { text.to_string() };
            if ui
                .selectable_label(state.axis == i, name)
                .on_hover_text(r.spec.tip.as_deref().unwrap_or_default())
                .clicked()
            {
                state.axis = i;
                state.pick = None;
                state.index = 0;
                state.note = None;
                touch(r, fields);
            }
        }
        if ui
            .add_enabled(connected, egui::Button::new("Sample hue"))
            .on_hover_text(
                "Click the upstream colour in the Viewer. On a flat curve this places guards 30° either side.",
            )
            .clicked()
        {
            asks.push(Ask::SampleSource(node));
        }
    });
    let Some(r) = row(state.axis) else { return };
    let Some(mut pts) = r.value.as_ref().and_then(|p| curve::points(p).ok()) else {
        return;
    };
    let (lo, hi) = (r.spec.min.unwrap_or(-1.), r.spec.max.unwrap_or(1.));
    let mid = (lo + hi) * 0.5;
    let mut changed = false;
    if let Some(rgb) = ui.data_mut(|d| d.remove_temp::<[f32; 3]>(pick_id(node))) {
        state.note = None;
        state.pick = None;
        if let Some((h, _, _)) = polar(rgb) {
            let angle = (f64::from(h) * 10.).round().rem_euclid(3600.) / 10.;
            state.pick = Some(Pick { axis: state.axis, angle, base: pts.clone() });
            touch(r, fields);
        } else {
            state.note = Some("Almost grey. Sample a stronger colour.".into());
        }
    }
    let original = state
        .pick
        .take()
        .filter(|p| p.base == pts && p.axis == state.axis && !ui.input(|i| i.key_pressed(egui::Key::Escape)));
    if let Some(pick) = original {
        if let Some(i) = target(&mut pts, pick.angle, mid) {
            state.index = i;
            state.pick = Some(pick);
        } else {
            state.note = Some("Remove a point before sampling another hue.".into());
        }
    }
    state.index = state.index.min(pts.len() - 1);
    let size = vec2(width.max(90.), (width * 0.58).min(height - 91.).clamp(122., 234.));
    let (outer, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let response = response.accessible_name("Hue curve").on_hover_cursor(egui::CursorIcon::Crosshair);
    let rect = Rect::from_min_max(outer.min + vec2(31., 12.), outer.max - vec2(13., 26.));
    let screen = |[h, v]: [f64; 2]| {
        pos2(
            rect.left() + rect.width() * (h / 360.) as f32,
            rect.bottom() - rect.height() * ((v - lo) / (hi - lo)) as f32,
        )
    };
    let value = |p: Pos2| {
        [
            (f64::from((p.x - rect.left()) / rect.width()) * 360.).clamp(0., 359.9),
            lo + (hi - lo) * f64::from(((rect.bottom() - p.y) / rect.height()).clamp(0., 1.)),
        ]
    };
    let near = |pts: &[[f64; 2]], p: Pos2| {
        pts.iter()
            .enumerate()
            .map(|(i, &q)| (i, screen(q).distance(p)))
            .filter(|&(_, d)| d <= 9.)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    };
    if response.clicked()
        && let Some(p) = response.interact_pointer_pos()
    {
        state.note = None;
        if let Some(i) = near(&pts, p) {
            state.index = i;
        } else if rect.contains(p) && pts.len() < curve::MAX_POINTS {
            let q = value(p);
            if let Some(i) = find(&pts, q[0]) {
                state.index = i;
                pts[i][1] = q[1];
            } else {
                state.index = add(&mut pts, q);
            }
            changed = true;
        }
        touch(r, fields);
    }
    if response.drag_started() {
        state.moving = false;
        if let Some(i) = ui.input(|i| i.pointer.press_origin()).and_then(|p| near(&pts, p)) {
            state.index = i;
            state.moving = true;
            state.note = None;
            touch(r, fields);
        }
    }
    if !response.dragged() {
        state.moving = false;
    }
    let i = state.index;
    let lower = if i == 0 { 0. } else { (pts[i - 1][0] + 0.1).min(pts[i][0]) };
    let upper = pts.get(i + 1).map_or(359.9, |p| p[0] - 0.1).max(pts[i][0]);
    if state.moving
        && let Some(p) = response.interact_pointer_pos()
    {
        let [x, y] = value(p);
        let next = [x.clamp(lower, upper), y];
        if next != pts[i] {
            pts[i] = next;
            changed = true;
        }
    }
    let paint = ui.painter_at(outer);
    paint.rect_filled(outer, 4., token::FIELD);
    for v in [lo, mid, hi] {
        let p = screen([0., v]);
        paint.hline(rect.x_range(), p.y, Stroke::new(1., if v == mid { token::RAIL_FILL } else { token::SURFACE_2 }));
        paint.text(p - vec2(8., 0.), Align2::RIGHT_CENTER, show_number(v, 1), FontId::monospace(10.), token::MUTED);
    }
    for n in 0..=6 {
        let x = screen([60. * f64::from(n), mid]).x;
        paint.vline(x, rect.y_range(), Stroke::new(1., token::SURFACE_2));
    }
    let shape = floats(state.pick.as_ref().filter(|_| !changed).map_or(&pts, |p| &p.base));
    let mut line = Vec::new();
    for n in 0..=360 {
        let x = n as f32;
        let p = screen([f64::from(n), f64::from(sample(&shape, x))]);
        line.push(p);
        if n < 360 {
            paint.rect_filled(
                Rect::from_min_size(pos2(p.x, rect.bottom() + 10.), vec2(rect.width() / 360. + 0.75, 7.)),
                0.,
                colour(x),
            );
        }
    }
    paint.add(egui::Shape::line(line, Stroke::new(1.7, token::TEXT)));
    paint.vline(screen(pts[i]).x, rect.y_range(), Stroke::new(1., token::ACCENT));
    for (j, &pt) in pts.iter().enumerate() {
        let color = if j == i { token::ACCENT } else { colour(pt[0] as f32) };
        paint.circle(screen(pt), if j == i { 5.5 } else { 4. }, token::FIELD, Stroke::new(2., color));
    }
    if let Some(p) = response.hover_pos().filter(|p| rect.contains(*p)) {
        let [x, y] = value(p);
        response.on_hover_text(format!("{x:.1}°   {} {y:.3}\nClick to add a point. Drag to move it.", r.label()));
    }
    let mut request = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.;
        if ui.small_button("‹").accessible_name("Previous hue point").clicked() {
            state.index = (i + pts.len() - 1) % pts.len();
        }
        ui.label(RichText::new(format!("{} / {}", i + 1, pts.len())).small().color(token::MUTED));
        if ui.small_button("›").accessible_name("Next hue point").clicked() {
            state.index = (i + 1) % pts.len();
        }
        if state.pick.is_some() {
            if ui.small_button("Cancel pick").clicked() {
                state.pick = None;
            }
        } else if ui.add_enabled(pts.len() > 2, egui::Button::new("Remove").small()).clicked() {
            pts.remove(i);
            state.index = i.min(pts.len() - 1);
            changed = true;
        }
        if ui
            .add_enabled(r.changed(), egui::Button::new("Reset").small())
            .on_hover_text("Reset this adjustment only")
            .clicked()
        {
            pts = curve::points(r.default.as_ref().unwrap()).unwrap();
            state.index = 0;
            state.note = None;
            changed = true;
        }
    });
    if state.index != i || changed {
        state.pick = None;
    }
    if changed {
        let request = r.set(&curve::value(&pts), frame);
        asks.push(if state.moving { Ask::Drag { what: r.label(), request } } else { Ask::send(request) });
    }
    let i = state.index;
    let mut errors = Vec::new();
    let field_width = ((width - 132.) * 0.5).clamp(55., 96.);
    ui.horizontal_wrapped(|ui| {
        for (axis, label) in ["Hue °", ["Scale", "Shift °", "Stops"][state.axis]].into_iter().enumerate() {
            let key = format!("hue.{node}.{}.{i}.{axis}", r.param);
            let value = pts[i][axis];
            let number = Number { value, speed: if axis == 0 || state.axis == 1 { 0.25 } else { 0.005 }, whole: false };
            ui.label(label);
            let (out, resp) = fields.show(
                ui,
                &key,
                &format!("Hue {label}"),
                &show_number(value, 3),
                Face::number(field_width),
                Some(number),
            );
            if resp.has_focus() {
                touch(r, fields);
            }
            if let Out::Typed(text) = &out {
                let mut edited = pts.clone();
                edited[i][axis] = text.trim().parse().unwrap_or(f64::NAN);
                match r.spec.check_plain(&curve::value(&edited)) {
                    Ok(v) => request = Some(Ask::Typed { field: key.clone(), request: r.set(&v, frame) }),
                    Err((_, e)) => fields.refused(&key, e),
                }
            } else if let Out::Dragged(v) | Out::Stepped(v) = out {
                let mut edited = pts.clone();
                edited[i][axis] = if axis == 0 { v.clamp(lower, upper) } else { v.clamp(lo, hi) };
                let req = r.set(&curve::value(&edited), frame);
                request = Some(if matches!(out, Out::Dragged(_)) {
                    Ask::Drag { what: key.clone(), request: req }
                } else {
                    Ask::Step { what: key.clone(), request: req }
                });
            }
            if fields.error(&key).is_some() {
                errors.push(key);
            }
        }
    });
    if request.is_some() {
        state.pick = None;
    }
    asks.extend(request);
    for k in errors {
        fields.show_error(ui, &k);
    }
    if let Some(note) = &state.note {
        ui.colored_label(token::WARN, note);
    }
    ui.data_mut(|d| d.insert_temp(id, state));
}
