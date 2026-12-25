// SPDX-License-Identifier: MIT OR Apache-2.0
//! Full-format markers, independent of the Viewer zoom and proxy.

use egui::{Color32, CursorIcon, Painter, Rect, Sense, Stroke, StrokeKind, Ui, vec2};
use protostar_graph::tracking::{Sample, Tracks};
use protostar_nodes::tracker::Settings;

use super::{State, set};
use crate::{
    ask::Ask,
    overlay::{View, readout},
    pins::PinScene,
    theme::token,
};

pub(crate) fn overlay(ui: &Ui, painter: &Painter, view: &View, scene: &PinScene<'_>) -> Vec<Ask> {
    if scene.node.ty.is("protostar.planar-tracker") {
        return super::surface::overlay(ui, painter, view, scene);
    }
    let PinScene { id, node, frame, size, editable } = *scene;
    let Ok(mut tracks) = Tracks::from_node(node) else { return vec![] };
    let mut state = State::load(ui.ctx(), id);
    let settings = Settings::read(node);
    let key = ui.scope_id().with(("tracker overlay", id));
    let edit = editable && frame.fract() == 0. && state.progress.is_none();
    let frame = frame.round() as i64;
    let inside = |p: [f64; 2]| p[0] >= 0. && p[1] >= 0. && p[0] < size[0] && p[1] < size[1];
    let mut changed = false;
    if state.placing && edit {
        let r = ui.interact(view.rect, key.with("place"), Sense::click()).on_hover_cursor(CursorIcon::Crosshair);
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            state.placing = false;
        } else if r.clicked_by(egui::PointerButton::Primary)
            && let Some(pos) = r.interact_pointer_pos()
        {
            let at = view.to_image(pos);
            if inside(at) {
                match tracks.add(frame, at) {
                    Ok(i) => {
                        state.selected = i;
                        state.placing = false;
                        state.message = None;
                        changed = true;
                    }
                    Err(e) => state.show(e, true),
                }
            } else {
                state.show("Click inside the image to add a point.".into(), true);
            }
        }
    }
    for (i, p) in tracks.points.iter_mut().enumerate() {
        let Some(sample) = p.nearest(frame) else { continue };
        let mut at = sample.at;
        let mut exact = sample.frame == frame;
        if edit && !state.placing && !changed && p.enabled {
            let handle = Rect::from_center_size(view.to_screen(at), vec2(24., 24.)).intersect(view.rect);
            let r = ui.interact(handle, key.with(i), Sense::drag()).on_hover_cursor(CursorIcon::Grab);
            let primary = egui::PointerButton::Primary;
            let origin = key.with(("origin", i));
            if r.drag_started_by(primary) {
                state.selected = i;
                let from = ui.input(|input| input.pointer.press_origin()).unwrap_or(view.to_screen(at));
                ui.data_mut(|d| d.insert_temp(origin, from));
            }
            // Preview the drag locally. Release writes exactly one manual
            // observation, even if decoding the upstream image is slow.
            if (r.dragged_by(primary) || r.drag_stopped_by(primary))
                && let Some(pos) = ui.input(|input| input.pointer.interact_pos())
                && let Some(from) = ui.data(|d| d.get_temp::<egui::Pos2>(origin))
                && (!exact || pos.distance(from) > 0.25)
            {
                let next = view.to_image(view.to_screen(at) + (pos - from));
                if inside(next) {
                    at = next;
                    exact = true;
                    if r.drag_stopped_by(primary) {
                        p.put(Sample { at, frame, score: None });
                        changed = true;
                        state.message = None;
                    }
                }
            }
        }
        let selected = i == state.selected;
        let ink = if !p.enabled {
            token::MUTED
        } else if !exact {
            token::WARN
        } else if selected {
            token::ACCENT
        } else {
            token::STAGED
        };
        if selected && p.enabled {
            let begin = p.keys.partition_point(|k| k.frame < frame - 32);
            for pair in p.keys[begin..].windows(2).take_while(|v| v[1].frame <= frame + 8) {
                if pair[0].frame + 1 == pair[1].frame {
                    painter.line_segment(
                        [view.to_screen(pair[0].at), view.to_screen(pair[1].at)],
                        Stroke::new(1.5, token::STAGED),
                    );
                }
            }
        }
        let center = view.to_screen(at);
        let px = view.vp.zoom / view.ppp;
        let square = |radius: i32, colour: Color32| {
            let width = (radius * 2 + 1) as f32 * px;
            let rect = Rect::from_center_size(center, vec2(width, width));
            painter.rect_stroke(rect, 0., Stroke::new(3., Color32::from_black_alpha(155)), StrokeKind::Middle);
            painter.rect_stroke(rect, 0., Stroke::new(1., colour), StrokeKind::Middle);
        };
        if selected && p.enabled && exact {
            square(settings.pattern + settings.search, token::STAGED);
        }
        if p.enabled && exact {
            square(settings.pattern, ink);
        }
        painter.circle_stroke(center, 4., Stroke::new(3., token::BG));
        painter.circle_stroke(center, 4., Stroke::new(1.5, ink));
        if exact {
            painter.circle_filled(center, 1., ink);
        }
        let label = if exact { p.name.clone() } else { format!("{} · nearest {}", p.name, sample.frame) };
        readout(painter, center, label);
    }
    state.save(ui.ctx(), id);
    if changed { vec![Ask::send(set(id, &tracks))] } else { vec![] }
}
