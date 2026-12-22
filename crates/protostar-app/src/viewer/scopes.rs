// SPDX-License-Identifier: MIT OR Apache-2.0
//! Viewer scopes use a bounded grid sampled from the same frame as the
//! picture. One asynchronous read can be outstanding. Never stall playback.
use super::Frame;
use crate::{controls, theme::token};
use egui::{Align2, Color32, Context, FontId, Rect, RichText, Stroke, TextureHandle, Ui, pos2, vec2};
use protostar_gpu::{GpuExecutor, Look, ScopeGrid, ScopeRead, ScopeSampler, Viewport};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

pub(super) const REC709: [f32; 3] = [0.2126, 0.7152, 0.0722];
const COLOURS: [Color32; 3] =
    [Color32::from_rgb(255, 109, 103), Color32::from_rgb(100, 224, 154), Color32::from_rgb(103, 166, 255)];
const LABELS: [&str; 5] = ["All scopes", "Waveform", "RGB parade", "Histogram", "Vectorscope"];
const N: usize = 192;
const RATE: Duration = Duration::from_millis(100);

#[derive(Clone, PartialEq)]
pub(super) struct Signal {
    pub viewport: Viewport,
    pub display: Option<(u64, Look)>,
    pub layer: String,
    pub space: String,
    pub weights: [f32; 3],
    pub lut: bool,
    pub side_a: bool,
    pub generation: u64,
    pub source: super::Side,
}
struct Stamp {
    frame: Weak<Frame>,
    at: f64,
    signal: Signal,
}
impl Stamp {
    fn same(&self, f: &Arc<Frame>, s: &Signal) -> bool {
        self.frame.ptr_eq(&Arc::downgrade(f)) && self.signal == *s
    }
}

#[derive(Default)]
pub(super) struct Panel {
    pub open: bool,
    pub display: bool,
    hdr: bool,
    mode: usize,
    sampler: Option<ScopeSampler>,
    pending: Option<(Stamp, ScopeRead)>,
    latest: Option<(Stamp, ScopeGrid)>,
    last: Option<Instant>,
    problem: Option<String>,
    plots: Option<Plots>,
    stale: bool,
}

impl Panel {
    pub fn clear(&mut self) {
        self.pending = None;
        self.latest = None;
        self.plots = None;
        self.last = None;
        self.problem = None;
    }

    pub fn update(
        &mut self,
        ctx: &Context,
        exec: &GpuExecutor,
        frame: &Arc<Frame>,
        signal: Signal,
        start: impl FnOnce(&ScopeSampler) -> protostar_engine::Result<ScopeRead>,
    ) {
        if let Some((stamp, read)) = self.pending.take() {
            match read.poll(exec) {
                Ok(None) => {
                    self.pending = Some((stamp, read));
                    ctx.request_repaint_after(Duration::from_millis(8));
                    return;
                }
                Ok(Some(grid)) if stamp.signal == signal => {
                    self.latest = Some((stamp, grid));
                    self.plots = None;
                    self.problem = None;
                }
                Ok(Some(_)) => {}
                Err(e) => self.problem = Some(e.to_string()),
            }
        }
        if self.latest.as_ref().is_some_and(|(s, _)| s.signal != signal) {
            self.latest = None;
            self.plots = None;
        }
        self.stale = !self.latest.as_ref().is_some_and(|(s, _)| s.same(frame, &signal));
        if !self.stale {
            return;
        }
        if let Some(delay) = self.last.and_then(|t| RATE.checked_sub(t.elapsed())) {
            ctx.request_repaint_after(delay);
            return;
        }
        self.last = Some(Instant::now());
        let result = if let Some(s) = self.sampler.as_ref() {
            start(s)
        } else {
            ScopeSampler::new(exec).and_then(|s| {
                let result = start(&s);
                self.sampler = Some(s);
                result
            })
        };
        match result {
            Ok(read) => {
                self.pending = Some((Stamp { frame: Arc::downgrade(frame), at: frame.key.frame, signal }, read));
                ctx.request_repaint_after(Duration::from_millis(8));
            }
            Err(e) => {
                self.problem = Some(e.to_string());
                self.plots = None;
                self.latest = None;
            }
        }
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        let before = self.display;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            ui.selectable_value(&mut self.display, false, "Working")
                .on_hover_text("Original layer RGB, before exposure, display transform and gamma.");
            ui.selectable_value(&mut self.display, true, "Display").on_hover_text(
                "Viewer RGB after channel selection, exposure, view or LUT, gamma and display clipping.",
            );
            controls::select(ui, "scope mode", "Scope layout", LABELS[self.mode], 116., |ui| {
                for (i, name) in LABELS.iter().enumerate() {
                    ui.selectable_value(&mut self.mode, i, *name);
                }
            });
            if !self.display
                && ui
                    .toggle_value(&mut self.hdr, "HDR")
                    .on_hover_text("Expand the signal range from 0–1 to −1 through 4.")
                    .changed()
            {
                self.plots = None;
            }
        });
        if before != self.display {
            self.clear();
        }
        if let Some(error) = &self.problem {
            ui.colored_label(token::WARN, error);
            return;
        }
        let Some((stamp, grid)) = &self.latest else {
            ui.label(
                RichText::new(if self.pending.is_some() { "Sampling…" } else { "View an image to see its scopes." })
                    .color(token::MUTED),
            );
            return;
        };
        let sig = &stamp.signal;
        let range = if self.hdr && !self.display { [-1., 4.] } else { [0., 1.] };
        let plots = self.plots.get_or_insert_with(|| Plots::new(ui.ctx(), grid, sig.weights, range, self.display));
        let s = if self.display { if sig.lut { "Display LUT" } else { "Viewer" } } else { sig.space.as_str() };
        let side = if sig.side_a { "A · " } else { "" };
        let dots = if self.stale { " · updating" } else { "" };
        let text = format!("{side}{s} · {} · f{}{}", sig.layer, stamp.at, dots);
        ui.add(egui::Label::new(RichText::new(text).small().color(token::MUTED)).truncate()).on_hover_text(format!(
            "{} samples of visible picture pixels. In a wipe, scopes measure side A. Isolated peaks may be missed.",
            grid.rgb.len()
        ));
        let mut area = ui.available_rect_before_wrap();
        area.max.y -= 23.;
        if area.width() < 100. || area.height() < 56. {
            ui.label("Enlarge Viewer to see scopes.");
            return;
        }
        let paint = ui.painter_at(area);
        if self.mode == 0 && (area.height() < 116. || area.width() < 150.) {
            ui.label("Choose one scope or enlarge Viewer.");
            return;
        }
        if self.mode == 0 {
            let gap = 3.;
            for k in 0..4 {
                let size = area.size() * 0.5;
                let min = area.min + vec2((k % 2) as f32 * size.x, (k / 2) as f32 * size.y);
                plots.graph(&paint, Rect::from_min_size(min, size).shrink(gap), k + 1);
            }
        } else {
            plots.graph(&paint, area.shrink(3.), self.mode);
        }
        let line = if self.display {
            format!("At 0   {:.1}%     At 1   {:.1}%", plots.low, plots.high)
        } else {
            format!("Below 0   {:.1}%     Above 1   {:.1}%", plots.low, plots.high)
        };
        let invalid = if plots.invalid == 0 { String::new() } else { format!("    Invalid {}", plots.invalid) };
        let readout = ui.put(
            Rect::from_min_size(area.left_bottom(), vec2(area.width(), 22.)),
            egui::Label::new(RichText::new(format!("{line}{invalid}")).small().color(if plots.invalid > 0 {
                token::WARN
            } else {
                token::MUTED
            }))
            .truncate(),
        );
        readout.on_hover_text("Share of sampled pixels with any RGB channel at the stated limit. Display endpoints may be intentional black or white. Working values above 1 can be valid HDR.");
    }
}

fn luma(c: [f32; 3], w: [f32; 3]) -> f32 {
    c[0] * w[0] + c[1] * w[1] + c[2] * w[2]
}
fn chroma(rgb: [f32; 3], w: [f32; 3]) -> [f32; 2] {
    let y = luma(rgb, w);
    [(rgb[2] - y) / (2. * (1. - w[2])), (rgb[0] - y) / (2. * (1. - w[0]))]
}
fn bin(y: f32, range: [f32; 2]) -> usize {
    (((y - range[0]) / (range[1] - range[0])).clamp(0., 1.) * (N - 1) as f32).round() as usize
}

struct Bins {
    waveform: Vec<u32>,
    parade: Vec<u32>,
    hist: [[u32; N]; 3],
    vectors: Vec<u32>,
    low: usize,
    high: usize,
    invalid: usize,
}
impl Bins {
    fn new(grid: &ScopeGrid, w: [f32; 3], range: [f32; 2], display: bool) -> Self {
        let mut b = Self {
            waveform: vec![0; N * N],
            parade: vec![0; N * N],
            hist: [[0; N]; 3],
            vectors: vec![0; N * N],
            low: 0,
            high: 0,
            invalid: 0,
        };
        for (i, &p) in grid.rgb.iter().enumerate() {
            if p.iter().any(|v| !v.is_finite()) {
                b.invalid += 1;
                continue;
            }
            b.low += usize::from(p.iter().any(|&v| v < 0. || display && v == 0.));
            b.high += usize::from(p.iter().any(|&v| v > 1. || display && v == 1.));
            let x = (i % grid.width) * N / grid.width;
            let y = bin(luma(p, w), range);
            b.waveform[(N - 1 - y) * N + x] += 1;
            for (k, &c) in p.iter().enumerate() {
                let y = bin(c, range);
                b.hist[k][y] += 1;
                b.parade[(N - 1 - y) * N + k * (N / 3) + x / 3] += 1;
            }
            let [u, v] = chroma(p, w);
            b.vectors[(N - 1 - bin(v, [-0.65, 0.65])) * N + bin(u, [-0.65, 0.65])] += 1;
        }
        b
    }
}

struct Plots {
    traces: [TextureHandle; 3],
    hist: [[u32; N]; 3],
    range: [f32; 2],
    weights: [f32; 3],
    low: f32,
    high: f32,
    invalid: usize,
}

fn texture(ctx: &Context, bins: &[u32], kind: usize) -> TextureHandle {
    let max = (*bins.iter().max().unwrap_or(&1) as f32).ln_1p().max(0.1);
    let mut bytes = Vec::with_capacity(3 * N * N);
    for (i, &count) in bins.iter().enumerate() {
        let intensity = if count == 0 { 0. } else { 0.45 + 0.55 * (count as f32).ln_1p() / max };
        let c = match kind {
            1 => COLOURS[(i % N) / (N / 3)],
            2 => Color32::from_rgb(110, 240, 208),
            _ => Color32::from_rgb(153, 222, 245),
        };
        for (bg, fg) in [22., 23., 26.].into_iter().zip(c.to_array()) {
            bytes.push((bg + (f32::from(fg) - bg) * intensity) as u8);
        }
    }
    ctx.load_texture(format!("scope {kind}"), egui::ColorImage::from_rgb([N, N], &bytes), egui::TextureOptions::LINEAR)
}

impl Plots {
    fn new(ctx: &Context, grid: &ScopeGrid, weights: [f32; 3], range: [f32; 2], display: bool) -> Self {
        let b = Bins::new(grid, weights, range, display);
        let scale = 100. / grid.rgb.len().max(1) as f32;
        Self {
            traces: [texture(ctx, &b.waveform, 0), texture(ctx, &b.parade, 1), texture(ctx, &b.vectors, 2)],
            hist: b.hist,
            range,
            weights,
            low: b.low as f32 * scale,
            high: b.high as f32 * scale,
            invalid: b.invalid,
        }
    }

    fn graph(&self, paint: &egui::Painter, area: Rect, mode: usize) {
        if area.height() < 50. || area.width() < 65. {
            return;
        }
        let p = paint.with_clip_rect(area.intersect(paint.clip_rect()));
        let white = Color32::from_gray(204);
        let thin = Stroke::new(1., Color32::from_white_alpha(37));
        let label = |at, align, text: &str, c| {
            p.text(at, align, text, FontId::monospace(10.), c);
        };
        let title = match mode {
            1 => "Waveform · Y",
            3 => "Histogram · log",
            _ => LABELS[mode],
        };
        p.text(area.left_top(), Align2::LEFT_TOP, title, FontId::proportional(12.), white);
        let mut plot = area;
        plot.min.y += 20.;
        p.rect_filled(plot, 3., Color32::from_rgb(22, 23, 26));
        let uv = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
        if mode == 4 {
            let radius = (plot.width().min(plot.height()) * 0.5 - 1.).max(1.);
            let center = plot.center();
            let graph = Rect::from_center_size(center, vec2(2. * radius, 2. * radius));
            p.image(self.traces[2].id(), graph, uv, Color32::WHITE);
            p.hline(graph.x_range(), center.y, thin);
            p.vline(center.x, graph.y_range(), thin);
            for radius in [radius * 0.4, radius * 0.8] {
                p.circle_stroke(center, radius, thin);
            }
            for (i, name) in ["R", "Y", "G", "C", "B", "M"].iter().enumerate() {
                let rgb = protostar_nodes::hue_correct::wheel(i as f32 * 60.);
                let [u, v] = chroma(rgb, self.weights);
                let c = Color32::from_rgb(
                    (rgb[0] * 150. + 100.) as u8,
                    (rgb[1] * 150. + 100.) as u8,
                    (rgb[2] * 150. + 100.) as u8,
                );
                let offset = vec2(u, -v) * (radius / 0.65);
                p.circle_stroke(center + offset, 2.6, Stroke::new(1., c));
                label(center + offset * 1.16, Align2::CENTER_CENTER, name, c);
            }
            return;
        }
        let [lo, hi] = self.range;
        if mode == 3 {
            plot.max.y -= 14.;
            for j in 0..=4 {
                let x = plot.left() + plot.width() * j as f32 / 4.;
                p.vline(x, plot.y_range(), thin);
            }
            let peak = (*self.hist.iter().flatten().max().unwrap_or(&0) as f32).ln_1p().max(0.1);
            for (hist, c) in self.hist.iter().zip(COLOURS) {
                let at = |j: usize, n: u32| {
                    pos2(
                        plot.left() + plot.width() * j as f32 / (N - 1) as f32,
                        plot.bottom() - plot.height() * (n as f32).ln_1p() / peak,
                    )
                };
                let points: Vec<_> = hist.iter().enumerate().map(|(j, &n)| at(j, n)).collect();
                let mut fill = egui::Mesh::default();
                for (i, &q) in points.iter().enumerate() {
                    fill.colored_vertex(q, c.gamma_multiply(0.25));
                    fill.colored_vertex(pos2(q.x, plot.bottom()), c.gamma_multiply(0.08));
                    if i > 0 {
                        let j = 2 * i as u32;
                        fill.add_triangle(j - 2, j - 1, j);
                        fill.add_triangle(j - 1, j + 1, j);
                    }
                }
                p.add(egui::Shape::mesh(fill));
                p.add(egui::Shape::line(points, Stroke::new(1.5, c.additive())));
            }
            label(plot.left_bottom(), Align2::LEFT_TOP, &format!("{lo}"), token::MUTED);
            label(plot.right_bottom(), Align2::RIGHT_TOP, &format!("{hi}"), token::MUTED);
            return;
        }
        plot.min.x += 22.;
        p.image(self.traces[mode - 1].id(), plot, uv, Color32::WHITE);
        let n = if lo < 0. { 5 } else { 4 };
        for j in 0..=n {
            let t = j as f32 / n as f32;
            let y = plot.bottom() - t * plot.height();
            p.hline(plot.x_range(), y, thin);
            if j == 0 || j == n || (n == 4 && j == 2) || (n == 5 && j <= 2 && plot.height() > 95.) {
                let align = if j == 0 {
                    Align2::RIGHT_BOTTOM
                } else if j == n {
                    Align2::RIGHT_TOP
                } else {
                    Align2::RIGHT_CENTER
                };
                label(pos2(plot.left() - 3., y), align, &format!("{}", lo + t * (hi - lo)), token::MUTED);
            }
        }
        if mode == 2 {
            for j in 1..3 {
                p.vline(plot.left() + j as f32 * plot.width() / 3., plot.y_range(), thin);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bars_land_in_the_correct_channels_and_vectors() {
        let grid = ScopeGrid { width: 4, rgb: vec![[1., 0., 0.], [0., 1., 0.], [0., 0., 1.], [0.5; 3]] };
        let b = Bins::new(&grid, REC709, [0., 1.], true);
        assert_eq!(b.low, 3);
        assert_eq!(b.high, 3);
        for c in 0..3 {
            assert_eq!(b.hist[c][N - 1], 1);
            assert_eq!(b.hist[c][0], 2);
            assert_eq!(b.parade[c * (N / 3) + c * (N / 12)], 1);
            assert_eq!(b.waveform[(N - 1 - bin(REC709[c], [0., 1.])) * N + c * N / 4], 1);
        }
        assert_eq!(b.vectors[(N - 1 - bin(0., [-0.65, 0.65])) * N + bin(0., [-0.65, 0.65])], 1);
        assert_eq!(chroma([1., 0., 0.], REC709)[1], 0.5);
        assert_eq!(chroma([0., 0., 1.], REC709)[0], 0.5);
    }

    #[test]
    fn working_scopes_report_out_of_range_samples_and_ignore_invalid_values() {
        let grid = ScopeGrid { width: 4, rgb: vec![[-0.5, 0., 0.], [1., 4., 0.], [0., 0., 1.], [f32::NAN; 3]] };
        let b = Bins::new(&grid, REC709, [-1., 4.], false);
        assert_eq!((b.low, b.high, b.invalid), (1, 1, 1));
        assert_eq!(b.hist[0][bin(-0.5, [-1., 4.])], 1);
        assert_eq!(b.hist[1][N - 1], 1);
        assert_eq!(b.waveform.iter().sum::<u32>(), 3);
    }
}
