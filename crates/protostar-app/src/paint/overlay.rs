// SPDX-License-Identifier: MIT OR Apache-2.0
use super::{Tools, commit};
use crate::{
    ask::Ask,
    overlay::{P, View, add, readout, sub},
    pins::PinScene,
    theme::token,
};
use egui::{Color32, CursorIcon, Event, Painter, PointerButton, Sense, Stroke, Ui, vec2};
use protostar_graph::paint::{MAX_POINTS, Paint};

fn inside([x, y]: P, size: P) -> bool {
    x >= 0. && y >= 0. && x < size[0] && y < size[1]
}

fn cross(painter: &Painter, view: &View, at: P) {
    let p = view.to_screen(at);
    for (width, colour) in [(3.5, Color32::BLACK), (1.5, token::STAGED)] {
        let ink = Stroke::new(width, colour);
        painter.circle_stroke(p, 7., ink);
        for d in [vec2(11., 0.), vec2(0., 11.)] {
            painter.line_segment([p - d, p + d], ink);
        }
    }
}

pub(crate) fn overlay(ui: &Ui, painter: &Painter, view: &View, on: &PinScene<'_>) -> Vec<Ask> {
    let PinScene { id, node, frame, size, editable } = *on;
    let mut t = Tools::load(ui.ctx(), id);
    let mut asks = Vec::new();
    let Ok(mut data) = Paint::from_node(node) else { return asks };
    let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
    if !editable || esc || t.blocked(&data, node, frame).is_some() {
        t.draft = None;
        if esc {
            t.pick = false;
            t.message = None;
        }
        t.save(ui.ctx(), id);
        return asks;
    }
    let f = frame as i64;
    let pointer = ui.input(|i| i.pointer.latest_pos());
    let at = pointer.filter(|p| view.rect.contains(*p)).map(|p| view.to_image(p)).filter(|p| inside(*p, size));
    let (alt, cmd, pressure) = ui.input(|i| {
        (
            i.modifiers.alt,
            i.modifiers.command,
            i.events.iter().rev().find_map(|e| match e {
                Event::Touch { force: Some(v), .. } if *v > 0. => Some(f64::from(v.clamp(0.01, 1.))),
                _ => None,
            }),
        )
    });
    let picking = alt || t.pick || t.source_at(&data, frame).is_none();
    let down = ui.input(|i| i.pointer.primary_down());
    if t.draft.as_ref().is_some_and(|s| s.frame != f) {
        t.draft = None;
    }
    if !cmd && (at.is_some() || t.draft.is_some()) {
        let r = ui
            .interact(view.rect, ui.scope_id().with(("clone tool", id)), Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::Crosshair);
        let primary = PointerButton::Primary;
        let click = r.clicked_by(primary);
        let started = r.drag_started_by(primary);
        let released = r.drag_stopped_by(primary);
        if picking && click {
            if let Some(p) = at {
                t.source = Some((f, p));
                t.pick = false;
                t.message = None;
            }
        } else if !picking
            && (click || started)
            && let Some(src) = t.source_at(&data, frame)
        {
            let origin = ui.input(|i| i.pointer.press_origin()).map(|p| view.to_image(p)).or(at);
            if let Some([x, y]) = origin.filter(|p| inside(*p, size)) {
                t.draft = Some(t.start(&data, f, src, [x, y, pressure.unwrap_or(1.)]));
                t.message = None;
            }
        }
        if let Some(draft) = &mut t.draft {
            let last = *draft.points.last().unwrap();
            if let Some([x, y]) = at
                && (r.dragged_by(primary) || released)
                && (x - last[0]).hypot(y - last[1]) >= 0.35
                && draft.points.len() < MAX_POINTS
            {
                draft.points.push([x, y, pressure.unwrap_or(last[2])]);
            }
            if click || released {
                let stroke = t.draft.take().unwrap();
                t.selected = Some(data.strokes.len());
                data.strokes.push(stroke);
                commit(id, &data, &mut t, &mut asks);
            }
        }
    }
    if !down {
        t.draft = None;
    }
    let mut source = t.source_at(&data, frame);
    if let Some(s) = &t.draft {
        let to = |p: [f64; 3]| view.to_screen([p[0], p[1]]);
        let radius = t.radius as f32 * view.vp.zoom / view.ppp;
        for pair in s.points.windows(2) {
            painter.line_segment(
                [to(pair[0]), to(pair[1])],
                Stroke::new((2. * radius * pair[1][2] as f32).max(1.), token::ACCENT.gamma_multiply(0.24)),
            );
        }
        let [x, y, _] = s.points[0];
        let last = s.points.last().unwrap();
        source = Some(add(s.source, sub([last[0], last[1]], [x, y])));
    }
    if let Some(s) = source {
        cross(painter, view, s);
    }
    if let Some(p) = at {
        let center = view.to_screen(p);
        if picking && t.draft.is_none() {
            readout(painter, center, "Pick clean texture".into());
        } else {
            let radius = (t.radius as f32 * view.vp.zoom / view.ppp).max(1.);
            painter.circle_stroke(center, radius, Stroke::new(3., Color32::BLACK));
            painter.circle_stroke(center, radius, Stroke::new(1.4, token::ACCENT));
            if t.soft > 0. && t.soft < 100. {
                painter.circle_stroke(
                    center,
                    radius * (1. - t.soft as f32 / 100.),
                    Stroke::new(1., Color32::WHITE.gamma_multiply(0.64)),
                );
            }
        }
    }
    t.save(ui.ctx(), id);
    asks
}
