// SPDX-License-Identifier: MIT OR Apache-2.0
//! Properties for a node with Lift, Gamma and Gain, as Grade (ui-design.md,
//! Properties; ADR 0064): a wheel and a level for each, its exact numbers,
//! and every other setting beside them, or under them where the pane is
//! narrow. The rows are the manifest's own, so nothing is left out.

use egui::{Rect, RichText, Sense, Ui, UiBuilder, pos2, vec2};
use protostar_graph::manifest::ParamType;
use protostar_graph::{ParamValue, Plain};
use serde_json::Value as Json;

use crate::ask::Ask;
use crate::controls;
use crate::fields::{Face, Fields, Number, Out, fit_number, show_number};
use crate::icons;
use crate::props::{self, PropScene, Row};
use crate::theme::{self, token};
use crate::wheels::{self, Moves, Turned};

/// The three with a wheel, in the order they are drawn: from the darks up.
const WHEELS: [&str; 3] = ["lift", "gamma", "gain"];
/// The other settings used most, above the rest.
const FIRST: [&str; 4] = ["contrast", "multiply", "offset", "mix"];
/// Wide enough for the wheels beside the other settings.
const WIDE: f32 = 640.0;

/// The rows with wheels, when the node has all three.
fn wheels_of(rows: &[Row]) -> Option<[&Row; 3]> {
    let find = |name: &str| {
        rows.iter().find(|r| !r.knob && r.param == name && r.spec.ty == ParamType::Colour && rgb(r).is_some())
    };
    Some([find(WHEELS[0])?, find(WHEELS[1])?, find(WHEELS[2])?])
}

/// Whether these rows get wheels.
#[must_use]
pub fn fits(rows: &[Row]) -> bool {
    wheels_of(rows).is_some()
}

fn numbers(row: &Row) -> Option<Vec<f64>> {
    row.value.as_ref()?.numbers().filter(|n| n.len() >= 3)
}

fn rgb(row: &Row) -> Option<[f64; 3]> {
    numbers(row).map(|n| [n[0], n[1], n[2]])
}

/// Whether a wheel or level may set it: not what an expression gives.
fn live(row: &Row) -> bool {
    match &row.stored {
        ParamValue::Expr(_) => false,
        ParamValue::Split(parts) => !parts.iter().any(|p| matches!(p, ParamValue::Expr(_))),
        _ => true,
    }
}

fn moves(row: &Row) -> Moves {
    Moves::of(&row.default.as_ref().and_then(Plain::numbers).unwrap_or_else(|| vec![1.0; 3]))
}

/// `row` set to this red, green and blue, inside its hard limits, its alpha
/// as it is.
fn put(scene: &PropScene<'_>, row: &Row, c: [f64; 3]) -> Json {
    let mut v = numbers(row).unwrap_or_default();
    for (to, from) in v.iter_mut().zip(c) {
        *to = from.clamp(row.spec.min.unwrap_or(f64::MIN), row.spec.max.unwrap_or(f64::MAX));
    }
    row.set(&Plain::floats(v), scene.frame)
}

fn what(scene: &PropScene<'_>, row: &Row) -> String {
    format!("Set {}.{}", scene.comp.label(row.node), row.param)
}

/// Draws the panel in what is left of `ui`.
pub fn ui(ui: &mut Ui, scene: &PropScene<'_>, rows: &[Row], open: &mut bool, fields: &mut Fields, asks: &mut Vec<Ask>) {
    let Some(three) = wheels_of(rows) else { return };
    let id = three[0].node;
    let manifest = scene.comp.node(id).and_then(|n| scene.registry.get(&n.ty));
    let others = rows.iter().filter(|r| !WHEELS.contains(&r.param.as_str()));
    let (shared, mut rest): (Vec<&Row>, Vec<&Row>) = others.partition(|r| props::is_shared(manifest.map(|m| &**m), r));
    rest.sort_by_key(|r| FIRST.iter().position(|f| *f == r.param).unwrap_or(FIRST.len()));
    let all = ui.available_rect_before_wrap();
    if all.width() < WIDE {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            heading(ui, "Tone");
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for r in three {
                    level_row(ui, scene, r, fields, asks);
                }
            });
            rule(ui);
            heading(ui, "Colour balance");
            let gap = if ui.available_width() < 230.0 { 4.0 } else { 12.0 };
            let w = (ui.available_width() - 2.0 * gap) / 3.0;
            let size = (w - 4.0).clamp(44.0, 110.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for r in three {
                    ui.allocate_ui_with_layout(
                        vec2(w, size + 26.0),
                        egui::Layout::top_down(egui::Align::Center),
                        |ui| {
                            ui.set_width(w);
                            title(ui, scene, r, false, fields, asks);
                            turn(ui, scene, r, size, fields, asks);
                        },
                    );
                }
            });
            ui.add_space(4.0);
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for r in three {
                    exact_row(ui, scene, r, fields, asks);
                }
            });
            rule(ui);
            heading(ui, "Adjustments");
            adjustments(ui, scene, &rest, fields, asks);
            if props::shared_fold(ui, scene, id, &shared, open, fields) {
                adjustments(ui, scene, &shared, fields, asks);
            }
        });
        return;
    }

    // The wheels to the left, as large as the height lets them; the rest
    // to the right. Each scrolls by itself in a short pane.
    let col = (all.width() * 0.19).clamp(140.0, 210.0);
    let gap = 18.0;
    let left = Rect::from_min_size(all.min, vec2(3.0 * col + 2.0 * gap, all.height()));
    let mut side = ui.new_child(UiBuilder::new().max_rect(left).id_salt("wheels"));
    egui::ScrollArea::vertical().id_salt("wheels").auto_shrink([false, false]).show(&mut side, |ui| {
        // What the title, the level and the numbers leave.
        let size = (all.height() - 92.0).clamp(64.0, 136.0).min(col - 8.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for r in three {
                ui.allocate_ui_with_layout(vec2(col, size), egui::Layout::top_down(egui::Align::Center), |ui| {
                    ui.set_width(col);
                    title(ui, scene, r, true, fields, asks);
                    turn(ui, scene, r, size, fields, asks);
                    ui.add_space(2.0);
                    ui.horizontal(|ui| level(ui, scene, r, fields, asks));
                    props::exact(ui, props::PANEL, true, scene, r, fields, asks);
                });
            }
        });
    });
    let x = left.max.x + 18.0;
    ui.painter().vline(x, all.y_range().shrink(4.0), egui::Stroke::new(1.0, token::LINE));
    let right = Rect::from_min_max(pos2(x + 18.0, all.min.y), all.max);
    let mut side = ui.new_child(UiBuilder::new().max_rect(right).id_salt("adjustments"));
    egui::ScrollArea::vertical().id_salt("adjustments").auto_shrink([false, false]).show(&mut side, |ui| {
        heading(ui, "Adjustments");
        adjustments(ui, scene, &rest, fields, asks);
        if props::shared_fold(ui, scene, id, &shared, open, fields) {
            adjustments(ui, scene, &shared, fields, asks);
        }
    });
    ui.allocate_rect(all, Sense::hover());
}

fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).family(theme::semibold()));
    ui.add_space(2.0);
}

fn rule(ui: &mut Ui) {
    ui.add_space(4.0);
    ui.separator();
    ui.add_space(2.0);
}

/// A wheel's name, with what its label does elsewhere, and a reset. With
/// `keys`, its swatch and key diamond.
fn title(ui: &mut Ui, scene: &PropScene<'_>, row: &Row, keys: bool, fields: &mut Fields, asks: &mut Vec<Ask>) {
    let w = ui.available_width();
    ui.allocate_ui_with_layout(vec2(w, 22.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let extra = if keys { 48.0 + 26.0 } else { 0.0 };
        let name = ui.painter().layout_no_wrap(row.label(), theme::bold(13.5), token::TEXT).size().x;
        ui.add_space(((w - name - 20.0 - extra) / 2.0).max(0.0));
        props::name(ui, props::PANEL, scene, row, RichText::new(row.label()).font(theme::bold(13.5)), fields, asks);
        // In a very narrow pane the name's menu has it.
        if w >= 66.0 {
            reset(ui, row, asks);
        }
        if keys {
            props::swatch(ui, props::PANEL, scene, row, vec2(22.0, 14.0), asks);
            props::keys(ui, scene, row, asks);
        }
    });
}

/// Puts a row's default back; faint while it has it.
fn reset(ui: &mut Ui, row: &Row, asks: &mut Vec<Ask>) {
    let (r, resp) = ui.allocate_exact_size(vec2(18.0, 20.0), Sense::click());
    let ink = match (row.changed(), resp.hovered()) {
        (false, _) => token::LINE,
        (true, false) => token::MUTED,
        (true, true) => token::TEXT,
    };
    icons::reset(ui.painter(), Rect::from_center_size(r.center(), vec2(13.0, 13.0)), ink);
    if !row.changed() {
        return;
    }
    let name = format!("Reset {}", row.label());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
    if resp.on_hover_text("Put the default back").clicked() {
        asks.extend(row.reset());
    }
}

/// The wheel itself.
fn turn(ui: &mut Ui, scene: &PropScene<'_>, row: &Row, size: f32, fields: &mut Fields, asks: &mut Vec<Ask>) {
    let Some(c) = rgb(row) else { return };
    let (out, r) = wheels::wheel(ui, &format!("{} wheel", row.label()), c, moves(row), size, live(row));
    if out.is_some() || r.has_focus() {
        // K keys it.
        props::touch(row, fields);
    }
    if r.contains_pointer() {
        fields.hovered = Some((row.node, row.param.clone()));
    }
    match out {
        Some(Turned::Dragged(c)) => asks.push(Ask::Drag { what: what(scene, row), request: put(scene, row, c) }),
        Some(Turned::Neutral(c)) => asks.push(Ask::send(put(scene, row, c))),
        None => {}
    }
    let tip = if live(row) {
        "Drag towards a colour to add it; the level stays. Shift goes slower, and a double-click makes it neutral."
    } else {
        "An expression gives this value."
    };
    r.on_hover_text(tip);
}

/// A number and a rail for the mean of red, green and blue.
fn level(ui: &mut Ui, scene: &PropScene<'_>, row: &Row, fields: &mut Fields, asks: &mut Vec<Ask>) {
    let Some(c) = rgb(row) else { return };
    let (label, now) = (row.label(), wheels::level(c));
    let [a, b] = row.spec.range.unwrap_or([0.0, 1.0]);
    let key = format!("{}.{}.{}.level", props::PANEL, row.node, row.param);
    let room = ui.available_width();
    let live = live(row);
    let to = |v: f64| put(scene, row, wheels::with_level(c, v, moves(row)));
    // The number first, as in every row, then the rail where it fits. Under
    // a wheel there is less room, so the rail is shorter.
    let field = controls::NUMBER.min(room);
    let rail = room - field - 2.0 * controls::GAP;
    ui.spacing_mut().item_spacing.x = 0.0;
    let number = live.then(|| Number { value: now, speed: props::speed(&row.spec), whole: false });
    let shown = fit_number(now, show_number(now, 3), 8);
    let (out, r) = fields.show(ui, &key, &format!("{label} level"), &shown, Face::number(field), number);
    if rail >= 44.0 {
        ui.add_space(controls::GAP);
        let (v, r) = controls::rail(ui, &format!("{label} level slider"), now, [a, b], rail, false, live);
        if r.has_focus() || r.dragged() {
            props::touch(row, fields);
        }
        if let Some(v) = v.map(|v| props::round3(v, b - a)).filter(|v| (v - now).abs() > 1e-9) {
            let (what, request) = (what(scene, row), to(v));
            asks.push(if ui.input(|i| i.pointer.any_down()) {
                Ask::Drag { what, request }
            } else {
                Ask::Step { what, request }
            });
        }
    }
    if r.has_focus() {
        props::touch(row, fields);
    }
    match out {
        Out::Quiet => {}
        Out::Typed(t) => match t.trim().parse::<f64>() {
            Ok(v) if v.is_finite() && live => asks.push(Ask::Typed { field: key.clone(), request: to(v) }),
            _ => fields.refused(&key, "Takes a number.".into()),
        },
        Out::Dragged(v) => asks.push(Ask::Drag { what: what(scene, row), request: to(v) }),
        Out::Stepped(v) => asks.push(Ask::Step { what: what(scene, row), request: to(v) }),
    }
    let tip = "The mean of red, green and blue. Changing it keeps their balance.";
    if let Some(e) = fields.error(&key) {
        r.on_hover_text(e.to_owned());
    } else {
        r.on_hover_text(tip);
    }
}

/// In a narrow pane: a name, its level and its key.
fn level_row(ui: &mut Ui, scene: &PropScene<'_>, row: &Row, fields: &mut Fields, asks: &mut Vec<Ask>) {
    line(ui, scene, row, fields, asks, |ui, fields, asks| {
        ui.horizontal(|ui| level(ui, scene, row, fields, asks));
    });
}

/// In a narrow pane: a name and its four numbers.
fn exact_row(ui: &mut Ui, scene: &PropScene<'_>, row: &Row, fields: &mut Fields, asks: &mut Vec<Ask>) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let (at, _) = ui.allocate_exact_size(vec2(46.0, controls::ROW), Sense::hover());
        let font = egui::FontId::proportional(12.0);
        ui.painter().text(at.left_center(), egui::Align2::LEFT_CENTER, row.label(), font, token::MUTED);
        if ui.available_width() > 180.0 {
            let cell = vec2(18.0, controls::ROW);
            let down = egui::Layout::centered_and_justified(egui::Direction::TopDown);
            ui.allocate_ui_with_layout(cell, down, |ui| {
                props::swatch(ui, props::PANEL, scene, row, vec2(18.0, controls::FACE), asks);
            });
        }
        let w = ui.available_width();
        ui.allocate_ui_with_layout(vec2(w, controls::ROW), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_width(w);
            props::exact(ui, props::PANEL, true, scene, row, fields, asks);
        });
    });
}

/// A row's dot, name, control and keys, as [`props::row`] lays them out.
fn line(
    ui: &mut Ui,
    scene: &PropScene<'_>,
    row: &Row,
    fields: &mut Fields,
    asks: &mut Vec<Ask>,
    control: impl FnOnce(&mut Ui, &mut Fields, &mut Vec<Ask>),
) {
    props::line(ui, props::PANEL, scene, row, fields, asks, control);
}

/// The other settings. A colour whose red, green and blue agree is a level,
/// and its numbers open with the arrow before it.
fn adjustments(ui: &mut Ui, scene: &PropScene<'_>, rows: &[&Row], fields: &mut Fields, asks: &mut Vec<Ask>) {
    ui.spacing_mut().item_spacing.y = 0.0;
    for r in rows {
        let even = rgb(r).filter(|c| c[0] == c[1] && c[1] == c[2]).is_some() && live(r);
        if r.spec.ty != ParamType::Colour || !even {
            props::row(ui, props::PANEL, scene, r, fields, asks);
            continue;
        }
        let memory = egui::Id::unique(("channels", r.node, &r.param));
        let mut open = ui.data(|d| d.get_temp::<bool>(memory)).unwrap_or(false);
        line(ui, scene, r, fields, asks, |ui, fields, asks| {
            ui.horizontal(|ui| {
                // At the end of the label's cell, so the number starts where
                // every row's does.
                let cell = ui.max_rect();
                let at = Rect::from_min_size(cell.min - vec2(16.0, 0.0), vec2(16.0, controls::ROW));
                let resp = ui.interact(at, memory.with("arrow"), Sense::click());
                let ink = if resp.hovered() || resp.has_focus() { token::TEXT } else { token::MUTED };
                icons::chevron(ui.painter(), at.center(), 3.5, open, ink);
                let name = format!("{} channels", r.label());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
                if resp.on_hover_text("Red, green, blue and alpha by themselves").clicked() {
                    open = !open;
                }
                level(ui, scene, r, fields, asks);
            });
            if open {
                props::exact(ui, props::PANEL, false, scene, r, fields, asks);
            }
        });
        ui.data_mut(|d| d.insert_temp(memory, open));
    }
}
