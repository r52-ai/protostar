// SPDX-License-Identifier: MIT OR Apache-2.0
//! Choosing from what the comp's OCIO config names (ADR 0053): a file's
//! colour space, a display, a view, and the comp's config and working space.
//! The spaces used most come first, then the rest by what they are for.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use egui::{RichText, Ui};
use protostar_color::Colour;
use protostar_graph::comp::{ColourSettings, Settings};
use protostar_graph::manifest::NameList;
use protostar_graph::{Comp, Id};
use protostar_io::image::ImageFile;
use protostar_io::sequence::Sequence;
use serde_json::json;

use crate::ask::Ask;
use crate::controls;
use crate::theme::{self, token};
use crate::viewer::ViewerPanel;

/// The spaces most files and comps use, in the order they are offered: the
/// ones the config has.
const COMMON: [&str; 8] = [
    "ACEScg",
    "ACES2065-1",
    "Linear Rec.709 (sRGB)",
    "sRGB Encoded Rec.709 (sRGB)",
    "Rec.1886 Rec.709 - Display",
    "ACEScct",
    "ARRI LogC4",
    "Raw",
];

/// The configs the comp's settings offer, with their labels.
const CONFIGS: [(&str, &str, &str); 2] = [
    ("builtin:aces-cg", "ACES 2.0 CG", "The ACES spaces for CG and compositing."),
    (
        "builtin:studio-config-v4.0.0_aces-v2.0_ocio-v2.5",
        "ACES 2.0 Studio",
        "The same, and the log spaces of ARRI, RED, Sony, Canon and other cameras.",
    ),
];

/// What the pickers read: the config, and the space each Read looked at so
/// far takes its file to be in, when it isn't told.
#[derive(Clone, Copy, Debug)]
pub struct Names<'a> {
    pub colour: &'a Colour,
    pub found: &'a HashMap<Id, String>,
}

impl<'a> Names<'a> {
    /// The comp's, once its config is loaded.
    pub(crate) fn of(viewer: &'a ViewerPanel, comp: &Comp, found: &'a HashMap<Id, String>) -> Option<Self> {
        viewer.loaded(&comp.settings.colour.config).map(|colour| Self { colour, found })
    }
}

/// The space the first file of `path`, `@NAME`s expanded, is in by its own
/// tag or the config's file rules; `None` when there is no such file.
#[must_use]
pub fn of_file(colour: &Colour, path: &str) -> Option<String> {
    let seq = Sequence::parse(Path::new(path));
    let file = if seq.is_single() { seq.path(0) } else { seq.path(*seq.frames().ok()?.first()?) };
    if !file.is_file() {
        return None;
    }
    // A PNG or JPEG has no tag, and would be decoded to find that out.
    let tagged = seq.is_movie() || file.extension().is_some_and(|e| e.eq_ignore_ascii_case("exr"));
    let parts = tagged.then(|| ImageFile::open(&file)).transpose().ok().flatten().map(|f| f.parts());
    let parts = parts.and_then(Result::ok).unwrap_or_default();
    let text = parts.first().map(|p| p.text.as_slice()).unwrap_or_default();
    Some(colour.input_space(&file.to_string_lossy(), text).space)
}

/// The spaces, under headings.
fn groups(colour: &Colour) -> Vec<(&'static str, Vec<String>)> {
    let all = colour.spaces();
    let common: Vec<String> =
        COMMON.iter().filter(|n| all.iter().any(|s| s.name == **n)).map(|n| (*n).into()).collect();
    let mut out = vec![("Common", common.clone())];
    for (heading, encodings) in [
        ("Scene linear", &["scene-linear"][..]),
        ("Log", &["log"][..]),
        ("Video and display", &["sdr-video", "hdr-video", "edr-video"][..]),
    ] {
        let is = |s: &&protostar_color::SpaceInfo| encodings.contains(&s.encoding.as_str());
        out.push((heading, all.iter().filter(is).map(|s| s.name.clone()).collect()));
    }
    let placed = |n: &str| out.iter().any(|(_, g)| g.iter().any(|x| x == n));
    let rest: Vec<String> = all.iter().map(|s| s.name.clone()).filter(|n| !placed(n)).collect();
    for (_, g) in out.iter_mut().skip(1) {
        g.retain(|n| !common.contains(n));
    }
    out.push(("Other", rest));
    out.retain(|(_, g)| !g.is_empty());
    out
}

/// The names `list` offers for a parameter of `node`, under headings.
fn offered(colour: &Colour, list: NameList, comp: &Comp, node: Id) -> Vec<(&'static str, Vec<String>)> {
    match list {
        NameList::ColourSpaces => groups(colour),
        NameList::Displays => vec![("", colour.displays())],
        NameList::Views => {
            let set = comp.node(node).and_then(|n| n.params.get("display")?.at(0.0)?.as_str().map(str::to_owned));
            let display = set.filter(|d| !d.is_empty()).unwrap_or_else(|| colour.default_display());
            vec![("", colour.views(&display))]
        }
    }
}

/// A parameter's picker: what was picked, empty for automatic.
#[allow(clippy::too_many_arguments)]
pub fn picker(
    ui: &mut Ui,
    key: &str,
    label: &str,
    list: NameList,
    now: &str,
    names: &Names<'_>,
    comp: &Comp,
    node: Id,
    width: f32,
    card: bool,
) -> Option<String> {
    let resolved = if list == NameList::ColourSpaces { names.colour.resolve(now).unwrap_or(now) } else { now };
    let auto = match names.found.get(&node) {
        Some(space) if list == NameList::ColourSpaces => format!("Auto: {space}"),
        _ => "Auto".to_owned(),
    };
    let offered = offered(names.colour, list, comp, node);
    let known = now.is_empty() || offered.iter().any(|(_, g)| g.iter().any(|n| n == resolved));
    let text = if now.is_empty() { RichText::new(&auto) } else { RichText::new(resolved) };
    let text = if known { text } else { text.color(token::WARN) };
    let mut pick = None;
    let mut list = |ui: &mut Ui| {
        if ui.selectable_label(now.is_empty(), &auto).clicked() && !now.is_empty() {
            pick = Some(String::new());
        }
        for (heading, group) in &offered {
            if !heading.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new(*heading).small().color(token::MUTED));
            }
            for n in group {
                if ui.selectable_label(n == resolved, n).clicked() && n != resolved {
                    pick = Some(n.clone());
                }
            }
        }
    };
    let r = if card {
        let of = egui::ComboBox::from_id_salt(key).width(width).truncate().height(420.0).selected_text(text);
        let r = of.show_ui(ui, |ui| {
            ui.reset_style();
            list(ui);
        });
        r.response.accessible_name(label)
    } else {
        controls::select(ui, key, label, text, width.min(controls::SELECT), list)
    };
    if !known {
        r.on_hover_text(format!("The comp's colour config has no {now}."));
    } else if now.is_empty() {
        r.on_hover_text(auto);
    } else {
        r.on_hover_text(resolved);
    }
    pick
}

/// The comp's config and working space, in its settings.
pub fn settings(ui: &mut Ui, s: &Settings, colour: Option<&Arc<Colour>>, asks: &mut Vec<Ask>) {
    let now = &s.colour;
    let mut pick = None;
    ui.horizontal(|ui| {
        let l = theme::label_cell(ui, "Colour config", 104.0);
        l.on_hover_text("The OCIO config: the colour spaces, displays and views there are.");
        let shown = CONFIGS.iter().find(|c| c.0 == now.config).map_or(now.config.as_str(), |c| c.1);
        let w = ui.available_width().min(controls::SELECT);
        controls::select(ui, "comp config", "Colour config", shown, w, |ui| {
            for (config, name, means) in CONFIGS {
                let on = config == now.config;
                if ui.selectable_label(on, name).on_hover_text(means).clicked() && !on {
                    pick = Some(ColourSettings { config: config.into(), ..now.clone() });
                }
            }
        });
    });
    ui.horizontal(|ui| {
        let l = theme::label_cell(ui, "Working space", 104.0);
        l.on_hover_text("The scene-linear space every Read converts to and the nodes work in.");
        let shown = colour.and_then(|c| c.resolve(&now.working)).unwrap_or(&now.working);
        let w = ui.available_width().min(controls::SELECT);
        controls::select(ui, "comp working space", "Working space", shown, w, |ui| {
            for s in colour.map(|c| c.spaces()).unwrap_or_default() {
                if s.encoding == "scene-linear" && ui.selectable_label(s.name == shown, &s.name).clicked() {
                    pick = Some(ColourSettings { working: s.name, ..now.clone() });
                }
            }
        });
    });
    if let Some(c) = pick.filter(|c| c != now) {
        asks.push(Ask::send(json!({"cmd": "comp.set_settings", "colour": c})));
    }
    lut_settings(ui, now, colour, asks);
}

/// The look is a comp setting, so edits use the same undo and save path
/// as a working-space change. A blank input follows the working space.
fn lut_settings(ui: &mut Ui, now: &ColourSettings, colour: Option<&Arc<Colour>>, asks: &mut Vec<Ask>) {
    use protostar_graph::comp::LutInterpolation::{Linear, Tetrahedral};

    let mut next = now.clone();
    ui.horizontal(|ui| {
        theme::label_cell(ui, "Display LUT", 104.0).on_hover_text(
            "The cube produces display RGB. It replaces the Viewer view. Each Write has its own Bake LUT switch.",
        );
        let path = now.display_lut.as_ref().map(|l| l.path.as_str());
        let file = path.and_then(|p| p.rsplit(['/', '\\']).next()).unwrap_or("Choose .cube…");
        let width = (ui.available_width() - if path.is_some() { 64.0 } else { 0.0 }).clamp(36.0, controls::SELECT);
        if ui
            .add_sized([width, 22.0], egui::Button::new(file).truncate())
            .on_hover_text(path.unwrap_or("Load a display-ready .cube file"))
            .clicked()
        {
            asks.push(Ask::BrowseLut);
        }
        if path.is_some()
            && ui
                .small_button("Clear")
                .on_hover_text("Remove the comp LUT. Writes with Bake LUT enabled will need a new LUT.")
                .clicked()
        {
            next.display_lut = None;
        }
    });
    if let Some(lut) = &mut next.display_lut {
        ui.horizontal(|ui| {
            theme::label_cell(ui, "LUT input", 104.0).on_hover_text("The colour space expected by the LUT.");
            let working = format!("Working · {}", now.working);
            let shown = if lut.input.is_empty() { working.clone() } else { lut.input.clone() };
            let w = ui.available_width().min(controls::SELECT);
            controls::select(ui, "lut input", "LUT input", shown, w, |ui| {
                if ui.selectable_label(lut.input.is_empty(), working).clicked() {
                    lut.input.clear();
                }
                if let Some(c) = colour {
                    for space in c.spaces().into_iter().filter(|s| !s.is_data) {
                        if ui.selectable_label(space.name == lut.input, &space.name).clicked() {
                            lut.input = space.name;
                        }
                    }
                }
            });
        });
        ui.horizontal(|ui| {
            theme::label_cell(ui, "Interpolation", 104.0)
                .on_hover_text("Use Linear for 1D cubes. Tetrahedral is for 3D cubes.");
            let shown = if lut.interpolation == Linear { "Linear" } else { "Tetrahedral" };
            let w = ui.available_width().min(controls::SELECT);
            controls::select(ui, "lut interpolation", "LUT interpolation", shown, w, |ui| {
                ui.selectable_value(&mut lut.interpolation, Linear, "Linear");
                ui.selectable_value(&mut lut.interpolation, Tetrahedral, "Tetrahedral");
            });
        });
    }
    if &next != now {
        asks.push(Ask::send(json!({"cmd": "comp.set_settings", "colour": next})));
    }
}
