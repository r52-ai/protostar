// SPDX-License-Identifier: MIT OR Apache-2.0
//! An explicit place → track → export workflow. Match tuning stays folded.

use egui::{Button, RichText, Ui};
use protostar_graph::{
    Id, Node, PortType,
    tracking::{MAX_POINTS, Tracks},
};
use protostar_nodes::tracker::Settings;

use super::{
    State,
    export::{Motion, Output},
    set,
};
use crate::{
    ask::Ask,
    fields::Fields,
    props::{self, PANEL, PropScene, Row},
    theme::{self, token},
};

pub(crate) fn panel(
    ui: &mut Ui,
    scene: &PropScene<'_>,
    id: Id,
    node: &Node,
    rows: &[Row],
    fields: &mut Fields,
    asks: &mut Vec<Ask>,
) {
    let mut data = match Tracks::from_node(node) {
        Ok(data) => data,
        Err(e) => {
            ui.colored_label(token::WARN, e);
            return;
        }
    };
    let planar = node.ty.is("protostar.planar-tracker");
    if planar && let Err(e) = protostar_nodes::planar::verify(&data) {
        ui.colored_label(token::WARN, e);
        if ui.button("Clear surface").clicked() {
            data.points.clear();
            asks.push(Ask::send(set(id, &data)));
        }
        return;
    }
    let mut state = State::load(ui.ctx(), id);
    state.selected = state.selected.min(data.points.len().saturating_sub(1));
    let f = scene.frame.round() as i64;
    let frames = scene.comp.settings.frames;
    let range = scene.renders.map_or([frames.first, frames.last], |(_, r)| r);
    let connected = node.inputs.get("in").is_some_and(Option::is_some);
    let mut changed = false;
    ui.separator();
    egui::ScrollArea::vertical().id_salt(("tracks", id)).auto_shrink([false, false]).show(ui, |ui| {
        if let Some((current, end)) = state.progress {
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                ui.label(format!("Tracking   {current}  →  {end}"));
                if ui.button("Cancel tracking").clicked() {
                    asks.push(Ask::CancelTrack);
                }
            });
        }
        if !connected {
            ui.colored_label(token::WARN, "Connect a plate to the image input.");
        } else if node.disabled {
            ui.colored_label(token::WARN, "Enable this node to track.");
        } else if scene.frame.fract() != 0. {
            ui.colored_label(token::WARN, "Choose a whole frame to track.");
        }
        ui.add_enabled_ui(state.progress.is_none(), |ui| {
            let ready = connected && !node.disabled && scene.frame.fract() == 0.;
            ui.horizontal_wrapped(|ui| {
                let label = if state.placing {
                    "Cancel placement"
                } else if !planar {
                    "Add point"
                } else if data.points.is_empty() {
                    "Draw surface"
                } else {
                    "Redraw here"
                };
                if ui
                    .add_enabled(
                        ready && data.points.len() < MAX_POINTS,
                        if data.points.is_empty() || state.placing {
                            theme::main_button(label)
                        } else {
                            Button::new(label)
                        },
                    )
                    .on_hover_text(if planar {
                        "Click four corners clockwise from the top left. Esc cancels."
                    } else {
                        "Click a textured corner in the Viewer. Escape cancels placement."
                    })
                    .clicked()
                {
                    state.placing = !state.placing;
                    state.surface.corners.clear();
                    state.surface.started = None;
                    state.message = None;
                    if state.placing {
                        asks.push(Ask::ShowTracker(id));
                    }
                }
                if ui
                    .add_enabled(connected, Button::new("Show plate"))
                    .on_hover_text("Select the tracker and view its image with markers")
                    .clicked()
                {
                    asks.push(Ask::ShowTracker(id));
                }
                if !data.points.is_empty() {
                    ui.add_space(2.);
                    if ui
                        .button(format!("Ref  {}", data.reference))
                        .on_hover_text("Go to the reference frame")
                        .clicked()
                    {
                        asks.push(Ask::Frame(data.reference as f64));
                    }
                    if ui
                        .add_enabled(
                            f != data.reference
                                && scene.frame.fract() == 0.
                                && (!planar || data.points[0].sample(f).is_some()),
                            Button::new("Set reference"),
                        )
                        .on_hover_text("Use this frame as the resting pose for motion exports")
                        .clicked()
                    {
                        data.reference = f;
                        changed = true;
                    }
                }
            });
            if planar {
                changed |= super::surface::controls(ui, scene, id, &mut state, &mut data, ready);
            } else if state.placing {
                ui.colored_label(token::STAGED, "Click a distinct corner in the Viewer. Esc cancels.");
            } else if data.points.is_empty() && connected {
                ui.label("Add a point on a sharp corner. Track it, then export editable keys.");
            }
            if !data.points.is_empty() {
                if !planar {
                    changed |= points(ui, &mut data, &mut state, f);
                }
                let enabled = data.points.iter().filter(|p| p.enabled).count();
                let missing = data.points.iter().find(|p| p.enabled && p.sample(f).is_none());
                let can =
                    ready && !state.placing && enabled > 0 && missing.is_none() && (range[0]..=range[1]).contains(&f);
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.strong(if planar { "Track surface" } else { "Track points" });
                    ui.colored_label(token::MUTED, format!("In {}    Out {}", range[0], range[1]));
                });
                let columns = if ui.available_width() >= 360. {
                    4
                } else if ui.available_width() >= 190. {
                    2
                } else {
                    1
                };
                let actions = [
                    ("Track back", range[0], "Track to In"),
                    ("Step back", f - 1, "Track one frame backward"),
                    ("Step forward", f + 1, "Track one frame forward"),
                    ("Track forward", range[1], "Track to Out"),
                ];
                for group in actions.chunks(columns) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.;
                        ui.spacing_mut().button_padding.x = 2.;
                        let w = (ui.available_width() + 4.) / columns as f32 - 4.;
                        for &(label, end, tip) in group {
                            let primary = if f == range[1] { "Track back" } else { "Track forward" };
                            let button =
                                if label == primary && can { theme::main_button(label) } else { Button::new(label) };
                            if ui
                                .add_enabled(
                                    can && end != f && (range[0]..=range[1]).contains(&end),
                                    button.min_size(egui::vec2(w, 25.)),
                                )
                                .on_hover_text(format!("{tip} · {end}"))
                                .clicked()
                            {
                                asks.push(Ask::Track { node: id, end });
                            }
                        }
                    });
                }
                if let Some(p) = missing
                    && !planar
                {
                    ui.colored_label(
                        token::WARN,
                        format!(
                            "{} has no point at {f}. Click or drag its hollow marker, or return to a tracked frame.",
                            p.name
                        ),
                    );
                } else if !(range[0]..=range[1]).contains(&f) {
                    ui.colored_label(token::WARN, "Move the playhead inside the play range.");
                } else if enabled == 0 {
                    ui.colored_label(token::MUTED, "Enable a point to track it.");
                }
            }
            if let Some((text, warn)) = &state.message {
                ui.colored_label(if *warn { token::WARN } else { token::STAGED }, text);
                if let Some(retry) = state.retry
                    && f != retry
                    && ui.button(format!("Fix frame {retry}")).clicked()
                {
                    asks.extend([Ask::ShowTracker(id), Ask::Frame(retry as f64)]);
                }
            }
            let s = Settings::read(node);
            let settings = if planar {
                format!("Match settings   ·   Search {} px    Min {:.0}%", s.search, s.threshold * 100.)
            } else {
                format!(
                    "Match settings   ·   Pattern {} px    Search {} px    Min {:.0}%",
                    s.pattern,
                    s.search,
                    s.threshold * 100.
                )
            };
            egui::CollapsingHeader::new(settings).id_salt(("match settings", id)).show(ui, |ui| {
                for row in rows.iter().filter(|r| r.param != "tracks") {
                    props::row(ui, PANEL, scene, row, fields, asks);
                }
                ui.label(
                    RichText::new(if planar {
                        "Min. match tests individual texture patches. The grid shows the fitted perspective."
                    } else {
                        "Inner box = pattern. Outer box = search area. A larger search takes longer."
                    })
                    .small()
                    .color(token::MUTED),
                );
            });
            if !data.points.is_empty() {
                ui.separator();
                export_controls(ui, scene, id, &data, &mut state, asks);
            }
        });
    });
    if changed {
        state.message = None;
        state.placing = false;
        asks.push(Ask::send(set(id, &data)));
    }
    state.save(ui.ctx(), id);
}

fn points(ui: &mut Ui, data: &mut Tracks, state: &mut State, f: i64) -> bool {
    let mut changed = false;
    egui::Frame::new().fill(token::FIELD).inner_margin(6).corner_radius(4).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        egui::ScrollArea::vertical().id_salt("markers").max_height(145.).auto_shrink([false, true]).show(ui, |ui| {
            for (i, p) in data.points.iter_mut().enumerate() {
                ui.horizontal_wrapped(|ui| {
                    changed |= ui
                        .checkbox(&mut p.enabled, "")
                        .accessible_name(format!("Enable {}", p.name))
                        .on_hover_text("Include in analysis and export")
                        .changed();
                    if ui.selectable_label(i == state.selected, &p.name).clicked() {
                        state.selected = i;
                    }
                    let first = p.keys[0].frame;
                    let last = p.keys[p.keys.len() - 1].frame;
                    ui.colored_label(token::MUTED, format!("{first}–{last}"));
                    if let Some(s) = p.sample(f) {
                        let label = s.score.map_or_else(|| "Manual".to_owned(), |v| format!("{:.0}% match", v * 100.));
                        ui.colored_label(if p.enabled { token::STAGED } else { token::MUTED }, label);
                    } else {
                        ui.colored_label(token::MUTED, "No sample");
                    }
                });
                if i == state.selected
                    && let Some(s) = p.sample(f)
                {
                    ui.label(
                        RichText::new(format!("X {:.1}    Y {:.1}", s.at[0], s.at[1])).monospace().color(token::MUTED),
                    );
                }
            }
        });
    });
    let p = &mut data.points[state.selected];
    let mut remove = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(format!("Edit {}", p.name)).color(token::MUTED));
        if ui
            .add_enabled(p.sample(f).is_some() && p.keys[0].frame < f, Button::new("Trim before"))
            .on_hover_text("Remove earlier samples of this point only")
            .clicked()
        {
            p.keys.retain(|s| s.frame >= f);
            changed = true;
        }
        if ui
            .add_enabled(p.sample(f).is_some() && p.keys[p.keys.len() - 1].frame > f, Button::new("Trim after"))
            .on_hover_text("Remove later samples of this point only")
            .clicked()
        {
            p.keys.retain(|s| s.frame <= f);
            changed = true;
        }
        remove =
            ui.button("Remove point").on_hover_text("Remove this track and its samples. Undo restores them.").clicked();
    });
    if remove {
        data.points.remove(state.selected);
        changed = true;
    }
    changed
}

fn export_controls(ui: &mut Ui, scene: &PropScene<'_>, id: Id, data: &Tracks, state: &mut State, asks: &mut Vec<Ask>) {
    let count = data.points.iter().filter(|p| p.enabled).count();
    let planar = scene.comp.node(id).is_some_and(|n| n.ty.is("protostar.planar-tracker"));
    let motion = Motion::new(data);
    ui.horizontal_wrapped(|ui| {
        ui.strong("Export motion");
        match &motion {
            Ok(m) => {
                let model = if planar {
                    "Perspective"
                } else if count == 1 {
                    "Translation"
                } else {
                    "Translation, rotation and scale"
                };
                ui.colored_label(token::STAGED, format!("{model}   ·   {}–{}", m.first, m.last));
            }
            Err(e) => {
                ui.colored_label(
                    token::MUTED,
                    if planar && data.points[0].keys.len() == 1 { "Track two or more frames." } else { e },
                );
            }
        }
    });
    let Some(graph) = scene.comp.level_of(id).and_then(|l| scene.comp.graph_at(l).ok()) else { return };
    let options = |roto: bool, selected: &mut Option<Id>, ui: &mut Ui| {
        *selected = selected.filter(|s| graph.nodes.contains_key(s));
        let label = if roto { "Choose Roto" } else { "Connect later" };
        egui::ComboBox::from_id_salt(("track source", id, roto))
            .selected_text(selected.map_or(label, |s| &graph.nodes[&s].name))
            .width(130.)
            .show_ui(ui, |ui| {
                ui.selectable_value(selected, None, label);
                for (&other, n) in &graph.nodes {
                    let valid = if roto {
                        n.ty.is("protostar.roto")
                    } else {
                        other != id
                            && scene.comp.ports(scene.registry, other).ok().and_then(|p| p.output("out"))
                                == Some(PortType::Image)
                    };
                    if valid {
                        ui.selectable_value(selected, Some(other), &n.name);
                    }
                }
            })
            .response
            .accessible_name(if roto { "Roto source" } else { "Insert source" });
    };
    // Prime the full-resolution size lookup before export. A proxy
    // or a cropped plate can have a different centre from the comp.
    let plate_size = scene.images.and_then(|i| i.size(id));
    let insert_size = state.insert.and_then(|src| scene.images?.size(src));
    let mut action = None;
    ui.add_enabled_ui(motion.is_ok(), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label("Insert");
            options(false, &mut state.insert, ui);
            if !planar
                && ui
                    .button("Match move")
                    .on_hover_text("New Transform for a graphic aligned on the reference frame")
                    .clicked()
            {
                action = Some(Output::Match);
            }
            if ui
                .add_enabled(count == 4, Button::new("CornerPin"))
                .on_hover_text(if planar {
                    "Fit the entire insert to the measured surface"
                } else {
                    "Place four points clockwise from top left to pin an insert"
                })
                .clicked()
            {
                action = Some(Output::Pin);
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("Stabilize plate")
                .on_hover_text(if planar {
                    "New inverse CornerPin holds the surface still at its reference pose"
                } else {
                    "New inverse Transform connected to Tracker2D"
                })
                .clicked()
            {
                action = Some(if planar { Output::StabilizePlane } else { Output::Stabilize });
            }
            if ui
                .button("Clone Paint")
                .on_hover_text("Copy this motion to a new ClonePaint node and open it in the Viewer")
                .clicked()
            {
                action = Some(Output::Paint);
            }
            if !planar && graph.nodes.values().any(|n| n.ty.is("protostar.roto")) {
                options(true, &mut state.roto, ui);
                if ui
                    .add_enabled(state.roto.is_some(), Button::new("Track Roto copy"))
                    .on_hover_text("Copy the reference shapes into a new animated Roto. The original stays as drawn.")
                    .clicked()
                {
                    action = state.roto.map(Output::Roto);
                }
            }
        });
    });
    if count == 4 && !planar {
        ui.small("CornerPin order   Top left → top right → bottom right → bottom left");
    }
    if let (Some(action), Ok(m)) = (action, motion) {
        let format = scene.comp.settings.format;
        let input_size = match action {
            Output::Match if state.insert.is_some() => insert_size,
            Output::Stabilize | Output::StabilizePlane => plate_size,
            _ => Some([format.width, format.height]),
        };
        if count > 1 && input_size.is_none() {
            state.show("Waiting for the full image size. Check the input and try again.".into(), true);
            return;
        }
        let size = input_size.unwrap_or([format.width, format.height]).map(f64::from);
        match m.request(scene.comp, id, action, state.insert, size) {
            Ok(request) => asks.push(Ask::ExportTracks { node: id, request }),
            Err(e) => state.show(e, true),
        }
    }
}
