// SPDX-License-Identifier: MIT OR Apache-2.0
//! A single, editable plane in full-format image coordinates. Draft corners
//! and drag previews stay local until the fourth click or pointer release.
use super::{State, set};
use crate::{
    ask::Ask,
    overlay::{PICK, View, add, readout, sub},
    pins::PinScene,
    props::PropScene,
    theme::token,
};
use egui::{Color32, CursorIcon, Painter, PointerButton, Rect, Sense, Stroke, StrokeKind, Ui, vec2};
use protostar_graph::{Id, tracking::Tracks};
use protostar_nodes::planar::{self, P, Projection, Quad};

pub(super) const ORDER: [&str; 4] = ["top left", "top right", "bottom right", "bottom left"];

#[derive(Default, Clone)]
pub(super) struct Tools {
    pub corners: Vec<P>,
    pub started: Option<i64>,
    pub hide_grid: bool,
    drag: Option<(i64, Quad, usize, P)>,
}

fn clear(data: &mut Tracks, frame: i64) {
    data.reference = frame;
    data.points.clear();
}

pub(super) fn controls(
    ui: &mut Ui,
    scene: &PropScene<'_>,
    id: Id,
    state: &mut State,
    data: &mut Tracks,
    ready: bool,
) -> bool {
    let frame = scene.frame.round() as i64;
    let mut changed = false;
    let mask =
        scene.comp.node(id).and_then(|n| n.inputs.get("exclude")?.as_ref()).and_then(|s| scene.comp.node(s.node));
    ui.horizontal_wrapped(|ui| {
        let mut grid = !state.surface.hide_grid;
        ui.checkbox(&mut grid, "Grid");
        state.surface.hide_grid = !grid;
        let text = mask.map_or_else(|| "Exclude · none".to_owned(), |n| format!("Exclude · {} alpha", n.name));
        ui.colored_label(if mask.is_some() { token::STAGED } else { token::MUTED }, text)
            .on_hover_text("Connect a matte to Exclude. White alpha skips foreground texture during analysis only.");
    });
    if state.placing {
        ui.colored_label(
            token::STAGED,
            format!(
                "Click {}  ·  {} of 4   /   Esc cancels",
                ORDER[state.surface.corners.len()],
                state.surface.corners.len() + 1
            ),
        );
        return false;
    }
    let Some(point) = data.points.first() else {
        ui.label("Trace a textured surface clockwise, starting at the top left.");
        return false;
    };
    let exact = point.sample(frame);
    let count = point.keys.len();
    let nearest = point.nearest(frame);
    ui.horizontal_wrapped(|ui| {
        let label = match exact {
            None => format!("No sample at {frame}"),
            Some(s) => s.score.map_or_else(|| "Manual".to_owned(), |v| format!("{:.0}% support", v * 100.)),
        };
        let ok = exact.is_some_and(|s| s.score.is_none_or(|score| score >= 0.55));
        ui.colored_label(if ok { token::STAGED } else { token::WARN }, label).on_hover_text(
            "Share of the anchor patches that agree on this plane. Inspect the grid when support drops.",
        );
        ui.label(if count == 1 { "1 frame".to_owned() } else { format!("{count} frames") });
        if let Some(s) = nearest
            && exact.is_none()
            && ui.add_enabled(ready, egui::Button::new(format!("Use pose from {}", s.frame))).clicked()
            && let Some(q) = planar::pose(data, s.frame)
        {
            changed = planar::put(data, frame, q, None).is_ok();
        }
    });
    if exact.is_none() {
        ui.small("Hollow corners show the nearest pose. Drag a handle to set a manual key.");
    }
    egui::CollapsingHeader::new("Edit track").id_salt(("trim plane", id)).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            for (label, before) in [("Trim before", true), ("Trim after", false)] {
                if ui.add_enabled(exact.is_some() && ready, egui::Button::new(label)).clicked() {
                    for p in &mut data.points {
                        p.keys.retain(|k| if before { k.frame >= frame } else { k.frame <= frame });
                    }
                    if planar::pose(data, data.reference).is_none() {
                        data.reference = frame;
                    }
                    changed = true;
                }
            }
            if ui
                .button("Clear surface")
                .on_hover_text("Remove the outline and all its keys. Undo restores them.")
                .clicked()
            {
                clear(data, frame);
                changed = true;
            }
        });
    });
    changed
}

fn draw(painter: &Painter, view: &View, q: Quad, grid: bool, exact: bool) {
    let colour = if exact { token::STAGED } else { token::WARN };
    let outline = q.map(|p| view.to_screen(p));
    if grid && let Some(map) = Projection::grid(q) {
        for i in 1..6 {
            let t = i as f64 / 6.;
            for ends in [[[0., t], [1., t]], [[t, 0.], [t, 1.]]] {
                if let [Some(a), Some(b)] = ends.map(|p| map.project(p)) {
                    painter.line_segment(
                        [view.to_screen(a), view.to_screen(b)],
                        Stroke::new(1., colour.gamma_multiply(0.65)),
                    );
                }
            }
        }
    }
    for i in 0..4 {
        let edge = [outline[i], outline[(i + 1) % 4]];
        painter.line_segment(edge, Stroke::new(3., Color32::from_black_alpha(170)));
        painter.line_segment(edge, Stroke::new(1.4, colour));
    }
    for (i, p) in outline.into_iter().enumerate() {
        let r = Rect::from_center_size(p, vec2(9., 9.));
        let ink = if i == 0 { token::ACCENT } else { colour };
        if exact {
            painter.rect_filled(r, 1., ink);
        }
        painter.rect_stroke(r, 1., Stroke::new(1.5, if exact { token::BG } else { ink }), StrokeKind::Outside);
    }
}

pub(super) fn overlay(ui: &Ui, painter: &Painter, view: &View, on: &PinScene<'_>) -> Vec<Ask> {
    let PinScene { id, node, frame, size, editable } = *on;
    let Ok(mut data) = Tracks::from_node(node) else { return vec![] };
    if planar::verify(&data).is_err() {
        return vec![];
    }
    let mut state = State::load(ui.ctx(), id);
    let mut result = vec![];
    let can = editable && frame.fract() == 0. && state.progress.is_none();
    let f = frame.round() as i64;
    let key = ui.scope_id().with(("planar overlay", id));
    let pointer = ui.input(|i| i.pointer.latest_pos());
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) || state.surface.started.is_some_and(|a| a != f) {
        state.placing = false;
        state.surface.corners.clear();
        state.surface.started = None;
        state.surface.drag = None;
    }
    if state.placing && can {
        let r = ui.interact(view.rect, key, Sense::click()).on_hover_cursor(CursorIcon::Crosshair);
        if r.clicked_by(PointerButton::Primary)
            && let Some(pos) = r.interact_pointer_pos()
        {
            let at = view.to_image(pos);
            if (0..2).all(|i| (0.0..=size[i]).contains(&at[i])) {
                state.surface.started = Some(f);
                state.surface.corners.push(at);
                if let Ok(quad) = Quad::try_from(state.surface.corners.as_slice()) {
                    match planar::put(&mut data, f, quad, None) {
                        Ok(()) => {
                            result.push(Ask::send(set(id, &data)));
                            state.message = None;
                            state.retry = None;
                        }
                        Err(e) => state.show(e, true),
                    }
                    state.placing = false;
                    state.surface.corners.clear();
                    state.surface.started = None;
                }
            }
        }
        let pts = &state.surface.corners;
        for (i, &p) in pts.iter().enumerate() {
            let pos = view.to_screen(p);
            painter.circle_filled(pos, 4., token::ACCENT);
            if let Some(next) = pts.get(i + 1).map(|&v| view.to_screen(v)).or(pointer) {
                painter.line_segment([pos, next], Stroke::new(1.5, token::STAGED));
            }
        }
        if state.placing
            && let Some(pos) = pointer.filter(|p| view.rect.contains(*p))
        {
            readout(painter, pos, format!("{} / 4   {}", pts.len() + 1, ORDER[pts.len()]));
        }
    } else if let Some(near) = data.points.first().and_then(|p| p.nearest(f))
        && let Some(q) = planar::pose(&data, near.frame)
    {
        let mut preview = q;
        let mut exact = near.frame == f;
        let screen = q.map(|p| view.to_screen(p));
        let at = ui.input(|i| i.pointer.press_origin()).or(pointer).filter(|p| view.rect.contains(*p));
        let picked = at.and_then(|p| {
            screen.iter().position(|s| s.distance(p) <= PICK).or_else(|| crate::pins::inside(&screen, p).then_some(4))
        });
        if can && (picked.is_some() || state.surface.drag.is_some()) {
            let r = ui.interact(view.rect, key, Sense::drag()).on_hover_cursor(if picked == Some(4) {
                CursorIcon::Move
            } else {
                CursorIcon::Grab
            });
            if r.drag_started_by(PointerButton::Primary)
                && let (Some(i), Some(p)) = (picked, at)
            {
                state.surface.drag = Some((f, q, i, view.to_image(p)));
            }
            let released = r.drag_stopped_by(PointerButton::Primary);
            if let Some((start, original, i, origin)) = state.surface.drag
                && start == f
                && original == q
                && let Some(pos) = pointer
                && (r.dragged_by(PointerButton::Primary) || released)
            {
                let delta = sub(view.to_image(pos), origin);
                let next = std::array::from_fn(|k| if i == 4 || k == i { add(q[k], delta) } else { q[k] });
                if planar::valid(next) {
                    preview = next;
                    if released && (preview != q || !exact) && planar::put(&mut data, f, next, None).is_ok() {
                        result.push(Ask::send(set(id, &data)));
                        state.message = None;
                        state.retry = None;
                    }
                    exact = true;
                } else if released {
                    state.show("Edges would cross. The previous pose was kept.".into(), true);
                }
            }
            if released || !ui.input(|i| i.pointer.primary_down()) {
                state.surface.drag = None;
            }
        } else {
            state.surface.drag = None;
        }
        draw(painter, view, preview, !state.surface.hide_grid, exact);
    }
    state.save(ui.ctx(), id);
    result
}
