// SPDX-License-Identifier: MIT OR Apache-2.0
//! A Roto in Properties (ADR 0067): the list of its shapes, the settings of
//! the one being edited, and what its combined matte goes to, with Invert
//! Alpha beside it. The list and the viewer edit one shape between them
//! ([`crate::roto::RotoTool`]), and both ask with the same [`Act`]s.

use egui::{Align2, EventFilter, FontId, Key, Modifiers, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use protostar_graph::registry::DOT;
use protostar_graph::shape::Shape;
use protostar_graph::{Comp, Id, ParamValue, Source};

use crate::ask::Ask;
use crate::controls::{self, ROW};
use crate::fields::{Face, Fields, Number, Out, show_number};
use crate::graph::downstream;
use crate::props::{self, PropScene, RotoNow, Row};
use crate::roto::{self, Act, FEWEST, INVERT_SHAPE, NUMBERS, RotoScene};
use crate::theme::{self, token};

/// The node that turns a whole matte inside out.
pub const INVERT_ALPHA: &str = "protostar.invert-alpha";
/// How many shapes the list shows before it scrolls.
const MOST: f32 = 6.0;

// ---- What the matte goes to -------------------------------------------------

/// In the order of their names, not of ids, which no one sees.
fn by_name(comp: &Comp, to: &mut [(Id, String)]) {
    to.sort_by_cached_key(|(id, i)| (comp.label(*id), i.clone()));
}

/// The inputs `from` is wired straight into, on its level.
fn wired(comp: &Comp, from: &Source) -> Vec<(Id, String)> {
    let Some(g) = comp.level_of(from.node).and_then(|l| comp.graph_at(l).ok()) else { return Vec::new() };
    let of = |(id, n): (&Id, &protostar_graph::Node)| {
        let inputs = n.inputs.iter().filter(|(_, s)| s.as_ref() == Some(from));
        inputs.map(|(i, _)| (*id, i.clone())).collect::<Vec<_>>()
    };
    let mut out: Vec<_> = g.nodes.iter().flat_map(of).collect();
    by_name(comp, &mut out);
    out
}

/// The inputs `from` reaches, past any Dots: a Dot that goes nowhere is
/// nothing.
fn fed(comp: &Comp, from: &Source) -> Vec<(Id, String)> {
    let mut out = Vec::new();
    let mut look = vec![from.clone()];
    let mut seen = Vec::new();
    while let Some(s) = look.pop() {
        for (id, input) in wired(comp, &s) {
            if comp.node(id).is_some_and(|n| n.ty.is(DOT)) {
                if !seen.contains(&id) {
                    seen.push(id);
                    look.push(Source::out(id));
                }
            } else {
                out.push((id, input));
            }
        }
    }
    by_name(comp, &mut out);
    out
}

fn said(comp: &Comp, to: &[(Id, String)]) -> String {
    to.iter().map(|(id, i)| format!("{}.{i}", comp.label(*id))).collect::<Vec<_>>().join(", ")
}

/// What an Invert Alpha still needs to do anything, if it does.
#[must_use]
pub fn unwired(comp: &Comp, id: Id) -> Option<String> {
    let n = comp.node(id)?;
    if n.inputs.get("in").is_none_or(Option::is_none) {
        return Some("Connect a matte to invert its alpha.".into());
    }
    fed(comp, &Source::out(id)).is_empty().then(|| format!("Connect {}.out to a mask input.", n.name))
}

// ---- The panel --------------------------------------------------------------

fn note(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).small().color(token::MUTED)).wrap());
}

fn heading(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).family(theme::semibold())).truncate());
}

fn rule(ui: &mut Ui) {
    ui.add_space(6.0);
    ui.separator();
    ui.add_space(4.0);
}

/// The shapes of the Roto that `row` is of.
pub(crate) fn ui(
    ui: &mut Ui,
    scene: &PropScene<'_>,
    now: RotoNow<'_>,
    row: &Row,
    fields: &mut Fields,
    asks: &mut Vec<Ask>,
) {
    if fields.bring.as_ref().is_some_and(|(n, p)| *n == row.node && *p == row.param) {
        fields.bring = None;
        ui.scroll_to_cursor(None);
    }
    let name = scene.comp.label(row.node);
    let shapes = roto::read(&row.stored, scene.frame);
    let on = RotoScene { node: row.node, name: &name, value: &row.stored, frame: scene.frame, editable: true };
    let count = shapes.as_ref().map_or(0, Vec::len);
    let drawn = ui.scope(|ui| {
        head(ui, scene, now, row, count, fields, asks);
        let from = Source { node: row.node, port: "matte".into() };
        let connected = !fed(scene.comp, &from).is_empty();
        ui.horizontal_wrapped(|ui| {
            let (status, colour) =
                if connected { ("Matte connected", token::MUTED) } else { ("Matte is not connected", token::WARN) };
            ui.label(RichText::new(status).small().color(colour));
            invert_action(ui, scene.comp, from, asks);
        });
        match &shapes {
            Ok(shapes) => {
                list(ui, now, &on, shapes, fields, asks);
                if let Some(which) = now.tool.active(row.node, shapes.len()) {
                    rule(ui);
                    shape(ui, now, &on, shapes, which, fields, asks);
                }
            }
            Err(why) => drop(ui.add(egui::Label::new(RichText::new(why).color(token::WARN)).wrap())),
        }
        rule(ui);
        combined(ui, scene.comp, now, row.node, asks);
        ui.add_space(8.0);
    });
    if ui.rect_contains_pointer(drawn.response.rect) {
        fields.hovered = Some((row.node, row.param.clone()));
    }
}

/// How many shapes, the key of the whole list, and one more.
fn head(
    ui: &mut Ui,
    scene: &PropScene<'_>,
    now: RotoNow<'_>,
    row: &Row,
    count: usize,
    fields: &mut Fields,
    asks: &mut Vec<Ask>,
) {
    let wide = ui.available_width() >= 262.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        props::dot(ui, row, &row.label(), asks);
        let text = RichText::new(format!("Shapes · {count}")).family(theme::semibold());
        let w = (ui.available_width() - controls::KEYS - if wide { 104.0 } else { 0.0 }).max(40.0);
        ui.allocate_ui_with_layout(vec2(w, ROW), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_min_size(vec2(w, ROW));
            ui.set_max_width(w);
            props::name(ui, props::PANEL, scene, row, text, fields, asks);
        });
        props::keys(ui, scene, row, asks);
        if wide {
            ui.add_space(6.0);
            add(ui, scene.comp, now, row.node, asks);
        }
    });
    let here = now.tool.node() == Some(row.node);
    if !wide {
        add(ui, scene.comp, now, row.node, asks);
    }
    if here && now.tool.draw {
        ui.horizontal_wrapped(|ui| {
            let n = now.tool.draft.len();
            let finish = ui.add_enabled(n >= FEWEST, egui::Button::new("Finish"));
            if finish
                .accessible_name("Finish the shape")
                .on_disabled_hover_text("Place at least three points")
                .clicked()
            {
                asks.push(Ask::Roto { node: row.node, act: Act::Finish });
            }
            if ui.button("Cancel").accessible_name("Cancel the shape").clicked() {
                asks.push(Ask::Roto { node: row.node, act: Act::Cancel });
            }
            ui.label(format!("{n} point{}", if n == 1 { "" } else { "s" }));
        });
        note(ui, &now.tool.hint(count));
    } else if !here {
        // Pinned here while another node is selected.
        let name = scene.comp.label(row.node);
        ui.horizontal_wrapped(|ui| {
            note(ui, &format!("{name}'s shapes aren't in the viewer: another node is selected."));
            if ui.small_button(format!("Edit {name} in the viewer")).clicked() {
                asks.push(Ask::Select(vec![row.node]));
            }
        });
    }
}

fn add(ui: &mut Ui, comp: &Comp, now: RotoNow<'_>, node: Id, asks: &mut Vec<Ask>) {
    let here = now.tool.node() == Some(node);
    let can = here && !now.tool.draw;
    let r = ui.add_enabled(can, egui::Button::new("+ Add shape"));
    let why = if here { "One is being drawn in the viewer." } else { "Select this Roto first, to draw in the viewer." };
    let r = r.accessible_name(format!("Add shape to {}", comp.label(node))).on_disabled_hover_text(why);
    if r.on_hover_text("Draw one more outline on this Roto, in the viewer").clicked() {
        asks.push(Ask::Roto { node, act: Act::Add });
    }
}

/// A line for each shape: on or off, its name, its points.
fn list(ui: &mut Ui, now: RotoNow<'_>, on: &RotoScene<'_>, shapes: &[Shape], fields: &mut Fields, asks: &mut Vec<Ask>) {
    let active = now.tool.active(on.node, shapes.len());
    if shapes.is_empty() {
        if !now.tool.draw {
            note(ui, "No shapes yet. Add one, then click on the image to draw it.");
        }
        return;
    }
    // A shape just added or picked elsewhere is brought into view.
    let memory = egui::Id::unique(("shape in view", on.node));
    let shown = (shapes.len(), active);
    let bring = ui.data(|d| d.get_temp(memory)) != Some(shown);
    ui.data_mut(|d| d.insert_temp(memory, shown));
    let names = roto::names(shapes);
    let act = |act: Act| Ask::Roto { node: on.node, act };
    egui::ScrollArea::vertical().id_salt(("shapes", on.node)).max_height(MOST * (ROW + 2.0)).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        for (i, (s, name)) in shapes.iter().zip(&names).enumerate() {
            let picked = active == Some(i);
            let id = egui::Id::unique(("shape row", on.node, i));
            let (cell, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
            let r = ui.interact(cell, id, Sense::click());
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, picked, name));
            let p = ui.painter();
            let fill = match (picked, r.hovered()) {
                (true, _) => token::ACCENT.gamma_multiply(0.22),
                (false, true) => token::SURFACE_2,
                (false, false) => token::FIELD,
            };
            p.rect_filled(cell, f32::from(controls::CORNER), fill);
            if picked {
                p.rect_filled(Rect::from_min_size(cell.min, vec2(3.0, ROW)), 0.0, token::ACCENT);
            }
            if r.has_focus() {
                let edge = Stroke::new(1.0, token::ACCENT);
                p.rect_stroke(cell, f32::from(controls::CORNER), edge, StrokeKind::Inside);
            }
            let points = format!("{} pts", s.points.len());
            let end = cell.max.x - 8.0;
            let mono = FontId::monospace(11.0);
            let count = p.text(pos2(end, cell.center().y), Align2::RIGHT_CENTER, points, mono, token::MUTED).min.x;
            let (from, until) = (cell.min.x + 32.0, count - 8.0);
            let key = format!("shape.{}.{i}", on.node);
            if fields.is_open(&key) {
                let at = Rect::from_min_max(pos2(from - 4.0, cell.min.y), pos2(until, cell.max.y));
                let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(at).id_salt(&key));
                let face = Face::text(at.width());
                let (out, _) = fields.show(&mut inner, &key, &format!("Name of {name}"), name, face, None);
                if let Out::Typed(t) = out {
                    if t.trim().is_empty() {
                        fields.refused(&key, "A shape needs a name.".into());
                    } else {
                        fields.taken(&key);
                        asks.push(act(Act::Rename(i, t)));
                    }
                }
            } else {
                let ink = if s.enabled { token::TEXT } else { token::MUTED };
                let says = if s.enabled { name.clone() } else { format!("{name} · off") };
                let at = pos2(from, cell.center().y);
                controls::label_at(p, at, Align2::LEFT_CENTER, &says, 12.5, ink, until - from);
            }
            let mut enabled = s.enabled;
            let check = Rect::from_min_size(cell.min + vec2(5.0, 0.0), vec2(24.0, ROW));
            let mut inner = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(check)
                    .layout(egui::Layout::centered_and_justified(egui::Direction::LeftToRight))
                    .id_salt(("enable", i)),
            );
            let c = inner.checkbox(&mut enabled, "").accessible_name(format!("Enable {name}"));
            if c.on_hover_text("Whether the shape draws anything").changed() {
                asks.push(act(Act::Enable(i, enabled)));
            }
            if r.double_clicked() {
                fields.begin(&key, s.name.clone().unwrap_or_default());
            } else if r.clicked() && !picked {
                asks.push(act(Act::Pick(i)));
            }
            if r.has_focus() {
                // Up and Down go along the list.
                let filter = EventFilter { vertical_arrows: true, ..EventFilter::default() };
                ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
                let pressed = |k| ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
                let to = if pressed(Key::ArrowDown) {
                    i + 1
                } else if pressed(Key::ArrowUp) {
                    i.wrapping_sub(1)
                } else {
                    i
                };
                if to != i && to < shapes.len() {
                    asks.push(act(Act::Pick(to)));
                    ui.memory_mut(|m| m.request_focus(egui::Id::unique(("shape row", on.node, to))));
                }
            }
            if picked && bring {
                ui.scroll_to_rect(cell, None);
            }
            r.context_menu(|ui| {
                if ui.button("Rename").clicked() {
                    fields.begin(&key, s.name.clone().unwrap_or_default());
                }
                if ui.button(format!("Delete {name}")).clicked() {
                    asks.push(act(Act::Delete(i)));
                }
            });
            r.on_hover_text(format!("{name}. Click to edit it, double-click to rename it."));
            if fields.error(&key).is_some() {
                fields.show_error(ui, &key);
            }
        }
    });
}

/// The settings of the shape being edited.
fn shape(
    ui: &mut Ui,
    now: RotoNow<'_>,
    on: &RotoScene<'_>,
    shapes: &[Shape],
    which: usize,
    fields: &mut Fields,
    asks: &mut Vec<Ask>,
) {
    let (s, name) = (&shapes[which], &roto::names(shapes)[which]);
    heading(ui, name);
    let auto = !now.tool.no_auto_key;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        for n in NUMBERS {
            let key = format!("shape.{}.{which}.{}", on.node, n.label);
            ui.horizontal(|ui| {
                let wide = controls::shape(ui.available_width()).label;
                let (cell, r) = ui.allocate_exact_size(vec2(wide, ROW), Sense::hover());
                let p = ui.painter();
                let at = cell.left_center();
                let end = controls::label_at(p, at, Align2::LEFT_CENTER, n.label, 13.0, token::TEXT, wide).max.x;
                let unit = pos2(end + 6.0, at.y);
                controls::label_at(p, unit, Align2::LEFT_CENTER, n.unit, 11.0, token::MUTED, 24.0);
                r.on_hover_text(n.tip);
                let v = (n.get)(s);
                let number = Number { value: v, speed: n.speed, whole: false };
                let face = Face::number(controls::NUMBER);
                let (out, r) = fields.show(ui, &key, n.label, &show_number(v, 3), face, Some(number));
                r.on_hover_text(n.tip);
                let what = format!("{} of {name}", n.label);
                let request = |v: f64| n.request(on, shapes, which, v, auto);
                let ask = match out {
                    Out::Quiet => return,
                    Out::Dragged(v) => Ask::Drag { what, request: request(v) },
                    Out::Stepped(v) => Ask::Step { what, request: request(v) },
                    Out::Typed(t) => match t.trim().parse::<f64>() {
                        Ok(v) if (n.range[0]..=n.range[1]).contains(&v) => {
                            Ask::Typed { field: key.clone(), request: request(v) }
                        }
                        _ => {
                            fields.refused(&key, format!("Takes a number from {} to {}.", n.range[0], n.range[1]));
                            return;
                        }
                    },
                };
                asks.push(Ask::Touched { node: on.node, param: "shapes".into() });
                asks.push(ask);
            });
            fields.show_error(ui, &key);
        }
    });
    ui.horizontal_wrapped(|ui| {
        let mut invert = s.invert;
        if ui.checkbox(&mut invert, "Invert shape").on_hover_text(INVERT_SHAPE).changed() {
            asks.push(Ask::Roto { node: on.node, act: Act::Invert(which, invert) });
        }
        ui.add_space(12.0);
        let r = ui.button("Delete shape").accessible_name(format!("Delete {name}"));
        if r.on_hover_text("Takes it away at every key").clicked() {
            asks.push(Ask::Roto { node: on.node, act: Act::Delete(which) });
        }
    });
    note(ui, "Invert shape flips only this outline before the shapes combine.");
    if matches!(on.value, ParamValue::Keys(k) if k.len() > 1) {
        note(ui, "Opacity, Feather and Falloff are keyed at this frame. The rest here changes at every key.");
    }
}

/// What the matte of all the shapes goes to, and turning it inside out.
fn combined(ui: &mut Ui, comp: &Comp, now: RotoNow<'_>, node: Id, asks: &mut Vec<Ask>) {
    let from = Source { node, port: "matte".into() };
    let to = fed(comp, &from);
    heading(ui, "Combined matte");
    if to.is_empty() {
        note(ui, "Connect the square output to a mask input to limit an effect.");
    } else {
        note(ui, &format!("It goes to {}.", said(comp, &to)));
        // The viewer may show a branch this one isn't in.
        let g = comp.level_of(node).and_then(|l| comp.graph_at(l).ok());
        if let Some((g, seen)) = g.zip(now.seen).filter(|(g, s)| *s != node && g.nodes.contains_key(s))
            && !downstream(g, &[node]).contains(&seen)
        {
            note(ui, &format!("The viewer shows {}, which doesn't use it.", comp.label(seen)));
        }
    }
    let is_inverter = |id: &Id| comp.node(*id).is_some_and(|n| n.ty.is(INVERT_ALPHA));
    for (id, _) in to.iter().filter(|(id, _)| is_inverter(id)) {
        let name = comp.label(*id);
        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(&name);
            if ui.small_button("Select").accessible_name(format!("Select {name}")).clicked() {
                asks.push(Ask::Select(vec![*id]));
            }
            let view = ui.small_button("View").accessible_name(format!("Show {name} in the viewer"));
            if view.on_hover_text("Put the inverted matte in the viewer").clicked() {
                asks.push(Ask::View(*id));
            }
        });
        let out = fed(comp, &Source::out(*id));
        note(
            ui,
            &match unwired(comp, *id) {
                Some(s) => s,
                None => format!(
                    "{name} goes to {}. Black protects the image, white lets the effect through.",
                    said(comp, &out)
                ),
            },
        );
    }
}

fn invert_action(ui: &mut Ui, comp: &Comp, from: Source, asks: &mut Vec<Ask>) {
    let is_inverter = |id: &Id| comp.node(*id).is_some_and(|n| n.ty.is(INVERT_ALPHA));
    let into: Vec<(Id, String)> = wired(comp, &from).into_iter().filter(|(id, _)| !is_inverter(id)).collect();
    let button = egui::Button::new("+ Add Invert Alpha");
    let r = ui.add(button).accessible_name("Add Invert Alpha to the matte");
    let r = r.on_hover_text("Create a node that flips the combined matte. The shapes stay as they are.");
    let ask = |into: Option<(Id, String)>| Ask::InvertAlpha { from: from.clone(), into };
    if into.is_empty() {
        if r.clicked() {
            asks.push(ask(None));
        }
    } else {
        // Where it goes is told before any wire changes.
        egui::Popup::menu(&r).show(|ui| {
            ui.set_min_width(230.0);
            let new = ui.button("New branch").on_hover_text("No wire changes: connect its output yourself");
            if new.clicked() {
                asks.push(ask(None));
            }
            for (id, input) in &into {
                let at = format!("{}.{input}", comp.label(*id));
                let r = ui.button(format!("Into {at}"));
                let tip = format!("{at} takes the inverted matte instead. Every other wire stays.");
                if r.on_hover_text(tip).clicked() {
                    asks.push(ask(Some((*id, input.clone()))));
                }
            }
        });
    }
}

/// An Invert Alpha in Properties: nothing to set, so what it does and what
/// it is wired to.
pub(crate) fn inverter(ui: &mut Ui, scene: &PropScene<'_>, id: Id, asks: &mut Vec<Ask>) {
    let comp = scene.comp;
    ui.add(egui::Label::new("Turns the matte inside out: solid becomes empty, and empty solid.").wrap());
    if let Some(s) = unwired(comp, id) {
        ui.add(egui::Label::new(RichText::new(s).color(token::WARN)).wrap());
    }
    if let Some(s) = crate::images::connected(comp, id, "in") {
        ui.horizontal_wrapped(|ui| {
            note(ui, "Takes");
            if ui.small_button(format!("{}.{}", s.name, s.port.1)).on_hover_text("Click to select it").clicked() {
                asks.push(Ask::Select(vec![s.port.0]));
            }
        });
    }
    let to = fed(comp, &Source::out(id));
    if !to.is_empty() {
        note(ui, &format!("Goes to {}. Black protects the image, white lets the effect through.", said(comp, &to)));
    }
    ui.add_space(4.0);
    if let Some(ty) = comp.node(id).map(|n| n.ty.to_string())
        && ui.small_button("Read its guide").clicked()
    {
        asks.push(Ask::Guide(ty));
    }
}
