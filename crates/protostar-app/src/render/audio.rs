// SPDX-License-Identifier: MIT OR Apache-2.0
//! Write's independent, normal-speed sound bed. No probing on the UI thread.
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use egui::{RichText, Ui};
use protostar_graph::{Id, Node};
use protostar_io::movie::{self, Player, Preview, Soundtrack, Track};
use serde_json::json;

use crate::{ask::Ask, props::PropScene, theme::token};

#[derive(Default)]
struct Monitor {
    source: Option<(Soundtrack, [u32; 2])>,
    tracks: Vec<Track>,
    preview: Option<Preview>,
    peaks: Vec<f32>,
    player: Option<Player>,
    error: Option<String>,
    loading: bool,
    start: i64,
}

pub(crate) fn panel(ui: &mut Ui, scene: &PropScene<'_>, id: Id, node: &Node, asks: &mut Vec<Ask>) {
    let comp = scene.comp;
    let fps = comp.settings.fps;
    let origin = comp.settings.frames.first;
    let selected = protostar_nodes::write::soundtrack(comp, node, origin).ok().flatten();
    let key = ui.scope_id().with("monitor");
    let state = ui.data_mut(|d| d.get_temp_mut_or_default::<Arc<Mutex<Monitor>>>(key).clone());
    let mut m = state.lock().unwrap_or_else(PoisonError::into_inner);
    let source = selected.clone().map(|s| (s, fps));
    if m.source != source {
        *m = Monitor { source, ..Default::default() };
    }
    ui.horizontal_wrapped(|ui| {
        ui.menu_button("Use movie sound", |ui| {
            let mut any = false;
            for read in protostar_commands::render::sources(comp, id) {
                let Some(raw) = read.params.get("path").and_then(|p| p.at(0.0)) else { continue };
                let Some(path) = raw.as_str() else { continue };
                if !movie::is_movie(Path::new(&protostar_engine::expand(path, &comp.settings.variables))) {
                    continue;
                }
                any = true;
                if ui.button(&read.name).on_hover_text(path).clicked() {
                    let offset = read.time.map_or(0, |t| t.offset).saturating_add(1).saturating_sub(origin);
                    let values = [
                        ("audio_path", json!(path)),
                        ("audio_trim", json!(0)),
                        ("audio_offset", json!(offset)),
                        ("audio_stream", json!(1)),
                        ("audio_mute", json!(false)),
                    ];
                    let requests = values
                        .into_iter()
                        .map(|(param, value)| json!({"cmd":"param.set","node":id,"param":param,"value":value}))
                        .collect();
                    asks.push(Ask::Together { label: format!("Use sound from {}", read.name), requests, at: None });
                    ui.close();
                }
            }
            if !any {
                ui.label("No movie upstream. Browse for a movie or WAV below.");
            }
        });
        let Some(mut sound) = selected else { return };
        if ui
            .add_enabled(!m.loading, egui::Button::new("Check sound"))
            .on_hover_text("List tracks and draw up to ten seconds from the playhead")
            .clicked()
        {
            let [first, last] = scene.renders.map_or([origin, comp.settings.frames.last], |(_, r)| r);
            let start = (scene.frame.round() as i64).clamp(first, last.max(first));
            m.start = start;
            m.loading = true;
            m.preview = None;
            m.player = None;
            m.error = None;
            let state = Arc::clone(&state);
            let wanted = m.source.clone();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let tracks = movie::tracks(&sound.path);
                sound.offset = sound.offset.saturating_sub(start.saturating_sub(origin));
                let preview = sound.preview(fps, start.abs_diff(last) + 1);
                let mut m = state.lock().unwrap_or_else(PoisonError::into_inner);
                if m.source == wanted {
                    m.loading = false;
                    m.tracks = tracks.unwrap_or_default();
                    match preview {
                        Ok(p) => {
                            m.peaks = p.peaks();
                            m.preview = Some(p);
                        }
                        Err(e) => m.error = Some(e.message),
                    }
                }
                ctx.request_repaint();
            });
        }
        if m.loading {
            ui.spinner();
        }
        if m.player.as_mut().is_some_and(Player::finished) {
            m.player = None;
        }
        if m.player.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(150));
            if ui.button("Stop").clicked() {
                m.player = None;
            }
        } else if let Some(p) = &m.preview
            && ui.button("Listen").clicked()
        {
            match p.play() {
                Ok(player) => m.player = Some(player),
                Err(_) => m.error = Some("Listening requires ffplay beside ffmpeg.".to_owned()),
            }
        }
    });
    ui.label(
        RichText::new("Sound runs at 1×. Recheck sync after moving or retiming a source.").small().color(token::MUTED),
    );
    if let Some((s, _)) = &m.source {
        ui.horizontal_wrapped(|ui| {
            for (i, t) in m.tracks.iter().enumerate() {
                let n = i + 1;
                let label = format!("#{n} {} · {} · {} ch · {} Hz", t.language, t.codec, t.channels, t.rate);
                if ui.selectable_label(n == s.stream as usize, label).clicked() {
                    asks.push(Ask::send(json!({"cmd":"param.set","node":id,"param":"audio_stream","value":n})));
                }
            }
        });
        if let Some(t) = m.tracks.first()
            && (t.variable
                || t.picture_rate
                    .is_some_and(|[n, d]| u64::from(n) * u64::from(fps[1]) != u64::from(fps[0]) * u64::from(d)))
        {
            ui.colored_label(
                token::WARN,
                "Variable or different source rate. Check picture conform and sync before delivery.",
            );
        }
    }
    if m.preview.is_some() {
        let peaks = &m.peaks;
        ui.small(format!("From frame {} · {:.2} s", m.start, peaks.len() as f32 / 50.0));
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 3.0, token::SURFACE_2);
        for (i, a) in peaks.iter().enumerate() {
            let x = rect.left() + (i as f32 + 0.5) * rect.width() / peaks.len() as f32;
            let y = rect.center().y;
            let h = (a.sqrt() * 14.0).max(0.5);
            let width = (rect.width() / peaks.len() as f32).max(1.0);
            ui.painter().vline(x, y - h..=y + h, (width, token::ACCENT));
        }
    }
    if let Some(e) = &m.error {
        ui.colored_label(token::WARN, e);
    }
}
