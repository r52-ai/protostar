// SPDX-License-Identifier: MIT OR Apache-2.0
//! `protostar-app [COMP]`: the app, opening `COMP` if given.
//!
//! The engine opens the GPU and eframe is handed its device
//! (`WgpuSetup::Existing`, ADR 0038), so the viewer's image is a texture
//! egui shows with no copy.

// A release build is opened from the Start menu: no console beside it.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::sync::Arc;

use protostar_app::assistant::Service;
use protostar_app::claude::Keys;
use protostar_app::{App, Options};
use protostar_gpu::Gpu;

fn main() -> eframe::Result {
    let comp = std::env::args().nth(1).map(PathBuf::from);
    let gpu = match Gpu::open() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("protostar-app needs a GPU: {e}");
            // With no console, the message needs a window.
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title("ProtoStar")
                .set_description(format!(
                    "ProtoStar needs a graphics card with Vulkan or DirectX 12. Updating its driver may help.\n\n{e}"
                ))
                .show();
            std::process::exit(1);
        }
    };
    let wgpu_options = protostar_app::window_gpu(&gpu);
    let exec = Arc::new(protostar_nodes::gpu::executor(gpu));
    let options = Options {
        comp,
        layout: protostar_app::layout::default_path(),
        proxy_dir: std::env::var_os("LOCALAPPDATA")
            .or_else(|| std::env::var_os("XDG_CACHE_HOME"))
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".cache")))
            .map(|p| p.join("ProtoStar").join("EXR-proxies")),
        journal: true,
        unsaved: protostar_app::layout::default_path().map(|p| p.with_file_name("unsaved")),
        recipe_paths: Vec::new(),
        lessons: protostar_commands::library::default_folder(),
        assistant: Service { keys: Keys::Machine, ..Service::default() },
        control: protostar_mcp::control::default_path(),
    };
    let mut viewport = egui::ViewportBuilder::default().with_inner_size([1600.0, 900.0]).with_title("ProtoStar");
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")) {
        viewport = viewport.with_icon(icon);
    }
    let native = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Wgpu,
        wgpu_options,
        dithering: false,
        ..Default::default()
    };
    eframe::run_native("protostar", native, Box::new(move |cc| Ok(Box::new(App::new(cc, exec, options)))))
}
