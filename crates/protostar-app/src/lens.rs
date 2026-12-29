// SPDX-License-Identifier: MIT OR Apache-2.0
//! Keep the warp direction and the kind of pixels it produces visible together.
use crate::{
    ask::Ask,
    controls,
    fields::Fields,
    overlay::View,
    props::{self, PANEL, PropScene, Row},
    theme::token,
};
use egui::{Color32, Painter, Stroke, Ui};
use protostar_graph::{Comp, Id, Level, Node, Plain, Source};
use serde_json::{Value as Json, json};

fn grid_key(id: Id) -> egui::Id {
    egui::Id::unique(("lens guides", id))
}

/// A straight reference over the selected result, never part of its pixels.
pub(crate) fn guides(ui: &Ui, painter: &Painter, view: &View, id: Id, size: [f64; 2]) {
    if !ui.data(|d| d.get_temp::<bool>(grid_key(id)).unwrap_or(false)) {
        return;
    }
    let line = |a, b, major: bool| {
        let path = [view.to_screen(a), view.to_screen(b)];
        painter.line_segment(path, Stroke::new(2., Color32::from_black_alpha(104)));
        painter.line_segment(path, Stroke::new(1., if major { token::ACCENT } else { Color32::from_white_alpha(160) }));
    };
    let [w, h] = size;
    let step = w.max(h) / 16.;
    for i in -8..=8 {
        let x = w * 0.5 + f64::from(i) * step;
        let y = h * 0.5 + f64::from(i) * step;
        if (0.0..=w).contains(&x) {
            line([x, 0.], [x, h], i == 0);
        }
        if (0.0..=h).contains(&y) {
            line([0., y], [w, y], i == 0);
        }
    }
}

fn choice(ui: &mut Ui, id: Id, param: &str, now: &str, options: &[(&str, &str, &str)], asks: &mut Vec<Ask>) {
    let pairs = options.iter().map(|(_, label, hint)| (*label, *hint)).collect::<Vec<_>>();
    let index = options.iter().position(|(key, _, _)| *key == now).unwrap_or(0);
    if let Some(i) = controls::segmented(ui, &pairs, index, true) {
        asks.push(Ask::send(json!({"cmd":"param.set","node":id,"param":param,"value":options[i].0})));
    }
}

#[derive(Clone, Copy)]
enum Create {
    Inverse,
    Coordinates,
    Apply,
}

/// Link the animated controls by name. The host updates paths on rename
/// and grouping, and no key IDs or artist curves get duplicated.
fn branch(comp: &Comp, id: Id, kind: Create) -> Option<Json> {
    let level = comp.level_of(id)?;
    let graph = comp.graph_at(level).ok()?;
    let node = graph.nodes.get(&id)?;
    let source = node.inputs.get("in")?.as_ref()?;
    let dest = match level {
        Level::Root => None,
        Level::In(g) => Some(g),
    };
    let [x, y] = node.pos;
    let mut params = json!({});
    for field in ["filter", "pixel_aspect", "direction", "overscan"] {
        if let Some(v) = node.params.get(field) {
            params[field] = json!(v);
        }
    }
    for field in ["k1", "k2", "center"] {
        params[field] = json!({"expr":format!("{}.{field}",node.name)});
    }
    let (ty, at, inputs) = match kind {
        Create::Inverse => {
            let forward =
                node.params.get("direction").and_then(|v| v.at(0.)).is_some_and(|v| v.as_str() == Some("redistort"));
            params["direction"] = json!(if forward { "undistort" } else { "redistort" });
            params["overscan"] = json!(0);
            ("lens-distortion", [x, y + 175.], json!({"in":Source::out(id)}))
        }
        Create::Coordinates => {
            params["output"] = json!("stmap");
            ("lens-distortion", [x + 248., y], json!({"in":source}))
        }
        Create::Apply => {
            let mut p = json!({});
            if let Some(f) = node.params.get("filter") {
                p["filter"] = json!(f);
            }
            params = p;
            ("st-map", [x, y + 175.], json!({"in":source,"map":Source::out(id)}))
        }
    };
    let pos = crate::graph::free_spot(graph, at);
    Some(
        json!({"cmd":"node.add","type":format!("protostar.{ty}@1"),"graph":dest,"params":params,"inputs":inputs,"pos":pos}),
    )
}

fn attached<'a>(comp: &'a Comp, node: &Node, port: &str) -> Option<(Id, &'a Node)> {
    let id = node.inputs.get(port)?.as_ref()?.node;
    Some((id, comp.node(id)?))
}

fn connections(ui: &mut Ui, comp: &Comp, node: &Node, asks: &mut Vec<Ask>) {
    let src = attached(comp, node, "in");
    let map = attached(comp, node, "map");
    ui.horizontal_wrapped(|ui| {
        for (label, input) in [("Source", src), ("Map", map)] {
            ui.weak(label);
            if let Some((_, n)) = input {
                ui.strong(&n.name);
            } else {
                ui.colored_label(token::WARN, "Unconnected");
            }
            ui.add_space(6.);
        }
    });
    let Some((id, n)) = map else {
        ui.label("Connect a LensDistortion ST map or a raw coordinate EXR to Map.");
        return;
    };
    if n.ty.is("protostar.read") {
        if n.params.get("raw_data").and_then(|v| v.at(0.)).is_some_and(|v| v.as_bool() == Some(true)) {
            ui.colored_label(token::STAGED, "Raw data · colour conversion off");
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(token::WARN, "Map may have a colour transform.");
                if ui
                    .button("Enable raw data")
                    .on_hover_text(format!("Change {} for every branch using this Read", n.name))
                    .clicked()
                {
                    asks.push(Ask::send(json!({"cmd":"param.set","node":id,"param":"raw_data","value":true})));
                }
            });
        }
    } else if n.ty.is("protostar.lens-distortion") {
        if n.disabled || !n.params.get("output").and_then(|v| v.at(0.)).is_some_and(|v| v.as_str() == Some("stmap")) {
            ui.colored_label(token::WARN, "Enable the lens and choose ST map on its Output row.");
        } else {
            ui.weak("Expected map · Red / Green · Bottom left · Image edges");
        }
    } else {
        ui.weak("Use raw coordinates. Keep display transforms off the map.");
    }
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
    let comp = scene.comp;
    let lens = node.ty.is("protostar.lens-distortion");
    let value = |key: &str| {
        rows.iter().find(|r| r.param == key).and_then(|r| r.value.as_ref()).and_then(Plain::as_str).unwrap_or("")
    };
    let output = value("output");
    let inverse = value("direction") == "redistort";
    ui.separator();
    egui::ScrollArea::vertical().id_salt(("lens", id)).auto_shrink([false, false]).show(ui, |ui| {
        ui.set_max_width(ui.available_width().min(630.));
        if lens {
            ui.horizontal_wrapped(|ui| {
                choice(
                    ui,
                    id,
                    "direction",
                    value("direction"),
                    &[
                        ("undistort", "Undistort", "Straighten a photographed plate"),
                        ("redistort", "Redistort", "Put the original lens back after compositing"),
                    ],
                    asks,
                );
                let mut grid = ui.data(|d| d.get_temp::<bool>(grid_key(id)).unwrap_or(false));
                if ui
                    .checkbox(&mut grid, "Viewer grid")
                    .on_hover_text("Straight reference lines on this node only. Excluded from renders.")
                    .changed()
                {
                    ui.data_mut(|d| d.insert_temp(grid_key(id), grid));
                }
                if grid && scene.roto.is_some_and(|r| r.seen != Some(id)) {
                    ui.weak(format!("View {} to see the grid.", node.name));
                }
            });
            ui.weak(if inverse {
                "Restore the lens using the same K1 and K2."
            } else {
                "Straighten the plate before tracking or compositing."
            });
            ui.add_space(3.);
        } else {
            connections(ui, comp, node, asks);
            ui.separator();
        }
        for row in rows {
            if lens && matches!(row.param.as_str(), "direction" | "output") {
                continue;
            }
            if !lens && row.param == "use_alpha" && value("channels") == "ba" {
                continue;
            }
            props::row(ui, PANEL, scene, row, fields, asks);
        }
        if !lens {
            return;
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.strong("Output");
            choice(
                ui,
                id,
                "output",
                output,
                &[
                    ("image", "Image", "Warp the plate"),
                    ("stmap", "ST map", "Float coordinates for a separate STMap"),
                    ("valid", "Valid area", "White where the input window supports the filter"),
                ],
                asks,
            );
        });
        if output == "valid" {
            ui.weak("White has source pixels. Black lacks full coverage. Return to Image before rendering.");
            return;
        }
        if node.disabled || attached(comp, node, "in").is_none() {
            ui.colored_label(token::WARN, "Connect and enable the lens to create another branch.");
            return;
        }
        if output == "stmap" {
            ui.weak("Float UV · Red / Green · Bottom left · Image edges");
        } else {
            ui.weak("New nodes link K1, K2 and lens centre. Filter and aspect are copied.");
        }
        ui.horizontal_wrapped(|ui| {
            let mut add = |text: &str, kind: Create, tip: &str| {
                if ui.button(text).on_hover_text(tip).clicked()
                    && let Some(request) = branch(comp, id, kind)
                {
                    asks.push(Ask::AddLensBranch(request));
                }
            };
            if output == "stmap" {
                add("Apply to source", Create::Apply, "Connect this map and its original plate to a new STMap");
            } else {
                add(
                    if inverse { "Add undistort" } else { "Add redistort" },
                    Create::Inverse,
                    "Add the opposite warp below this image. Insert the composite between them.",
                );
                add(
                    "Create ST map",
                    Create::Coordinates,
                    "Add a parallel UV map with the same direction, overscan and source",
                );
            }
        });
    });
}
