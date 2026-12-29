// SPDX-License-Identifier: MIT OR Apache-2.0
//! A one-shot, full-resolution measurement of the image in the Viewer.
//! Only accepting a fit changes the comp. Swatches live with the Viewer.
use crate::{ask::Ask, images::With, overlay::View, theme::token};
use egui::{Color32, ColorImage, Context, RichText, Stroke, Ui, vec2};
use protostar_engine::{Proxy, Rect, Request, Worker};
use protostar_graph::{Comp, Id, Node, ParamValue, Plain};
use protostar_nodes::grain::matching::{Profile, measure};
use serde_json::json;
use std::{sync::Arc, time::Duration};

struct Fit {
    profile: Profile,
    swatch: egui::TextureHandle,
    source: String,
}

struct Samples {
    profile: Profile,
    preview: ColorImage,
}

#[derive(Default)]
enum Mode {
    #[default]
    Off,
    Picking,
    Running {
        number: u64,
        rev: u64,
        frame: f64,
        source: String,
    },
    Review(Fit),
    Problem(String),
}

#[derive(Default)]
pub(crate) struct Sampler {
    target: Option<Id>,
    mode: Mode,
    worker: Option<Worker<Result<Samples, String>>>,
}

impl std::fmt::Debug for Sampler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sampler").field("target", &self.target).finish_non_exhaustive()
    }
}

fn analyse(with: &With, request: &Request<'_>, area: Rect, layer: &str) -> Result<Samples, String> {
    let image = with.engine.render(request).map_err(|e| e.to_string())?;
    if area.intersect(&image.info.data_window) != area {
        return Err("Place the whole square inside the plate. Shift picks a smaller area.".into());
    }
    let channels = image.info.layer(layer).ok_or("Choose an RGB layer.")?;
    let [Some(r), Some(g), Some(b)] = ["r", "g", "b"].map(|c| channels.slot(c)) else {
        return Err("Choose a layer with red, green and blue channels.".into());
    };
    let alpha = channels.slot("a");
    let mut pixels = image.pixels(layer, area);
    for p in &mut pixels {
        *p = [p[r], p[g], p[b], alpha.map_or(1., |a| p[a])];
    }
    let side = area.width() as usize;
    let fit = measure(&pixels, side)?;
    let candidate = fit.profile.preview(side);
    let gain = (0.15 / fit.profile.rms.into_iter().fold(0., f64::max)) as f32;
    // One neutral mapping and one gain on both halves, with no display LUT.
    let mut preview = Vec::with_capacity(2 * side * side);
    for y in 0..side {
        for patch in [&fit.residual, &candidate] {
            for p in &patch[y * side..(y + 1) * side] {
                let [r, g, b] = p.map(|v| ((0.5 + gain * v) * 255.).round() as u8);
                preview.push(Color32::from_rgb(r, g, b));
            }
        }
    }
    Ok(Samples { profile: fit.profile, preview: ColorImage::new([2 * side, side], preview) })
}

/// Only settings that define the fitted texture. Leave the artist's seed,
/// minimum, alpha behaviour, mix, layer and mask alone.
fn settings(p: &Profile) -> [(&'static str, Plain); 6] {
    [
        ("amount", Plain::Float(1.)),
        ("size", Plain::floats(p.size)),
        ("irregularity", Plain::floats([0.6; 3])),
        ("intensity", Plain::floats([0.; 3])),
        ("black", Plain::floats(p.black)),
        ("shared_grain", Plain::Float(p.shared)),
    ]
}

impl Sampler {
    pub fn arm(&mut self, target: Option<Id>) {
        if let Some(worker) = &self.worker {
            worker.discard();
        }
        self.target = target;
        self.mode = if target.is_some() { Mode::Picking } else { Mode::Off };
    }

    pub fn picking(&self) -> bool {
        matches!(self.mode, Mode::Picking)
    }

    pub fn update(&mut self, ctx: &Context, inspected: Option<Id>, rev: u64, frame: f64, playing: bool) {
        if self.target.is_none() {
            return;
        }
        let active = matches!(self.mode, Mode::Picking | Mode::Running { .. });
        if self.target != inspected || (active && (playing || ctx.input(|i| i.key_pressed(egui::Key::Escape)))) {
            self.arm(None);
            return;
        }
        let Mode::Running { number, rev: at, frame: when, source } = &self.mode else {
            return;
        };
        if rev != *at || frame != *when {
            self.arm(None);
            return;
        }
        let Some(worker) = &self.worker else {
            return;
        };
        // Test busy before taking so a job that finishes between those
        // calls is picked up by the next requested repaint.
        let busy = worker.busy();
        if let Some((_, result)) = worker.take().filter(|(n, _)| n == number) {
            self.mode = match result {
                Ok(s) => Mode::Review(Fit {
                    profile: s.profile,
                    source: source.clone(),
                    swatch: ctx.load_texture("Grain comparison", s.preview, egui::TextureOptions::NEAREST),
                }),
                Err(e) => Mode::Problem(e),
            };
        } else if busy {
            ctx.request_repaint_after(Duration::from_millis(35));
        } else {
            self.mode = Mode::Problem("Measurement interrupted. Choose another patch.".into());
        }
    }

    /// Draw the actual footprint before the click, in full-resolution pixels.
    pub fn point(&mut self, ui: &Ui, view: &View, response: &egui::Response, problem: Option<&str>) -> Option<Rect> {
        if response.secondary_clicked() {
            self.arm(None);
            return None;
        }
        let painter = ui.painter_at(view.rect);
        let text = problem.unwrap_or("Click a flat area  ·  Shift for 64 px  ·  Esc cancels");
        let size = if view.rect.width() < 350. { 11. } else { 13. };
        let hint = painter.layout(
            text.into(),
            egui::FontId::proportional(size),
            token::TEXT,
            (view.rect.width() - 36.).max(60.),
        );
        let at = view.rect.center_top() + vec2(-hint.size().x / 2., 12.);
        painter.rect_filled(
            egui::Rect::from_min_size(at, hint.size()).expand2(vec2(8., 4.)),
            4.,
            Color32::from_black_alpha(215),
        );
        painter.galley(at, hint, token::TEXT);
        if problem.is_some() {
            return None;
        }
        let pointer = response.hover_pos()?;
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        let [x, y] = view.to_image(pointer).map(|v| v.floor() as i32);
        let half = if ui.input(|i| i.modifiers.shift) { 32 } else { 64 };
        let area = Rect::new(x - half, y - half, x + half, y + half);
        let outline = egui::Rect::from_min_max(
            view.to_screen([f64::from(area.x0), f64::from(area.y0)]),
            view.to_screen([f64::from(area.x1), f64::from(area.y1)]),
        );
        for (width, colour) in [(3., Color32::from_black_alpha(190)), (1.5, token::STAGED)] {
            painter.rect_stroke(outline, 0., Stroke::new(width, colour), egui::StrokeKind::Middle);
        }
        response.clicked().then_some(area)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn start(
        &mut self,
        ctx: &Context,
        with: With,
        comp: Arc<Comp>,
        rev: u64,
        frame: f64,
        (node, output): (Id, String),
        layer: String,
        area: Rect,
    ) {
        let source = format!("{}  ·  f{frame}  ·  {} px", comp.label(node), area.width());
        let worker = self.worker.get_or_insert_with(|| {
            let repaint = ctx.clone();
            Worker::new(Duration::ZERO, move || repaint.request_repaint())
        });
        let number = worker.submit(move |stop| {
            let req = Request {
                comp: &comp,
                registry: &with.registry,
                colour: &with.colour,
                node,
                output: &output,
                frame,
                region: Some(area),
                layers: Some(&[layer.as_str()]),
                stop: Some(stop),
                proxy: Proxy::Full,
            };
            analyse(&with, &req, area, &layer)
        });
        self.mode = Mode::Running { number, rev, frame, source };
        ctx.request_repaint();
    }

    pub fn panel(&self, ui: &mut Ui, id: Id, node: &Node, asks: &mut Vec<Ask>) {
        let state = if self.target == Some(id) { &self.mode } else { &Mode::Off };
        let active = matches!(state, Mode::Picking | Mode::Running { .. });
        ui.horizontal_wrapped(|ui| {
            ui.strong("Match grain");
            if active {
                if matches!(state, Mode::Running { .. }) {
                    ui.spinner();
                    ui.label("Measuring…");
                }
                if ui.button("Cancel sample").clicked() {
                    asks.push(Ask::PickGrain(None));
                }
            } else {
                let tip = "Pick a flat area in the current Viewer. Measures full-resolution RGB before display.";
                if ui.button("Sample Viewer").on_hover_text(tip).clicked() {
                    asks.push(Ask::PickGrain(Some(id)));
                }
                if !matches!(state, Mode::Off)
                    && ui
                        .small_button("Clear sample")
                        .on_hover_text("Dismiss the comparison. Leave Grain settings unchanged.")
                        .clicked()
                {
                    asks.push(Ask::PickGrain(None));
                }
            }
        });
        match state {
            Mode::Picking => {
                ui.colored_label(token::STAGED, "Click a flat, opaque part of the plate. Shift uses a smaller square.");
            }
            Mode::Off => {
                ui.weak("Show the plate or composite, then sample beside the repair.");
            }
            Mode::Problem(msg) => {
                ui.colored_label(token::WARN, msg);
            }
            Mode::Running { source, .. } => {
                ui.weak(source);
            }
            Mode::Review(fit) => fit.show(ui, id, node, asks),
        }
        ui.separator();
    }
}

impl Fit {
    fn show(&self, ui: &mut Ui, id: Id, node: &Node, asks: &mut Vec<Ask>) {
        let p = &self.profile;
        let [r, g, b] = p.size;
        let changes = settings(p);
        let protected =
            changes.iter().any(|(key, _)| node.params.get(*key).is_some_and(|v| !matches!(v, ParamValue::Const(_))));
        let same = changes.iter().all(|(key, v)| node.params.get(*key) == Some(&ParamValue::Const(v.clone())));
        let w = ((ui.available_width() - 8.) * 0.5).clamp(52., 154.);
        let h = (w * 0.42).min(58.);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.;
            for (i, title) in ["Plate", "Proposed"].iter().enumerate() {
                ui.vertical(|ui| {
                    ui.set_width(w);
                    ui.label(RichText::new(*title).small().color(token::MUTED));
                    let (rect, response) = ui.allocate_exact_size(vec2(w, h), egui::Sense::hover());
                    let center = egui::pos2(0.25 + i as f32 * 0.5, 0.5);
                    let uv = egui::Rect::from_center_size(center, vec2(0.5, h / w));
                    ui.painter().image(self.swatch.id(), rect, uv, Color32::WHITE);
                    response.on_hover_text(
                        "Grain only, boosted equally for inspection. The proposal uses an independent seed.",
                    );
                });
            }
        });
        ui.label(RichText::new(format!("{}  ·  detail boosted", self.source)).small().color(token::MUTED));
        ui.label(format!("RGB  {r:.1} / {g:.1} / {b:.1} px    ·    {:.0}% shared", p.shared * 100.))
            .on_hover_text(format!("Linear RMS  {:.5}   {:.5}   {:.5}", p.rms[0], p.rms[1], p.rms[2]));
        if p.approximate {
            ui.colored_label(token::WARN, "Approximate fit. Check for fine detail in the sample.");
        }
        if protected {
            ui.colored_label(token::WARN, "A key or expression controls this match. Use a fresh Grain to preserve it.");
        } else if same {
            ui.colored_label(token::STAGED, "Match applied · Adjust Amount to taste.");
        } else {
            let tip = "Set Amount to 1 and replace Size, Shared grain, Irregularity, Intensity and Black together. Seed, mask, mix and alpha controls stay as set.";
            ui.horizontal_wrapped(|ui| {
                let apply = egui::Button::new(RichText::new("Apply match").color(token::BG)).fill(token::ACCENT);
                if ui.add(apply).on_hover_text(tip).clicked() {
                    let requests = changes
                        .into_iter()
                        .map(|(key, value)| json!({"cmd":"param.set", "node":id, "param":key, "value":value}))
                        .collect();
                    asks.push(Ask::Together { label: "Match grain".into(), requests, at: None });
                }
                ui.weak("Constant strength · One Undo");
            });
        }
    }
}
