// SPDX-License-Identifier: MIT OR Apache-2.0
//! Display-only Viewer state. Keeps LUTs out of scene-linear playback frames,
//! the saved monitor view and the artist's ordinary OCIO pass cache.

use std::collections::HashMap;
use std::time::{Duration, Instant, SystemTime};

use protostar_color::Colour;
use protostar_gpu::{GpuExecutor, ViewPass};
use protostar_graph::Comp;
use protostar_graph::comp::DisplayLut;

#[derive(PartialEq)]
struct Source {
    generation: u64,
    lut: DisplayLut,
    working: String,
    config: String,
    config_revision: Option<(u64, SystemTime)>,
}

#[derive(Default)]
pub(crate) struct Preview {
    source: Option<Source>,
    pub bypass: bool,
    stamp: Option<(u64, SystemTime)>,
    checked: Option<Instant>,
    passes: HashMap<String, Result<ViewPass, String>>,
}

impl Preview {
    pub fn reload(&mut self) {
        self.checked = None;
        self.passes.clear();
    }

    pub fn sync(&mut self, comp: &Comp, generation: u64, colour: &Colour, ctx: &egui::Context) {
        let settings = &comp.settings.colour;
        let Some(mut lut) = settings.display_lut.clone() else {
            if self.source.is_some() {
                *self = Self::default();
                colour.forget_cube();
            }
            return;
        };
        lut.path = protostar_engine::expand(&lut.path, &comp.settings.variables);
        let source = Source {
            generation,
            lut,
            working: settings.working.clone(),
            config: settings.config.clone(),
            config_revision: colour.revision(),
        };
        if self.source.as_ref() != Some(&source) {
            self.bypass = false;
            self.reload();
        }
        if !self.bypass {
            let interval = Duration::from_millis(750);
            ctx.request_repaint_after(interval);
            if self.checked.is_none_or(|t| t.elapsed() >= interval) {
                let stamp = std::fs::metadata(&source.lut.path).ok().and_then(|m| Some((m.len(), m.modified().ok()?)));
                if self.checked.is_none() || self.stamp != stamp {
                    colour.forget_cube();
                    self.passes.clear();
                    self.stamp = stamp;
                }
                self.checked = Some(Instant::now());
            }
        }
        self.source = Some(source);
    }

    pub fn problem(&self) -> Option<&str> {
        if !self.active() {
            return None;
        }
        if self.checked.is_some() && self.stamp.is_none() {
            return Some("File unavailable. Choose the .cube again in Comp properties.");
        }
        self.passes.values().find_map(|p| p.as_ref().err().map(String::as_str))
    }

    pub fn active(&self) -> bool {
        self.source.is_some() && !self.bypass
    }

    pub fn pass(&mut self, comp: &Comp, colour: &Colour, space: &str, exec: &GpuExecutor) -> Result<&ViewPass, &str> {
        let pass = self.passes.entry(space.to_owned()).or_insert_with(|| {
            let t = protostar_nodes::write::display_lut(comp, colour, space).map_err(|e| e.to_string())?;
            exec.view_pass(&t).map_err(|e| e.to_string())
        });
        pass.as_ref().map_err(String::as_str)
    }
}
