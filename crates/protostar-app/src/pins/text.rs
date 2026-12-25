// SPDX-License-Identifier: MIT OR Apache-2.0
//! Placement of a selected Text on its own or through a match move and Merge.
//! A gesture is measured once. Only the original Text parameters are edited.

use std::collections::HashSet;

use egui::{CursorIcon, PointerButton, Sense, Ui};
use protostar_color::Colour;
use protostar_engine::{Ctx, Proxy, params_at};
use protostar_graph::{
    Id, Level,
    registry::{GROUP, INPUT, OUTPUT},
};
use protostar_nodes::{
    resample::Affine,
    text::{Placement, placement},
    transform::TransformParams,
};
use serde_json::json;

use super::{Grab, Layout, dot, draw, locked, pick, round, scale};
use crate::ask::Ask;
use crate::overlay::{P, View, add, readout, sub};
use crate::viewer::Scene;

/// Evaluate only the generator and the transforms on its path. Planning the
/// composite on a pointer event would also open unrelated plates on the UI thread.
fn evaluated<T>(scene: &Scene<'_>, colour: &Colour, id: Id, read: impl FnOnce(&Ctx<'_>) -> Option<T>) -> Option<T> {
    let node = scene.comp.node(id)?;
    let settings = &scene.comp.settings;
    let manifest = scene.registry.get(&node.ty)?;
    let params = params_at(scene.comp, scene.registry, id, manifest, scene.frame).ok()?;
    read(&Ctx {
        id,
        name: &node.name,
        output: "out",
        frame: scene.frame,
        source_frame: scene.frame - node.time.map_or(0., |t| t.offset as f64),
        fps: settings.fps,
        first_frame: settings.frames.first,
        params: &params,
        colour,
        working: &settings.colour.working,
        format: &settings.format,
        proxy: Proxy::Full,
        variables: &settings.variables,
    })
}

/// Follow image wires, skipping unrelated plates, masks and paths on which
/// the source frame or geometry is ambiguous. Transform uses the render matrix.
fn mapping(scene: &Scene<'_>, colour: &Colour, text: Id, output: Id) -> Option<Affine> {
    let mut todo = vec![(output, "out", Affine::IDENTITY)];
    let mut seen = HashSet::new();
    while let Some((id, port, mut map)) = todo.pop() {
        if !seen.insert((id, port)) {
            continue;
        }
        let n = scene.comp.node(id)?;
        let active = n.time.is_none_or(|t| t.first as f64 <= scene.frame && scene.frame <= t.last as f64);
        if id == text {
            return (active && !n.disabled).then_some(map);
        }
        if n.ty.is(GROUP) {
            if let Some((&out, _)) =
                n.graph.as_ref()?.nodes.iter().find(|(_, n)| n.ty.is(OUTPUT) && protostar_graph::output_port(n) == port)
            {
                todo.push((out, "out", map));
            }
            continue;
        }
        if n.ty.is(INPUT) {
            if let Level::In(group) = scene.comp.level_of(id)?
                && let Some(src) = scene.comp.node(group)?.inputs.get(&n.name).and_then(Option::as_ref)
            {
                todo.push((src.node, src.port.as_str(), map));
            }
            continue;
        }
        if !n.disabled && n.time.is_some_and(|t| t.offset != 0) {
            continue;
        }
        if n.disabled || !active {
            if let Some((name, _)) = scene.registry.get(&n.ty)?.inputs.first()
                && let Some(src) = n.inputs.get(name).and_then(Option::as_ref)
            {
                todo.push((src.node, src.port.as_str(), map));
            }
            continue;
        }
        match n.ty.id.as_str() {
            "protostar.corner-pin"
            | "protostar.reformat"
            | "protostar.time-offset"
            | "protostar.time-warp"
            | "protostar.frame-hold" => continue,
            "protostar.crop" if n.params.get("mode")?.at(scene.frame)?.as_str() == Some("resize") => continue,
            "protostar.transform" => {
                let Some(m) = evaluated(scene, colour, id, |ctx| {
                    let p = TransformParams::from_ctx(ctx).ok()?;
                    let m = p.matrix(f64::from(ctx.format.width), f64::from(ctx.format.height));
                    (ctx.f64("mix").ok()? == 1. && n.inputs.get("mask").is_none_or(Option::is_none)).then_some(m)
                }) else {
                    continue;
                };
                map = map.then_after(m);
            }
            _ => {}
        }
        // LIFO visits a Merge’s foreground first.
        for (name, src) in n.inputs.iter().rev() {
            if name != "mask"
                && let Some(src) = src
            {
                todo.push((src.node, src.port.as_str(), map));
            }
        }
    }
    None
}

#[derive(Clone, Copy)]
struct Pose {
    position: P,
    size: f64,
}

#[derive(Clone, Copy)]
struct Title {
    initial: Pose,
    shape: Placement,
    max_size: f64,
    resize: bool,
    forward: Affine,
    inverse: Affine,
}

impl Title {
    fn measure(scene: &Scene<'_>, colour: &Colour, text: Id, output: Id) -> Option<Self> {
        let n = scene.comp.node(text)?;
        // Never replace a driven parameter (including one split dimension).
        let position = n.params.get("position")?.at(scene.frame)?.numbers()?.try_into().ok()?;
        let resize = !n.params.get("size")?.has_expr();
        let forward = mapping(scene, colour, text, output)?;
        let inverse = forward.inverse()?;
        let max_size = scene.registry.get(&n.ty)?.param("size")?.max?;
        evaluated(scene, colour, text, |ctx| {
            let size = ctx.f64("size").ok()?;
            let shape = placement(ctx).ok()??;
            Some(Self {
                initial: Pose { position, size },
                shape,
                max_size: max_size.min(shape.fit_size),
                resize,
                forward,
                inverse,
            })
        })
    }

    /// Clockwise from the top left. Keep the template's fixed padding out
    /// of the scale calculation and add it back only for drawing.
    fn corners(&self) -> [P; 4] {
        let r = self.shape.ink;
        [[r.x0, r.y0], [r.x1, r.y0], [r.x1, r.y1], [r.x0, r.y1]].map(|p| p.map(f64::from))
    }

    fn layout(&self, view: &View, pose: Pose) -> Layout {
        let factor = pose.size.min(self.max_size) / self.initial.size.min(self.max_size);
        let anchor = self.shape.anchor;
        let delta = sub(pose.position, self.initial.position);
        let at = |p| view.to_screen(self.forward.apply(p));
        let mut quad = self.corners().map(|p| at(add(add(anchor, delta), scale(sub(p, anchor), factor))));
        // A few screen points separate the handles from the glyphs, even
        // at Fit. A tiny title still needs room in the middle for Move.
        let [a, b, _, d] = quad;
        let pad = self.shape.padding as f32;
        let padding = |v: egui::Vec2, pixels: u32| {
            let extra = pad * v.length() / (pixels as f32 * factor as f32) + 5.;
            v.normalized() * extra.max(12. - v.length() * 0.5)
        };
        let x = padding(b - a, self.shape.ink.width());
        let y = padding(d - a, self.shape.ink.height());
        for (corner, offset) in quad.iter_mut().zip([-x - y, x - y, x + y, y - x]) {
            *corner += offset;
        }
        let grabs =
            if self.resize { quad.iter().enumerate().map(|(i, &p)| (Grab::Pin(i), p)).collect() } else { Vec::new() };
        Layout { quad, grabs, centre: Some(quad[0] + (quad[2] - quad[0]) * 0.5), rotate: None }
    }

    fn moved(&self, grab: Grab, delta: P, shift: bool) -> Pose {
        let mut pose = self.initial;
        let delta = if let Grab::Pin(i) = grab {
            // Project the pointer displacement onto the diagonal. Keep
            // the opposite corner fixed for left/right aligned type too.
            let corners = self.corners();
            let fixed = corners[(i + 2) % 4];
            let diagonal = sub(self.forward.apply(corners[i]), self.forward.apply(fixed));
            let factor = 1. + dot(delta, diagonal) / dot(diagonal, diagonal).max(1e-12);
            let start = self.initial.size.min(self.max_size);
            let size = round(start * factor).clamp(1_f64.min(start), self.max_size);
            if size == start || delta == [0.; 2] {
                return pose;
            }
            pose.size = size;
            scale(sub(fixed, self.shape.anchor), 1. - size / start)
        } else {
            // Shift constrains the visible movement, even on a rotated insert.
            sub(self.inverse.apply(locked(delta, shift)), self.inverse.apply([0.; 2]))
        };
        for (at, d) in pose.position.iter_mut().zip(delta) {
            if d.abs() > 1e-8 {
                *at = round(*at + d);
            }
        }
        pose
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Target {
    generation: u64,
    id: Id,
    output: Id,
    frame: f64,
}

#[derive(Clone, Copy)]
struct Drag {
    target: Target,
    title: Title,
    from: P,
    grab: Grab,
    last: Pose,
}

impl Drag {
    fn update(&mut self, p: P, shift: bool, name: &str) -> (Option<Ask>, String) {
        let pose = self.title.moved(self.grab, sub(p, self.from), shift);
        let (what, label) = match self.grab {
            Grab::Pin(_) => ("Resize", format!("Size {:.1} px", pose.size)),
            _ => ("Move", format!("X {:.1}  Y {:.1} px", pose.position[0], pose.position[1])),
        };
        if pose.position == self.last.position && pose.size == self.last.size {
            return (None, label);
        }
        self.last = pose;
        let mut requests = Vec::new();
        let set = |param: &str, value| {
            json!({
                "cmd":"param.set", "node":self.target.id, "frame":self.target.frame, "param":param, "value":value
            })
        };
        if pose.position != self.title.initial.position {
            requests.push(set("position", json!(pose.position)));
        }
        if pose.size != self.title.initial.size {
            requests.push(set("size", json!(pose.size)));
        }
        (Some(Ask::Redrag { what: format!("{what} {name}"), requests }), label)
    }
}

#[derive(Default)]
pub(crate) struct TextHandles {
    measured: Option<(Target, u64, Option<Title>)>,
    drag: Option<Drag>,
}

impl TextHandles {
    pub(crate) fn cancel(&mut self) {
        self.drag = None;
    }

    pub(crate) fn show(
        &mut self,
        ui: &Ui,
        view: &View,
        scene: &Scene<'_>,
        colour: &Colour,
        id: Id,
        output: Id,
    ) -> Option<Ask> {
        let target = Target { generation: scene.generation, id, output, frame: scene.frame };
        let pointer = ui.input(|i| i.pointer.latest_pos());
        let origin = ui.input(|i| i.pointer.press_origin());
        if self.drag.is_some_and(|d| d.target != target) || !ui.input(|i| i.pointer.primary_down()) {
            self.cancel();
        }
        // Keep the initial geometry through the whole gesture. This avoids
        // repeated font reads and follows the pointer in On Release mode.
        let title = if let Some(d) = self.drag {
            d.title
        } else {
            if !matches!(self.measured, Some((t, rev, _)) if t == target && rev == scene.rev) {
                self.measured = Some((target, scene.rev, Title::measure(scene, colour, id, output)));
            }
            self.measured?.2?
        };
        let mut layout = title.layout(view, title.initial);
        let painter = ui.painter_at(view.rect);
        let hover = self.drag.map(|d| d.grab).or_else(|| {
            let p = origin.or(pointer)?;
            if !view.rect.contains(p)
                || ui.input(|i| i.modifiers.command)
                || (origin.is_none() && !ui.rect_contains_pointer(view.rect))
            {
                return None;
            }
            pick(&layout, p)
        });
        let mut ask = None;
        if let Some(grab) = hover {
            let cursor = match grab {
                Grab::Pin(i) => {
                    let diagonal = layout.quad[i] - layout.quad[(i + 2) % 4];
                    if diagonal.x * diagonal.y >= 0. { CursorIcon::ResizeNwSe } else { CursorIcon::ResizeNeSw }
                }
                _ => CursorIcon::Move,
            };
            let response =
                ui.interact(view.rect, ui.scope_id().with(("place text", id)), Sense::drag()).on_hover_cursor(cursor);
            if response.drag_started_by(PointerButton::Primary)
                && let Some(p) = origin
            {
                self.drag = Some(Drag { target, title, from: view.to_image(p), grab, last: title.initial });
            }
            if let Some(d) = &mut self.drag
                && response.dragged_by(PointerButton::Primary)
                && let Some(p) = response.interact_pointer_pos()
            {
                let (next, label) =
                    d.update(view.to_image(p), ui.input(|i| i.modifiers.shift), &scene.comp.node(id)?.name);
                ask = next;
                layout = title.layout(view, d.last);
                readout(&painter, p, label);
            }
        }
        draw(&painter, &layout, hover);
        ask
    }
}
