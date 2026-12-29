// SPDX-License-Identifier: MIT OR Apache-2.0
//! A miniature point response driven by the renderer's aperture model.
use crate::{ask::Ask, props::Row, theme::token};
use egui::{Color32, RichText, Stroke, Ui, vec2};
use protostar_graph::{Id, ParamValue};
use protostar_nodes::defocus::Aperture;
use serde_json::json;

struct Preset(&'static str, i64, f64);
const PRESETS: [Preset; 4] =
    [Preset("Round", 0, 1.), Preset("Pentagon", 5, 1.), Preset("Hexagon", 6, 1.), Preset("Anamorphic", 0, 0.5)];

fn text<'a>(rows: &'a [Row], key: &str) -> Option<&'a str> {
    rows.iter().find(|r| r.param == key)?.value.as_ref()?.as_str()
}

pub(crate) fn panel(ui: &mut Ui, id: Id, rows: &mut Vec<Row>, asks: &mut Vec<Ask>) {
    let read = |key: &str, default: f32| {
        rows.iter().find(|r| r.param == key).and_then(|r| r.value.as_ref()?.as_f64()).map_or(default, |x| x as f32)
    };
    let blades = text(rows, "aperture") == Some("blades");
    let depth = text(rows, "mode") == Some("depth");
    let n = if blades { read("blades", 6.) as u32 } else { 0 };
    let aspect = read("aspect", 1.);
    let roundness = read("roundness", 0.);
    let angle = read("rotation", 0.);
    let iris = Aperture::new(n, roundness, angle, aspect);
    let fields = ["aperture", "blades", "rotation", "roundness", "aspect"];
    let driven = rows.iter().any(|r| fields.contains(&r.param.as_str()) && !matches!(r.stored, ParamValue::Const(_)));
    ui.horizontal(|ui| {
        let (rect, response) = ui.allocate_exact_size(vec2(72., 72.), egui::Sense::hover());
        let centre = rect.center();
        ui.painter().rect_filled(rect, 5., token::BG);
        ui.painter().circle_stroke(centre, 29., Stroke::new(1., token::SURFACE_2));
        let vertices = (0..144)
            .map(|i| {
                let [x, y] = iris.outline(i as f32 * std::f32::consts::TAU / 144.);
                centre + vec2(x, y) * 29.
            })
            .collect();
        ui.painter().add(egui::Shape::convex_polygon(vertices, Color32::from_rgb(255, 207, 138), Stroke::NONE));
        response.on_hover_text("Aperture outline at a fixed scale. Size and focus determine its radius in the shot.");
        ui.vertical(|ui| {
            ui.strong("Highlight shape");
            ui.horizontal_wrapped(|ui| {
                for Preset(label, count, ratio) in PRESETS {
                    let on = n == count as u32
                        && (aspect - ratio as f32).abs() < 0.0001
                        && (!blades || (angle == 0. && roundness == 0.));
                    if ui
                        .add_enabled(!driven, egui::Button::selectable(on, label))
                        .on_hover_text("Set only the aperture. Size, focus and depth settings stay in place.")
                        .clicked()
                        && !on
                    {
                        let values = [
                            json!(if count > 0 { "blades" } else { "circle" }),
                            json!(if count > 0 { count } else { 6 }),
                            json!(0.),
                            json!(0.),
                            json!(ratio),
                        ];
                        let requests = fields
                            .into_iter()
                            .zip(values)
                            .map(|(param, value)| json!({"cmd":"param.set","node":id,"param":param,"value":value}))
                            .collect();
                        asks.push(Ask::Together { label: format!("Set {label} aperture"), requests, at: None });
                    }
                }
            });
            let note = if driven {
                "Edit the keyed or linked aperture below."
            } else if depth {
                "Focus uses the units of the depth layer."
            } else {
                "Size is the long radius in pixels."
            };
            ui.label(RichText::new(note).small().color(token::MUTED));
        });
    });
    ui.separator();
    rows.retain(|r| match r.param.as_str() {
        "focus" | "maximum" | "depth_layer" => depth,
        "blades" | "roundness" | "rotation" => blades,
        _ => true,
    });
}
