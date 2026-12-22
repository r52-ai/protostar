// SPDX-License-Identifier: MIT OR Apache-2.0
//! Node thumbnails (ui-design.md, Graph view; ADR 0047): a small picture of
//! each card's result, framed on what is in it, with its alpha kept so the
//! card's checks show through where it is clear. They are rendered at
//! a quarter size, one at a time, and only while the viewer has nothing to
//! render, so they never slow it down. Until a newer picture is ready a
//! card keeps its last.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use eframe::egui_wgpu::RenderState;
use egui::TextureId;
use protostar_color::Colour;
use protostar_engine::{Engine, ImageInfo, Proxy, Request, Stop, Worker};
use protostar_gpu::{GpuExecutor, GpuImage, Look, ViewPass, ViewerImage, Viewport};
use protostar_graph::{Comp, Id, PortType, Registry};

/// A picture's size, in pixels.
pub const SIZE: [u32; 2] = [368, 207];

/// The view of an image that fits what is in it: its data window inside the
/// format, when that is much smaller, or the whole format.
fn framed(info: &ImageInfo) -> Viewport {
    let (f, d) = (info.format, info.data_window);
    let [w, h] = [f.width as f32, f.height as f32];
    let mut v = Viewport::fit(f.width, f.height, SIZE[0], SIZE[1]);
    let [x0, y0] = [(d.x0 as f32).max(0.0), (d.y0 as f32).max(0.0)];
    let [x1, y1] = [(d.x1 as f32).min(w), (d.y1 as f32).min(h)];
    if x1 > x0 && y1 > y0 && (x1 - x0).max((y1 - y0) * w / h) < w * 0.8 {
        // A little air round it, and no closer than a fifth of the frame.
        let zoom = (SIZE[0] as f32 / ((x1 - x0) * 1.15)).min(SIZE[1] as f32 / ((y1 - y0) * 1.15));
        v.zoom = zoom.min(v.zoom * 5.0);
        v.centre = [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
    }
    v
}

/// What a picture was made from: the comp's snapshot, the frame's bits, and
/// the display and view.
pub type Key = ((u64, u64), u64, String);

type Job = (Id, Key, Result<GpuImage, String>);

struct Thumb {
    key: Key,
    /// `None` when the node can't be rendered as it is.
    picture: Option<(ViewerImage, TextureId)>,
}

pub struct Thumbs {
    worker: Worker<Job>,
    shown: HashMap<Id, Thumb>,
    asked: Option<(Id, Key)>,
}

impl std::fmt::Debug for Thumbs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Thumbs").field("shown", &self.shown.len()).finish_non_exhaustive()
    }
}

impl Thumbs {
    #[must_use]
    pub fn new(done: impl Fn() + Send + 'static) -> Self {
        Self { worker: Worker::new(Duration::ZERO, done), shown: HashMap::new(), asked: None }
    }

    /// The pictures there are, by node.
    #[must_use]
    pub fn textures(&self) -> BTreeMap<Id, TextureId> {
        self.shown.iter().filter_map(|(id, t)| Some((*id, t.picture.as_ref()?.1))).collect()
    }

    /// Lets every picture go.
    pub fn clear(&mut self, state: &RenderState) {
        self.worker.discard();
        let mut renderer = state.renderer.write();
        for (_, t) in self.shown.drain() {
            if let Some((_, texture)) = t.picture {
                renderer.free_texture(&texture);
            }
        }
        self.asked = None;
    }

    /// A finished render still wanted.
    pub fn take(&mut self) -> Option<(Id, Key, GpuImage)> {
        let (_, (id, key, image)) = self.worker.take()?;
        if self.asked.take() != Some((id, key.clone())) {
            return None;
        }
        match image {
            Ok(i) => Some((id, key, i)),
            Err(_) => {
                // The viewer says why when the node is viewed; the card
                // keeps the picture it had, and this isn't tried again.
                let old = self.shown.remove(&id).and_then(|t| t.picture);
                self.shown.insert(id, Thumb { key, picture: old });
                None
            }
        }
    }

    /// Draws a finished render into its node's picture.
    ///
    /// # Errors
    /// When the GPU refuses.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        exec: &GpuExecutor,
        state: &RenderState,
        id: Id,
        key: Key,
        image: &GpuImage,
        layer: &str,
        pass: &ViewPass,
    ) -> Result<(), String> {
        let old = self.shown.remove(&id).and_then(|t| t.picture);
        let picture = old.unwrap_or_else(|| {
            let made = exec.viewer_image(SIZE[0], SIZE[1]);
            let view = made.texture.create_view(&wgpu::TextureViewDescriptor::default());
            let mut renderer = state.renderer.write();
            let texture = renderer.register_native_texture(&state.device, &view, wgpu::FilterMode::Linear);
            (made, texture)
        });
        let look = Look { alpha: true, ..Look::default() };
        let out = exec.draw(image, layer, pass, look, &framed(&image.info), &picture.0);
        self.shown.insert(id, Thumb { key, picture: Some(picture) });
        out.map_err(|e| e.to_string())
    }

    /// Renders the first of `wanted` whose picture isn't of `key`, if none
    /// is being made; and lets go of those of nodes that are gone.
    #[allow(clippy::too_many_arguments)]
    pub fn ask(
        &mut self,
        state: &RenderState,
        key: Key,
        comp: &Arc<Comp>,
        registry: &Arc<Registry>,
        colour: &Arc<Colour>,
        wanted: &[Id],
        engine: Arc<Engine>,
        exec: Arc<GpuExecutor>,
    ) {
        let gone: Vec<Id> = self.shown.keys().copied().filter(|id| comp.node(*id).is_none()).collect();
        for id in gone {
            if let Some((_, texture)) = self.shown.remove(&id).and_then(|t| t.picture) {
                state.renderer.write().free_texture(&texture);
            }
        }
        if self.asked.is_some() {
            return;
        }
        let next = wanted.iter().copied().filter(|id| self.shown.get(id).is_none_or(|t| t.key != key)).find_map(|id| {
            let (port, ty) = comp.ports(registry, id).ok()?.outputs.into_iter().next()?;
            matches!(ty, PortType::Image | PortType::Mask | PortType::Matte).then_some((id, port))
        });
        let Some((id, port)) = next else { return };
        self.asked = Some((id, key.clone()));
        let (comp, registry, colour) = (Arc::clone(comp), Arc::clone(registry), Arc::clone(colour));
        self.worker.submit(move |stop: &Stop| {
            let req = Request {
                comp: &comp,
                registry: &registry,
                colour: &colour,
                node: id,
                output: &port,
                frame: f64::from_bits(key.1),
                region: None,
                layers: Some(&["rgba"]),
                stop: Some(stop),
                proxy: Proxy::Quarter,
            };
            let image = exec.render_on_gpu(&engine, &req).map_err(|e| e.to_string());
            (id, key, image)
        });
    }

    /// Whether every one of `wanted` has its picture of the comp as it is:
    /// for tests.
    #[must_use]
    pub fn idle(&self) -> bool {
        self.asked.is_none()
    }
}
