// SPDX-License-Identifier: MIT OR Apache-2.0
//! Native resize regression. A headless harness never reconfigures a window
//! surface. Run with an animated comp and an optional starting frame.
use std::sync::Arc;
use std::time::{Duration, Instant};

use protostar_app::{App, Options, keys::Action, window_gpu};
use protostar_gpu::Gpu;

struct Run {
    app: App,
    start: Instant,
    steps: usize,
    frames: usize,
    last: f64,
}

impl eframe::App for Run {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.app.ui(ui, frame);
        let ctx = ui.ctx();
        assert!(self.start.elapsed() < Duration::from_secs(120), "playback stalled at {}", self.last);
        assert!(self.app.viewer.error.is_none(), "{:?}", self.app.viewer.error);
        if !self.app.playing() && self.app.viewer.settled() {
            self.app.act(Action::Play, ctx);
        }
        if self.app.frame != self.last {
            self.frames += 1;
            self.last = self.app.frame;
        }
        if self.frames >= 2 && self.steps < 500 {
            let (x, y) = (self.steps as f32 * 0.21).sin_cos();
            let size = egui::vec2(1160. + x * 350., 760. + y * 240.);
            let pos = egui::pos2(-5600. + x * 40., -5300. + y * 60.);
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos));
            self.steps += 1;
        } else if self.steps == 500 && self.frames >= 10 {
            eprintln!(
                "{} resizes, {} frames shown, {} cached, {:.2?}",
                self.steps,
                self.frames,
                self.app.viewer.kept.len(),
                self.start.elapsed()
            );
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ctx.request_repaint();
    }
}

fn main() -> eframe::Result {
    let mut args = std::env::args_os().skip(1);
    let options =
        Options { comp: Some(args.next().expect("usage: resize_playback COMP [FRAME]").into()), ..Options::default() };
    let gpu = Gpu::open().expect("GPU required");
    eprintln!("{gpu:?}");
    let native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1400., 900.])
            .with_active(false)
            .with_taskbar(false)
            .with_position([-5600., -5300.])
            .with_mouse_passthrough(true),
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: window_gpu(&gpu),
        persist_window: false,
        ..Default::default()
    };
    let exec = Arc::new(protostar_nodes::gpu::executor(gpu));
    eframe::run_native(
        "ProtoStar resize test",
        native,
        Box::new(move |cc| {
            let mut app = App::new(cc, exec, options);
            if let Some(at) = args.next() {
                app.frame = at.to_string_lossy().parse().expect("frame number");
            }
            let last = app.frame;
            Ok(Box::new(Run { app, start: Instant::now(), steps: 0, frames: 0, last }))
        }),
    )
}
