// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tool settings are local. Only a complete stroke or an explicit list
//! edit changes the comp, so Undo never walks through mouse samples.

mod overlay;
pub(crate) use overlay::overlay;

use crate::{
    ask::Ask,
    fields::Fields,
    overlay::P,
    props::{self, PANEL, PropScene, Row},
    theme::{self, token},
};
use egui::{Context, DragValue, Ui};
use protostar_graph::{
    Id, Node,
    paint::{Paint, Stroke},
    tracking::MAX_FRAME,
};
use serde_json::json;

#[derive(Clone, Copy, PartialEq)]
enum Life {
    Frame,
    All,
    Range,
}

#[derive(Clone)]
struct Tools {
    source: Option<(i64, P)>,
    pick: bool,
    clean: bool,
    radius: f64,
    soft: f64,
    opacity: f64,
    hold: Option<i64>,
    life: Life,
    range: [i64; 2],
    selected: Option<usize>,
    draft: Option<Stroke>,
    message: Option<String>,
}

impl Tools {
    fn key(id: Id) -> egui::Id {
        egui::Id::unique("Clone paint").with(id)
    }
    fn load(ctx: &Context, id: Id) -> Self {
        ctx.data(|d| d.get_temp(Self::key(id))).unwrap_or(Self {
            source: None,
            pick: false,
            clean: false,
            radius: 24.,
            soft: 35.,
            opacity: 100.,
            hold: None,
            life: Life::All,
            range: [1, 1],
            selected: None,
            draft: None,
            message: None,
        })
    }
    fn save(self, ctx: &Context, id: Id) {
        ctx.data_mut(|d| d.insert_temp(Self::key(id), self));
    }

    fn source_at(&self, data: &Paint, frame: f64) -> Option<P> {
        let (picked, point) = self.source?;
        protostar_nodes::clone_paint::source_at(data, picked, point, frame)
    }

    fn lifetime(&self, f: i64) -> Option<[i64; 2]> {
        match self.life {
            Life::Frame => Some([f, f]),
            Life::All => None,
            Life::Range => Some(self.range),
        }
    }

    fn start(&self, data: &Paint, frame: i64, source: P, first: [f64; 3]) -> Stroke {
        let mut n = data.strokes.len() + 1;
        while data.strokes.iter().any(|s| s.name == format!("Stroke {n}")) {
            n += 1;
        }
        Stroke {
            name: format!("Stroke {n}"),
            enabled: true,
            frame,
            source,
            clean: self.clean,
            hold: self.hold,
            range: self.lifetime(frame),
            radius: self.radius,
            opacity: self.opacity / 100.,
            softness: self.soft / 100.,
            points: vec![first],
        }
    }

    fn blocked(&self, data: &Paint, node: &Node, frame: f64) -> Option<String> {
        if !node.inputs.get("in").is_some_and(Option::is_some) {
            return Some("Connect the plate to In.".into());
        }
        if node.disabled {
            return Some("Enable ClonePaint to paint.".into());
        }
        if frame.fract() != 0. {
            return Some("Move to a whole frame.".into());
        }
        if !data.covers(frame) {
            return Some("Outside the tracked range. The plate passes through.".into());
        }
        if self.clean && !node.inputs.get("clean").is_some_and(Option::is_some) {
            return Some("Reconnect Clean or choose Plate.".into());
        }
        if self.hold.is_some_and(|f| !data.covers(f as f64)) {
            return Some("Hold a frame inside the tracking range.".into());
        }
        if self.life == Life::Range && !(self.range[0]..=self.range[1]).contains(&(frame as i64)) {
            return Some("Move inside the stroke range or change its lifetime.".into());
        }
        None
    }
}

fn commit(id: Id, data: &Paint, tool: &mut Tools, asks: &mut Vec<Ask>) {
    match data.validate() {
        Ok(()) => {
            asks.push(Ask::send(json!({"cmd":"param.set","node":id,"param":"paint","value":{"const":data}})));
            tool.message = None;
        }
        Err(e) => tool.message = Some(e),
    }
}

fn time(ui: &mut Ui, value: &mut i64, title: &str) -> egui::Response {
    ui.add(DragValue::new(value).speed(1.).range(-MAX_FRAME..=MAX_FRAME)).on_hover_text(title)
}

fn scope(range: Option<[i64; 2]>) -> String {
    match range {
        None => "All".into(),
        Some([a, b]) if a == b => format!("Frame {a}"),
        Some([a, b]) => format!("{a}–{b}"),
    }
}

fn brush(ui: &mut Ui, t: &mut Tools) {
    ui.horizontal_wrapped(|ui| {
        ui.label("Radius");
        ui.add(DragValue::new(&mut t.radius).range(0.5..=1024.).speed(0.5).suffix(" px"));
        ui.label("Softness");
        ui.add(DragValue::new(&mut t.soft).range(0.0..=100.).suffix("%"));
        ui.label("Opacity");
        ui.add(DragValue::new(&mut t.opacity).range(1.0..=100.).suffix("%"));
    });
}

fn history(ui: &mut Ui, data: &mut Paint, t: &mut Tools, frame: f64, range: [i64; 2], asks: &mut Vec<Ask>) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.strong(format!("Strokes  ·  {}", data.strokes.len()));
        if !data.strokes.is_empty() {
            ui.weak("Newest first");
        }
    });
    if data.strokes.is_empty() {
        ui.weak("Click to stamp or drag to paint. Release to apply.");
        return false;
    }
    egui::ScrollArea::vertical().id_salt("strokes").max_height(125.).auto_shrink([false, true]).show(ui, |ui| {
        for (i, s) in data.strokes.iter_mut().enumerate().rev() {
            ui.push_id(i, |ui| {
                ui.horizontal_wrapped(|ui| {
                    changed |= ui.checkbox(&mut s.enabled, "").accessible_name(format!("Enable {}", s.name)).changed();
                    if ui.selectable_label(t.selected == Some(i), &s.name).clicked() {
                        t.selected = if t.selected == Some(i) { None } else { Some(i) };
                    }
                    let from = if s.clean { "Clean" } else { "Plate" };
                    let sample = s.hold.map_or_else(|| "current".into(), |f| format!("f{f}"));
                    ui.colored_label(if s.active(frame) { token::STAGED } else { token::MUTED }, scope(s.range));
                    ui.weak(format!("{from} · {sample}"));
                })
            });
        }
    });
    // The Viewer may have just submitted an append. The command is applied
    // after all panels finish, so keep the pending selection for the next frame.
    if let Some(i) = t.selected
        && let Some(s) = data.strokes.get_mut(i)
    {
        let mut remove = false;
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(format!("Go to {}", s.frame))
                .on_hover_text("Go to the frame where this stroke was drawn")
                .clicked()
            {
                asks.push(Ask::Frame(s.frame as f64));
            }
            if ui.button("Load brush").on_hover_text("Use these settings for the next stroke").clicked() {
                t.radius = s.radius;
                t.soft = s.softness * 100.;
                t.opacity = s.opacity * 100.;
                t.hold = s.hold;
                t.clean = s.clean;
                t.source = Some((s.frame, s.source));
                t.life = match s.range {
                    None => Life::All,
                    Some([a, b]) if a == b => Life::Frame,
                    Some(r) => {
                        t.range = r;
                        Life::Range
                    }
                };
                asks.push(Ask::Frame(s.frame as f64));
            }
            remove = ui.button("Remove stroke").on_hover_text("Remove this stroke only. Undo restores it.").clicked();
        });
        ui.collapsing("Edit selected stroke", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Lifetime");
                for (label, val) in
                    [("Draw frame", Some([s.frame, s.frame])), ("All frames", None), ("Play range", Some(range))]
                {
                    changed |= ui.selectable_value(&mut s.range, val, label).changed();
                }
            });
            ui.horizontal_wrapped(|ui| {
                if let Some([a, b]) = &mut s.range {
                    ui.label("In");
                    changed |= ui.add(DragValue::new(a).range(-MAX_FRAME..=*b)).changed();
                    ui.label("Out");
                    changed |= ui.add(DragValue::new(b).range(*a..=MAX_FRAME)).changed();
                }
                if ui.button("Use current").clicked() {
                    s.hold = None;
                    changed = true
                }
                if ui.button("Hold playhead").clicked() {
                    s.hold = Some(frame.round() as i64);
                    changed = true
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Opacity");
                let mut value = s.opacity * 100.;
                if ui
                    .add(DragValue::new(&mut value).range(0.0..=100.).suffix("%").update_while_editing(false))
                    .changed()
                {
                    s.opacity = value / 100.;
                    changed = true;
                }
                ui.label(format!("Source  {:.0}, {:.0}", s.source[0], s.source[1]));
            });
        });
        if remove {
            data.strokes.remove(i);
            t.selected = None;
            t.message = None;
            changed = true;
        }
    }
    changed
}

pub(crate) fn panel(
    ui: &mut Ui,
    scene: &PropScene<'_>,
    id: Id,
    node: &Node,
    rows: &[Row],
    fields: &mut Fields,
    asks: &mut Vec<Ask>,
) {
    let mut data = match Paint::from_node(node) {
        Ok(d) => d,
        Err(e) => {
            ui.colored_label(token::WARN, e);
            return;
        }
    };
    let mut t = Tools::load(ui.ctx(), id);
    let frame = scene.frame.round() as i64;
    let shot = scene.comp.settings.frames;
    let range = scene.renders.map_or([shot.first, shot.last], |(_, r)| r);
    let source = node.inputs.get("clean").and_then(Option::as_ref).and_then(|s| scene.comp.node(s.node));
    let seen = scene.roto.is_some_and(|s| s.seen == Some(id));
    ui.separator();
    egui::ScrollArea::vertical().id_salt(("paint panel", id)).auto_shrink([false, false]).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            let pick = if t.pick { "Cancel pick" } else { "Pick source" };
            if ui
                .add(theme::main_button(pick))
                .on_hover_text("Click clean texture in the Viewer or Alt-click to resample")
                .clicked()
            {
                t.pick = !t.pick;
                t.draft = None;
                t.message = None;
                if t.pick {
                    asks.push(Ask::ShowPaint(id));
                }
            }
            if let Some([x, y]) = t.source_at(&data, scene.frame) {
                ui.colored_label(token::STAGED, format!("Source  {x:.0}, {y:.0}"));
            }
            if !seen && ui.button("Show paint").clicked() {
                asks.push(Ask::ShowPaint(id));
            }
            if let Some([a, b]) = data.span() {
                ui.colored_label(token::STAGED, format!("Tracked  {a}–{b}"))
                    .on_hover_text("Motion is a snapshot of the tracker export.");
            }
        });
        if let Some(msg) = t.blocked(&data, node, scene.frame) {
            ui.colored_label(token::WARN, msg);
        } else if let Some(msg) = &t.message {
            ui.colored_label(token::WARN, msg);
        } else if t.pick {
            ui.label("Click clean texture in the Viewer. Esc cancels.");
        } else if t.source.is_none() {
            ui.weak("Alt-click clean texture, then paint over the defect.");
        } else {
            ui.weak("Drag to paint · Alt-click to resample · Esc to cancel");
        }
        ui.separator();
        ui.strong("New stroke");
        ui.horizontal_wrapped(|ui| {
            ui.label("Sample");
            if source.is_some() || t.clean {
                ui.selectable_value(&mut t.clean, false, "Plate");
                let label = source.map_or_else(|| "Clean".to_string(), |n| format!("Clean · {}", n.name));
                ui.add_enabled_ui(source.is_some(), |ui| ui.selectable_value(&mut t.clean, true, label));
            } else {
                ui.weak("Plate").on_hover_text("Connect a second image to Clean to sample it instead.");
            }
            if ui.selectable_label(t.hold.is_none(), "Current").clicked() {
                t.hold = None;
            }
            if ui
                .selectable_label(t.hold.is_some(), "Hold")
                .on_hover_text("Use a fixed source frame while the output keeps moving")
                .clicked()
            {
                t.hold = Some(frame);
            }
            if let Some(f) = &mut t.hold {
                time(ui, f, "Source frame");
                if ui.button("Use playhead").clicked() {
                    *f = frame;
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Lifetime");
            ui.selectable_value(&mut t.life, Life::Frame, "Frame").on_hover_text("Only the frame where you paint");
            ui.selectable_value(&mut t.life, Life::All, "All").on_hover_text("Throughout the shot or the tracked span");
            if ui.selectable_value(&mut t.life, Life::Range, "Range").changed() {
                t.range = range;
            }
            if t.life == Life::Range {
                time(ui, &mut t.range[0], "First painted frame");
                ui.label("–");
                time(ui, &mut t.range[1], "Last painted frame");
            }
        });
        brush(ui, &mut t);
        ui.separator();
        if history(ui, &mut data, &mut t, scene.frame, range, asks) {
            commit(id, &data, &mut t, asks);
        }
        ui.separator();
        egui::CollapsingHeader::new("Channels, mix and mask").show(ui, |ui| {
            for row in rows.iter().filter(|r| r.param != "paint") {
                props::row(ui, PANEL, scene, row, fields, asks);
            }
        });
    });
    t.save(ui.ctx(), id);
}
