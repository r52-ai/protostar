// SPDX-License-Identifier: MIT OR Apache-2.0
//! The Write inspector. Only tab and search state are local to the pane.
//! Presets, manual edits, the file picker and undo all read the same node.

use egui::{Align2, Color32, FontId, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use protostar_graph::{Comp, Id, Node, ParamValue, Plain};
use protostar_nodes::write::{self, FileType};

use super::{PANEL, PropScene, Row, TWO_COLUMNS, row, search_field};
use crate::ask::Ask;
use crate::controls;
use crate::fields::Fields;
use crate::render::{self, MoviePreset};
use crate::theme::{self, token};

/// Keep invalid settings reachable for correction. The raw YouTube flag
/// still participates in Reset, but the strip is its only editor.
pub(super) fn prepare(comp: &Comp, node: &Node, rows: &mut Vec<Row>) {
    if let Some(path) = rows.iter_mut().find(|r| r.param == "path") {
        path.spec.label = Some("Output file".into());
    }
    if let Some(enc) = render::inspector_encoding(comp, node) {
        let preset = write::youtube(node, enc);
        let bake = write::bakes_lut(node);
        rows.retain(|r| {
            match r.param.as_str() {
                "bake_lut" => return bake || (!preset && enc.file_type != FileType::Exr),
                "view" if bake => return false,
                "colour_space" if bake && matches!(&r.stored, ParamValue::Const(Plain::Str(s)) if s.is_empty()) => {
                    return false;
                }
                _ => {}
            }
            render::relevant(enc, &r.param)
                && !(preset && matches!(r.param.as_str(), "quality" | "colour_space" | "display" | "view"))
        });
    } else {
        rows.retain(|r| !r.param.starts_with("audio_") && r.param != "youtube");
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Video,
    Colour,
    Audio,
}

fn tab(r: &Row) -> Tab {
    match r.param.as_str() {
        "colour_space" | "display" | "view" | "bake_lut" => Tab::Colour,
        _ if r.spec.section.as_deref() == Some("Audio") => Tab::Audio,
        _ => Tab::Video,
    }
}

#[derive(Clone, Default)]
struct State {
    tab: Tab,
    search: Option<String>,
}

impl State {
    fn toolbar(&mut self, ui: &mut Ui, movie: bool) {
        let mut focus = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            for (tab, label) in
                [(Tab::Video, if movie { "Video" } else { "Image" }), (Tab::Colour, "Colour"), (Tab::Audio, "Audio")]
            {
                if tab == Tab::Audio && !movie {
                    continue;
                }
                let response = ui.selectable_label(self.tab == tab && self.search.is_none(), label);
                let response =
                    if tab == Tab::Colour { response.accessible_name("Write colour settings") } else { response };
                if response.clicked() {
                    self.tab = tab;
                    self.search = None;
                }
            }
            let room = ui.available_size_before_wrap().x;
            if room > 108. {
                ui.add_space(room - 108.);
            }
            let (rect, response) = ui.allocate_exact_size(vec2(106., 24.), Sense::click());
            let open = self.search.is_some();
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, "Find setting"));
            let hot = response.hovered() || response.has_focus();
            if open || hot {
                ui.painter().rect_filled(rect, 4., if open { token::PICKED } else { token::SURFACE_2 });
            }
            let ink = if open || hot { token::TEXT } else { token::TEXT.lerp_to_gamma(token::MUTED, 0.4) };
            let c = rect.left_center() + vec2(12., -1.);
            let pen = Stroke::new(1.3, ink);
            ui.painter().circle_stroke(c, 4., pen);
            ui.painter().line_segment([c + vec2(3., 3.), c + vec2(7., 7.)], pen);
            ui.painter().text(
                rect.left_center() + vec2(25., 0.),
                Align2::LEFT_CENTER,
                "Find setting",
                theme::body(),
                ink,
            );
            if response.on_hover_text("Search export presets and available settings across all tabs.").clicked() {
                focus = self.search.is_none();
                self.search = focus.then(String::new);
            }
        });
        if let Some(query) = &mut self.search {
            let close = ui
                .horizontal(|ui| {
                    let response = search_field(
                        ui,
                        query,
                        ui.available_width() - 65.,
                        "Preset or setting",
                        "Search presets and settings",
                    );
                    if focus {
                        response.request_focus();
                    }
                    ui.button("Close").clicked()
                        || (response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)))
                })
                .inner;
            if close {
                self.search = None;
            }
        }
    }
}

pub(super) fn panel(
    ui: &mut Ui,
    scene: &PropScene<'_>,
    id: Id,
    node: &Node,
    rows: &[Row],
    fields: &mut Fields,
    asks: &mut Vec<Ask>,
) {
    let key = ui.scope_id().with(("write", id));
    let mut state = ui.data(|d| d.get_temp::<State>(key).unwrap_or_default());
    let movie = rows.iter().any(|r| tab(r) == Tab::Audio);
    if !movie && state.tab == Tab::Audio {
        state.tab = Tab::Video;
    }
    let selected = MoviePreset::selected(scene.comp, node);
    let busy = scene.renders.is_some_and(|(jobs, _)| jobs.busy(id));
    let size = scene.images.and_then(|im| im.size(id));
    let mut choice = None;
    let explain = |r: &egui::Response, preset, active| {
        if r.enabled() && (r.hovered() || r.has_focus()) && !r.clicked() {
            egui::Tooltip::for_widget(r).width(305.).show(|ui| {
                preview(ui, node, preset, active, &render::sdr_rate(size, scene.comp.settings.fps));
            });
        }
    };
    // Keep the range, export checks and Render together below the scrollable
    // settings. Very short docks scroll the entire form as a single unit.
    let footer = |ui: &mut Ui, state: &mut State, asks: &mut Vec<Ask>| {
        if let Some((renders, range)) = scene.renders {
            ui.separator();
            if render::buttons(ui, scene.comp, id, renders, size, range, scene.frame, asks) {
                state.tab = Tab::Audio;
                state.search = None;
            }
        }
    };
    let pinned = ui.available_height() >= 210. && scene.renders.is_some();
    if pinned {
        egui::Panel::bottom(("write footer", id))
            .frame(egui::Frame::NONE)
            .show_separator_line(false)
            .show(ui, |ui| footer(ui, &mut state, asks));
    }
    ui.separator();
    egui::ScrollArea::vertical().id_salt(("write controls", id)).auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 3.;
        ui.scope(|ui| {
            ui.spacing_mut().interact_size.y = 16.;
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Export preset").family(theme::semibold()));
                if selected.is_none() {
                    let label =
                        if render::target(scene.comp, node).is_none() { "Choose a preset or file" } else { "Custom" };
                    ui.label(RichText::new(label).small().color(token::MUTED));
                }
            });
        });
        ui.add_enabled_ui(!busy, |ui| {
            let width = ui.available_width();
            let across = width >= 510.;
            let w = if across { (width - 2. * ui.spacing().item_spacing.x) / 3. } else { width };
            let mut strip = |ui: &mut Ui| {
                for preset in MoviePreset::ALL {
                    let active = selected == Some(preset);
                    let r = card(ui, preset, active, w, !across);
                    if r.clicked() && !active {
                        choice = Some(preset);
                    }
                    explain(&r, preset, active);
                }
            };
            if across {
                ui.horizontal(strip);
            } else {
                strip(ui);
            }
        });
        if let Some(path) = rows.iter().find(|r| r.param == "path") {
            row(ui, PANEL, scene, path, fields, asks);
        }
        ui.separator();
        state.toolbar(ui, movie);
        let query = state.search.as_deref().unwrap_or_default().trim().to_lowercase();
        let mut found = false;
        if !query.is_empty() {
            for preset in MoviePreset::ALL {
                let label = format!("Preset · {}", preset.label());
                let terms = format!("{label} {}", preset.detail()).to_lowercase();
                if !terms.contains(&query) {
                    continue;
                }
                found = true;
                let active = Some(preset) == selected;
                let button = egui::Button::new(label)
                    .selected(active)
                    .stroke(Stroke::new(1., if active { token::ACCENT } else { token::RAIL }))
                    .min_size(vec2(ui.available_width().min(380.), 28.));
                let r = ui.add_enabled(!busy, button);
                explain(&r, preset, active);
                if r.clicked() {
                    if !active {
                        choice = Some(preset);
                    }
                    state.search = None;
                    state.tab = Tab::Video;
                }
            }
        }
        if query.is_empty() && state.tab == Tab::Audio {
            render::audio::panel(ui, scene, id, node, asks);
        }
        let shown: Vec<_> = rows
            .iter()
            .filter(|r| {
                if matches!(r.param.as_str(), "path" | "youtube") {
                    return false;
                }
                if query.is_empty() {
                    return tab(r) == state.tab;
                }
                r.matches(scene, &query) || r.spec.section.as_ref().is_some_and(|s| s.to_lowercase().contains(&query))
            })
            .collect();
        if query.is_empty() && state.tab == Tab::Colour && shown.is_empty() {
            ui.label("YouTube SDR uses the default Rec.709 view. Choose Review & Share for custom colour or Bake LUT.");
        }
        if !query.is_empty() && !found && shown.is_empty() {
            let message = if rows.iter().any(|r| r.param == "path" && r.matches(scene, &query)) {
                "Edit Output file above the tabs."
            } else {
                "No matching preset or available setting."
            };
            ui.label(RichText::new(message).color(token::MUTED));
        }
        let draw = |ui: &mut Ui, group: &[&Row], fields: &mut Fields, asks: &mut Vec<Ask>| {
            ui.spacing_mut().item_spacing.y = 0.;
            for r in group {
                row(ui, PANEL, scene, r, fields, asks);
            }
        };
        if ui.available_width() >= TWO_COLUMNS && shown.len() >= 3 {
            let (left, right) = shown.split_at(shown.len().div_ceil(2));
            ui.columns(2, |c| {
                draw(&mut c[0], left, fields, asks);
                draw(&mut c[1], right, fields, asks);
            });
        } else {
            ui.scope(|ui| draw(ui, &shown, fields, asks));
        }
        if !pinned {
            footer(ui, &mut state, asks);
        }
    });
    if let Some(preset) = choice {
        state.search = None;
        state.tab = Tab::Video;
        asks.push(if preset == MoviePreset::YouTube && write::bakes_lut(node) {
            Ask::ConfirmYouTube(id)
        } else {
            preset.apply(node, id)
        });
    }
    ui.data_mut(|d| d.insert_temp(key, state));
}

fn preview(ui: &mut Ui, node: &Node, preset: MoviePreset, active: bool, rate: &str) {
    ui.strong(format!("{} · {}", preset.label(), if active { "Selected" } else { "Preview" }));
    if let Some(path) = node.params.get("path").and_then(|v| v.at(0.))
        && let Some(path) = path.as_str().filter(|p| !p.trim().is_empty())
    {
        let before = path.rsplit(['/', '\\']).next().unwrap_or(path);
        let after = preset.destination(before);
        if !active && before != after {
            ui.label(format!("{before} → {after}"));
        } else {
            ui.label(before);
        }
    }
    match preset {
        MoviePreset::Review => {
            ui.label("H.264 MP4 for playback and sharing. Uses your saved colour and quality settings.");
        }
        MoviePreset::Master => {
            ui.label("ProRes 422 HQ MOV for editing. Uses your saved colour settings. Requires a ProRes player.");
        }
        MoviePreset::YouTube => {
            ui.label(format!("H.264 High MP4 · {rate}"));
            ui.label("Uses the default Rec.709 view. Saves locally for upload.");
            if write::bakes_lut(node) {
                ui.colored_label(token::WARN, "Requires turning off Bake LUT. You’ll be asked first.");
            }
        }
    }
    ui.small("Audio settings unchanged · No alpha");
}

fn card(ui: &mut Ui, preset: MoviePreset, active: bool, w: f32, stacked: bool) -> egui::Response {
    let one_line = stacked && w >= 306.;
    let (rect, r) = ui.allocate_exact_size(vec2(w, if one_line { 30. } else { 48. }), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, r.enabled(), active, preset.label()));
    let hovered = r.hovered() || r.has_focus();
    let ink = if active {
        token::ACCENT
    } else if hovered {
        token::TEXT
    } else {
        token::MUTED
    };
    let fill = if active { token::SURFACE_1.lerp_to_gamma(token::ACCENT, 0.12) } else { token::SURFACE_2 };
    let edge = if r.has_focus() {
        token::STAGED
    } else if active || hovered {
        ink
    } else {
        token::RAIL
    };
    let p = ui.painter();
    p.rect(rect, 5., fill, Stroke::new(if r.has_focus() { 2. } else { 1. }, edge), StrokeKind::Inside);
    let mut start = rect.left_center() + vec2(10., 0.);
    if (one_line && w >= 328.) || (!one_line && w >= 188.) {
        icon(p, Rect::from_center_size(start + vec2(8., 0.), vec2(16., 16.)), preset, ink);
        start.x += 25.;
    }
    let end = rect.right() - if active { 27. } else { 9. };
    let title = controls::elide(p, preset.label(), theme::bold(12.5), token::TEXT, end - start.x);
    let y = if one_line { start.y } else { start.y - 8. };
    let size = title.size();
    p.galley(pos2(start.x, y - size.y / 2.), title, token::TEXT);
    let at = if one_line { pos2(end, start.y) } else { start + vec2(0., 9.) };
    let width = end - start.x - if one_line { size.x + 6. } else { 0. };
    let detail = controls::elide(
        p,
        preset.detail(),
        FontId::proportional(11.5),
        token::TEXT.lerp_to_gamma(token::MUTED, 0.7),
        width,
    );
    let align = if one_line { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
    p.galley(align.anchor_size(at, detail.size()).min, detail, token::MUTED);
    if active {
        let c = rect.right_center() - vec2(15., 0.);
        p.line(vec![c + vec2(-5., 0.), c + vec2(-1., 4.), c + vec2(6., -4.)], Stroke::new(1.7, ink));
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn icon(p: &egui::Painter, r: Rect, preset: MoviePreset, ink: Color32) {
    let stroke = Stroke::new(1.35, ink);
    let c = r.center();
    match preset {
        MoviePreset::Review => crate::icons::pane(p, r, crate::layout::Pane::Viewer, ink),
        MoviePreset::Master => {
            p.rect_stroke(r.shrink(0.6), 2., stroke, StrokeKind::Inside);
            for x in [-4., 4.] {
                p.line_segment([c + vec2(x, -7.), c + vec2(x, 7.)], stroke);
                for y in [-3., 1., 4.] {
                    p.line_segment([c + vec2(x, y), c + vec2(x * 1.75, y)], stroke);
                }
            }
        }
        MoviePreset::YouTube => {
            p.rect_stroke(r.shrink2(vec2(0., 2.)), 3., stroke, StrokeKind::Inside);
            p.add(egui::Shape::convex_polygon(
                vec![c + vec2(-1.5, -2.5), c + vec2(3., 0.), c + vec2(-1.5, 2.5)],
                ink,
                Stroke::NONE,
            ));
        }
    }
}
