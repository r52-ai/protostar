// SPDX-License-Identifier: MIT OR Apache-2.0
//! ProtoStar's app (phase 2): egui on eframe's wgpu renderer, sharing one
//! device with the engine (ADRs 0010, 0038, 0039), and a client of the
//! command layer like any other (ADR 0004): every edit it makes is a
//! command, sent as `ui`. ADR 0045 records how it is put together.
//!
//! - [`app`]: the session, the shell and the actions; [`layout`] and [`dock`]:
//!   the panes, and the layouts the artist names.
//! - [`viewer`]: the viewer, rendering on a worker thread.
//! - [`play`]: playback's clock and kept frames; [`time`]: the ruler and
//!   keys' shapes; [`layers`] and [`curves`]: the timeline.
//! - [`overlay`], [`roto`] and [`handles`]: what the viewer draws over the
//!   image and edits there; [`thumbs`]: the cards' pictures.
//! - [`graph`]: the graph view, with [`labels`]; [`props`]: a node's parameters, on its card
//!   and in the inspector, with [`fields`] and [`picker`]; [`controls`]: the
//!   rows, rails and lists they are made of.
//! - [`footage`]: the frames a Read's files cover, and the comp's settings;
//!   [`files`]: the footage picker.
//! - [`render`]: a Write's render buttons, and the strip that follows them;
//! - [`panels`]: the Properties, Recipes and History panes; [`changes`]:
//!   what a change set changes; [`recipe_form`]: a recipe's slots.
//! - [`assistant`]: the assistant's turns, drawn by [`chat`] and run on the
//!   Claude API by [`claude`]; [`clients`]: agents that reach the app from
//!   outside.
//! - [`workspace`]: the header's switch between Flow, Focus and Motion;
//!   [`wheels`]: the colour wheels in Properties.
//! - [`ask`]: what the panels ask the app to do.
//! - [`command_bar`], [`keys`], [`theme`], [`icons`].

pub mod animate;
mod aperture;
pub mod app;
pub mod art;
pub mod ask;
pub mod assistant;
pub mod balance;
pub mod cache;
pub mod changes;
pub mod chat;
pub mod claude;
pub mod clients;
pub mod command_bar;
pub mod controls;
pub mod curves;
pub mod dock;
pub mod fields;
pub mod files;
pub mod fold;
pub mod footage;
mod grain;
pub mod graph;
pub mod handles;
mod hue_panel;
pub mod icons;
pub mod images;
pub mod keys;
pub mod labels;
pub mod layers;
pub mod layout;
pub mod learn;
mod lens;
pub mod lessons;
pub mod library;
mod lut;
mod media;
pub mod okhsl;
pub mod overlay;
mod paint;
pub mod panels;
pub mod peek;
pub mod picker;
pub mod pins;
pub mod play;
pub mod props;
pub mod recipe_form;
pub mod render;
mod rgb_curves;
pub mod roto;
pub mod roto_panel;
pub mod spaces;
pub mod studio;
pub mod teach;
pub mod theme;
pub mod thumbs;
pub mod time;
mod tracker;
pub mod tracks;
pub mod viewer;
pub mod wheels;
pub mod workspace;

pub use app::{App, Options};

/// Share one GPU with the compositor. All native windows must also share
/// its submission lock, including the playback stress test.
#[must_use]
pub fn window_gpu(gpu: &protostar_gpu::Gpu) -> eframe::egui_wgpu::WgpuConfiguration {
    use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup, WgpuSetupExisting};
    WgpuConfiguration {
        wgpu_setup: WgpuSetup::Existing(WgpuSetupExisting {
            instance: gpu.instance.clone(),
            adapter: gpu.adapter.clone(),
            device: gpu.device.clone(),
            queue: gpu.queue.clone(),
        }),
        surface_lock: Some(std::sync::Arc::clone(&gpu.surface_lock)),
        ..Default::default()
    }
}
