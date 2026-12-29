// SPDX-License-Identifier: MIT OR Apache-2.0
//! The viewer (ui-design.md, Viewer; ADRs 0010, 0037, 0042, 0044).
//!
//! The engine renders the slot's node on the render worker, off the UI
//! thread, leaving the image on the GPU; every frame the viewer pass draws
//! it, through exposure, the view and gamma, into a texture egui shows with
//! no copy. A newer view or edit stops an older render (ADR 0042), and the
//! viewer shows the last good frame, with a thin line along its bottom,
//! until the new one is ready.
//!
//! Playing (ADR 0047) shows frames a read-ahead renders in place of the
//! worker's; [`crate::play`] holds the clock and the played frames. Over
//! the image the selected Roto's shapes or Transform's box draw and take
//! the pointer first.
//!
//! Exposure, gamma, display and view, layer, channel, zoom and proxy are
//! the viewer's own settings: they change no comp. Slots, the wipe and the
//! update mode are the comp's, and change by commands, which the viewer
//! hands back to the app to send.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use egui::{Color32, PointerButton, Pos2, Rect as ERect, Sense, Stroke, TextureId, Vec2, pos2};
use protostar_color::Colour;
mod scopes;
use protostar_commands::ChangesetView;
use protostar_engine::{Engine, FrameJob, Proxy, Rect, Request, Stop, Worker};
use protostar_gpu::{Channels, GpuExecutor, GpuImage, Look, ViewPass, ViewerImage, Viewport};
use protostar_graph::{Comp, Graph, Id, Registry, UpdateMode};
use serde_json::{Value as Json, json};

use crate::ask::Ask;
use crate::handles::{BoxScene, TransformBox};
use crate::keys::Action;
use crate::overlay::View;
use crate::peek::{self, Part, Peek};
use crate::pins::{PinScene, Pins, TextHandles};
use crate::play::{AHEAD, KEEP, Kept, Lead, Player, Playing};
use crate::roto::{RotoScene, RotoTool};
use crate::theme::{self, token};
use crate::thumbs::Thumbs;
use crate::time::{Axis, RULER, Ruler, RulerScene, marks_of};

/// How long a render a newer one has overtaken may run on before it is
/// stopped (ADR 0042).
const GRACE: Duration = Duration::from_millis(30);

/// Let scrubs, drags and the artist's immediate render finish first.
const IDLE_DELAY: Duration = Duration::from_millis(750);

/// The channel keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChannelKey {
    #[default]
    Rgb,
    Red,
    Green,
    Blue,
    Alpha,
    Luma,
}

impl ChannelKey {
    pub fn name(self) -> &'static str {
        match self {
            ChannelKey::Rgb => "RGB",
            ChannelKey::Red => "Red",
            ChannelKey::Green => "Green",
            ChannelKey::Blue => "Blue",
            ChannelKey::Alpha => "Alpha",
            ChannelKey::Luma => "Luma",
        }
    }

    pub fn letter(self) -> &'static str {
        match self {
            ChannelKey::Rgb => "RGB",
            ChannelKey::Red => "R",
            ChannelKey::Green => "G",
            ChannelKey::Blue => "B",
            ChannelKey::Alpha => "A",
            ChannelKey::Luma => "Y",
        }
    }
}

/// What one side of the viewer shows: a node and its output.
type Side = Option<(Id, String)>;

/// What a render was asked for: a newer key renders again.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    /// Which comp: the app's session generation and the snapshot's rev.
    comp: (u64, u64),
    /// The previewed change set and its revision, on side B.
    staged: Option<(String, u64)>,
    a: Side,
    b: Side,
    frame: f64,
    region: Rect,
    layer: String,
    proxy: Proxy,
}

/// A finished render: the A side and, with the wipe on, the B side.
struct Frame {
    key: Key,
    a: Option<GpuImage>,
    b: Option<GpuImage>,
}

impl Frame {
    fn bytes(&self) -> usize {
        self.a.iter().chain(&self.b).map(GpuImage::bytes).sum()
    }
}

type Job = Result<Arc<Frame>, String>;

/// What the Transform box's frame was worked out for: the comp's snapshot,
/// the node and the frame.
type BoxKey = ((u64, u64), Id, f64);

/// The frames played, each under the key of its playback: [`Key`] at frame 0.
type Played = Arc<Mutex<Kept<Key, Arc<Frame>>>>;

#[derive(Clone, Copy, PartialEq)]
enum Fill {
    Range,
    PlayWhenReady,
}

/// Only valid for this exact still and play range. Moving the playhead
/// while preparing must never start playback at a different frame.
struct Preparation {
    start: Key,
    range: [i64; 2],
    lead: Option<Lead>,
    ready: usize,
    seconds: Option<f64>,
    limited: bool,
}

impl Preparation {
    /// Count the prefix that can actually be shown, including the
    /// current still. Estimate remaining storage from that frame's size.
    fn progress(&mut self, cache: &Kept<Key, Arc<Frame>>, still: &Key, budget: usize) -> (usize, usize) {
        let [first, last] = self.range;
        let count = (last - first + 1) as usize;
        let from = self.start.frame as i64;
        let (held, ready) = cache.coverage(still, Playing { first, last, step: 1 }, from);
        self.ready = ready;
        let (used, full) = cache.room();
        let bytes = cache.get(still, from).map_or(0, |f| f.bytes());
        let missing = count.saturating_sub(held);
        self.limited = missing > 0 && (full || missing.saturating_mul(bytes) > budget.saturating_sub(used));
        (held, count)
    }
}

fn held(p: &Played) -> MutexGuard<'_, Kept<Key, Arc<Frame>>> {
    p.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Target {
    image: ViewerImage,
    texture: TextureId,
}

/// What the probe last read, in scene-linear values.
#[derive(Clone, Debug, PartialEq)]
pub struct Probe {
    /// The format pixel, or the box `[x0, y0, x1, y1]`.
    pub at: Vec<i32>,
    pub layer: String,
    pub values: Vec<f64>,
}

/// What the viewer asks of the app this frame.
#[derive(Debug, Default)]
pub struct Asks {
    /// Commands to send, in order.
    pub commands: Vec<Json>,
    /// A `frame.sample` query for the probe.
    pub sample: Option<Json>,
    pub sample_for: Option<Id>,
    /// What the ruler, the play controls and the overlays ask.
    pub panel: Vec<Ask>,
}

/// The view of the comp the app gives the viewer each frame.
#[derive(Debug)]
pub struct Scene<'a> {
    pub comp: &'a Comp,
    pub registry: &'a Arc<Registry>,
    /// Bumped when the session is replaced (new, open).
    pub generation: u64,
    pub rev: u64,
    /// A drag's transaction is open.
    pub dragging: bool,
    pub frame: f64,
    /// A change set to compare with the comp: the wipe shows the comp on A
    /// and the staged copy on B.
    pub preview: Option<ChangesetView<'a>>,
    /// What to compare it on when the slot shown is empty.
    pub compare_on: Option<Id>,
    /// The selected nodes: the ruler shows their keys, and the leading one
    /// its overlay.
    pub selection: &'a [Id],
    /// The play range.
    pub range: [i64; 2],
    pub playing: Option<Playing>,
    /// Play when ready waits for a fresh inventory before trusting cached frames.
    pub checking_media: bool,
    /// The node whose settings Properties shows.
    pub editing: Option<Id>,
    /// The timeline has the ruler: another here would say the same.
    pub ruled: bool,
}

pub struct ViewerPanel {
    exec: Arc<GpuExecutor>,
    engine: Arc<Engine>,
    render_state: eframe::egui_wgpu::RenderState,
    /// The slot shown when the wipe is off.
    pub shown: u8,
    /// A look at one of the images a node puts together, in place of it.
    pub peek: Option<Peek>,
    picking_screen: Option<Id>,
    pub(crate) grain: crate::grain::Sampler,
    /// Screen pixels per format pixel; `None` fits the format.
    pub zoom: Option<f32>,
    /// The format point at the viewer's centre; `None` is the format's.
    pub centre: Option<[f32; 2]>,
    /// A region to go to when the viewer is next drawn.
    looking: Option<[f64; 4]>,
    /// A region outlined at one frame: where a check failed.
    marked: Option<(f64, [f64; 4])>,
    pub exposure: f32,
    pub gamma: f32,
    pub channels: ChannelKey,
    pub layer: String,
    pub proxy: Proxy,
    /// Empty: the config's default.
    pub display: String,
    pub view: String,
    /// The comp the viewer renders: in Manual mode, as of the last update.
    snapshot: Option<((u64, u64), Arc<Comp>)>,
    /// The comp's revision last found to render the same as the snapshot.
    same: Option<(u64, u64)>,
    /// The previewed change set's staged copy.
    staged: Option<((String, u64), Arc<Comp>)>,
    /// Where the preview's wipe line is: the viewer's own, not the comp's.
    pub preview_at: f64,
    /// Bring the snapshot up to the comp on the next frame.
    refresh: bool,
    worker: Worker<Job>,
    submitted: Option<Key>,
    current: Option<Arc<Frame>>,
    player: Player<Key, Job>,
    /// Last paused view and its one-shot deadline. A cleared cache stays
    /// clear until the playhead or the picture changes.
    idle: Option<(Key, [i64; 2], Option<Instant>)>,
    played: Played,
    /// The frames held for playing, as of the last draw.
    pub kept: Vec<i64>,
    /// How much they may take.
    pub room: crate::cache::Size,
    /// Cache the range, or stop, on the next draw.
    fill: Option<Fill>,
    preparing: Option<Preparation>,
    ruler: Ruler,
    pub roto: RotoTool,
    handles: TransformBox,
    /// A CornerPin's or a Shape's handles.
    pins: Pins,
    text_handles: TextHandles,
    /// The frame the Transform box is on, and what it was worked out for.
    box_size: Option<(BoxKey, [f64; 2])>,
    /// Where the image sits, for the overlays.
    pub view_at: Option<View>,
    pub thumbs: Thumbs,
    /// The footage picker's pictures.
    pub files: Thumbs,
    pub error: Option<String>,
    targets: [Option<Target>; 2],
    scopes: scopes::Panel,
    lut: crate::lut::Preview,
    passes: HashMap<(String, String, String), ViewPass>,
    colours: HashMap<String, Arc<Colour>>,
    pub probe: Option<Probe>,
    probe_from: Option<[i32; 2]>,
    /// What a box was read of. Its mean stays, so it can be taken to a
    /// colour, until a click in the picture or the viewer shows another.
    probe_box: Option<(Side, f64)>,
    wipe_drag: bool,
    /// The layers of the shown image, for the layer menu.
    pub layers: Vec<String>,
    /// The size the viewer last drew at, in screen pixels.
    pub size: [u32; 2],
    /// Where the image last drew, in points.
    pub image_rect: Option<ERect>,
}

impl std::fmt::Debug for ViewerPanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ViewerPanel")
            .field("shown", &self.shown)
            .field("layer", &self.layer)
            .field("proxy", &self.proxy)
            .finish_non_exhaustive()
    }
}

impl ViewerPanel {
    #[must_use]
    pub fn new(
        ctx: &egui::Context,
        exec: Arc<GpuExecutor>,
        engine: Arc<Engine>,
        render_state: eframe::egui_wgpu::RenderState,
    ) -> Self {
        let repaint = ctx.clone();
        let (ready, pictured) = (ctx.clone(), ctx.clone());
        let room = crate::cache::Size::default();
        room.find(exec.gpu().name.clone());
        Self {
            exec,
            engine,
            render_state,
            shown: 1,
            peek: None,
            picking_screen: None,
            grain: crate::grain::Sampler::default(),
            zoom: None,
            centre: None,
            looking: None,
            marked: None,
            exposure: 0.0,
            gamma: 1.0,
            channels: ChannelKey::Rgb,
            layer: "rgba".into(),
            proxy: Proxy::Full,
            display: String::new(),
            view: String::new(),
            snapshot: None,
            same: None,
            staged: None,
            preview_at: 0.5,
            refresh: true,
            worker: Worker::new(GRACE, move || repaint.request_repaint()),
            submitted: None,
            current: None,
            player: Player::new(move || ready.request_repaint()),
            idle: None,
            played: Arc::new(Mutex::new(Kept::new(KEEP))),
            kept: Vec::new(),
            room,
            fill: None,
            preparing: None,
            ruler: Ruler::default(),
            roto: RotoTool::default(),
            handles: TransformBox::default(),
            pins: Pins::default(),
            text_handles: TextHandles::default(),
            box_size: None,
            view_at: None,
            files: Thumbs::new({
                let ctx = pictured.clone();
                move || ctx.request_repaint()
            }),
            thumbs: Thumbs::new(move || pictured.request_repaint()),
            error: None,
            targets: [None, None],
            scopes: scopes::Panel::default(),
            lut: crate::lut::Preview::default(),
            passes: HashMap::new(),
            colours: HashMap::new(),
            probe: None,
            probe_from: None,
            probe_box: None,
            wipe_drag: false,
            layers: Vec::new(),
            size: [0, 0],
            image_rect: None,
        }
    }

    /// Brings the viewer up to the current comp (`viewer.update`, U).
    pub fn update_now(&mut self) {
        // An explicit refresh must work even when the document did not
        // change, including a plate replaced with identical file metadata.
        self.clear_cache();
        self.refresh = true;
    }

    /// What another session renders with, to share this one's.
    pub(crate) fn engine(&self) -> (Arc<Engine>, Arc<GpuExecutor>) {
        (Arc::clone(&self.engine), Arc::clone(&self.exec))
    }

    /// The session was replaced: start again from its comp.
    pub fn reset(&mut self) {
        self.grain.arm(None);
        self.worker.discard();
        self.scopes.clear();
        self.refresh = true;
        self.current = None;
        self.submitted = None;
        self.error = None;
        self.probe = None;
        self.zoom = None;
        self.centre = None;
        self.marked = None;
        self.player.stop();
        self.player.stop_priming();
        self.idle = None;
        self.player.stop_filling();
        self.fill = None;
        self.preparing = None;
        held(&self.played).clear();
        self.roto = RotoTool::default();
        self.box_size = None;
        self.thumbs.clear(&self.render_state);
    }

    /// The frames playback holds of what is shown.
    #[must_use]
    pub fn kept(&self) -> &[i64] {
        &self.kept
    }

    /// Caches the range from where the playhead is without playing it, or
    /// stops when that is under way.
    pub fn cache_range(&mut self) {
        self.fill = Some(Fill::Range);
    }

    pub fn play_when_ready(&mut self) {
        self.fill = Some(Fill::PlayWhenReady);
    }

    /// Disarm the automatic start without interrupting a useful range fill.
    pub(crate) fn disarm_preparation(&mut self) {
        self.fill = None;
        self.preparing = None;
    }

    #[must_use]
    pub fn preparing(&self) -> bool {
        self.fill == Some(Fill::PlayWhenReady) || self.preparing.is_some()
    }

    /// Keep completed frames, disarm automatic playback and stop its jobs.
    pub fn cancel_preparation(&mut self) -> bool {
        if !self.preparing() {
            return false;
        }
        self.fill = None;
        if let Some(prep) = self.preparing.take() {
            self.idle = Some((prep.start, prep.range, None));
        }
        self.player.stop_filling();
        true
    }

    /// Whether the range is being cached.
    #[must_use]
    pub fn caching(&self) -> bool {
        self.fill.is_some() || self.player.filling()
    }

    /// Lets go of every frame held, and what was made on the way to them.
    pub fn clear_cache(&mut self) {
        self.worker.discard();
        self.error = None;
        self.scopes.clear();
        self.player.stop();
        self.player.stop_priming();
        if let Some((_, _, deadline)) = &mut self.idle {
            *deadline = None;
        }
        self.submitted = None;
        self.current = None;
        self.probe = None;
        self.thumbs.clear(&self.render_state);
        self.fill = None;
        self.preparing = None;
        self.player.stop_filling();
        // An old look-ahead closure may still finish after cancellation.
        // Give new playback a separate store, even at the same comp revision.
        held(&self.played).clear();
        self.played = Arc::new(Mutex::new(Kept::new(self.room.bytes())));
        self.kept.clear();
        self.exec.clear_cache();
        self.engine.clear_cache();
    }

    /// What the cache holds of `range`.
    #[must_use]
    pub fn cached(&self, [first, last]: [i64; 2]) -> crate::cache::Held {
        let (bytes, full) = held(&self.played).room();
        crate::cache::Held {
            frames: self.kept.iter().filter(|f| (first..=last).contains(f)).count(),
            of: (last - first + 1).max(1) as usize,
            bytes,
            full,
            filling: self.player.filling(),
        }
    }

    /// Frames a second lately, while playing.
    #[must_use]
    pub fn rate(&self) -> Option<f64> {
        self.player.rate()
    }

    /// The frame the image shown is of.
    #[must_use]
    pub fn shown_frame(&self) -> Option<f64> {
        self.current.as_ref().map(|f| f.key.frame)
    }

    /// Whether the frame shown has an image on `side`, 0 (A) or 1 (B).
    #[must_use]
    pub fn has_image(&self, side: usize) -> bool {
        self.current.as_ref().is_some_and(|f| if side == 0 { f.a.is_some() } else { f.b.is_some() })
    }

    /// Whether a render is waiting or running.
    #[must_use]
    pub fn busy(&self) -> bool {
        self.worker.busy()
    }

    /// Whether the viewer shows what it was last asked for.
    #[must_use]
    pub fn settled(&self) -> bool {
        !self.worker.busy() && self.current.as_ref().is_some_and(|f| Some(&f.key) == self.submitted.as_ref())
    }

    /// The node and output each side shows: the shown slot's, or with the
    /// wipe on the A and B slots'.
    fn sides(&self, comp: &Comp, staged: Option<&Comp>, compare_on: Option<Id>, registry: &Registry) -> (Side, Side) {
        let slot = |comp: &Comp, s: &str| -> Side {
            let id = *comp.viewer.slots.get(s)?;
            match comp.ports(registry, id).ok()?.outputs.first() {
                Some((port, _)) => Some((id, port.clone())),
                // A node with no outputs, as a group's Output: what feeds it.
                None => {
                    let src = comp.node(id)?.inputs.values().flatten().next()?;
                    Some((src.node, src.port.clone()))
                }
            }
        };
        let shown = self.shown.to_string();
        if let Some(staged) = staged {
            // With nothing in the slot, a node the proposal changes.
            let empty = comp.viewer.slots.get(&shown).is_none_or(|id| comp.node(*id).is_none());
            if empty && let Some(id) = compare_on {
                let main = |c: &Comp| {
                    let port = c.ports(registry, id).ok()?.outputs.first()?.0.clone();
                    Some((id, port))
                };
                return (main(comp), main(staged));
            }
            return (slot(comp, &shown), slot(staged, &shown));
        }
        if let Some(p) = self.peek.as_ref().and_then(|p| p.on(comp, registry)) {
            return (p.from, None);
        }
        let w = &comp.viewer.wipe;
        if w.on { (slot(comp, &w.a), slot(comp, &w.b)) } else { (slot(comp, &shown), None) }
    }

    /// Goes to a region of the image and marks it at `frame`: where a check
    /// failed.
    pub fn look_at(&mut self, frame: f64, region: [f64; 4]) {
        self.looking = Some(region);
        self.marked = Some((frame, region));
    }

    /// What can be looked at: the images the node being edited puts
    /// together, and its result. Nothing while two are compared already.
    #[must_use]
    pub fn parts(&self, scene: &Scene<'_>) -> Vec<Part> {
        if scene.preview.is_some() || scene.comp.viewer.wipe.on {
            return Vec::new();
        }
        scene.editing.map(|id| peek::parts(scene.comp, scene.registry, id)).unwrap_or_default()
    }

    /// The slot shown, and what is in it.
    fn slot(&self, comp: &Comp) -> (u8, Option<Id>) {
        (self.shown, comp.viewer.slots.get(&self.shown.to_string()).copied())
    }

    /// Back to what is in the slot.
    pub fn stop_peek(&mut self) {
        self.picking_screen = None;
        if let Some(p) = self.peek.take() {
            self.layer = p.back;
        }
    }

    pub(crate) fn sample_source(&mut self, node: Id, comp: &Comp, registry: &Registry) {
        self.stop_peek();
        let layer = peek::parts(comp, registry, node)
            .into_iter()
            .find(|p| p.id == "in")
            .map_or_else(|| "rgba".into(), |p| p.layer);
        let back = std::mem::replace(&mut self.layer, layer.clone());
        self.peek = Some(Peek { node, part: "in".into(), slot: self.slot(comp), layer, back });
        self.picking_screen = Some(node);
    }

    /// Looks at `part` of what is being edited.
    fn look_into(&mut self, part: &Part, scene: &Scene<'_>) {
        let Some(node) = scene.editing else { return };
        self.stop_peek();
        let slot = self.slot(scene.comp);
        // The result that is viewed already needs no look.
        if part.id == peek::RESULT && slot.1 == Some(node) && self.layer == part.layer {
            return;
        }
        let back = std::mem::replace(&mut self.layer, part.layer.clone());
        self.peek = Some(Peek { node, part: part.id.clone(), slot, layer: part.layer.clone(), back });
    }

    /// Ends a look once the artist is on to something else, and keeps it on
    /// the layer the node uses.
    fn mind_peek(&mut self, scene: &Scene<'_>) {
        let Some(p) = &self.peek else { return };
        let on = self.parts(scene).into_iter().find(|q| q.id == p.part && q.from.is_some());
        match on.filter(|_| scene.editing == Some(p.node) && p.slot == self.slot(scene.comp)) {
            None => self.stop_peek(),
            Some(q) if q.layer != p.layer => {
                self.layer.clone_from(&q.layer);
                if let Some(p) = &mut self.peek {
                    p.layer = q.layer;
                }
            }
            Some(_) => {}
        }
    }

    /// The images of the node being edited, to look at one and then
    /// another.
    fn parts_bar(&mut self, ui: &mut egui::Ui, scene: &Scene<'_>) {
        let parts = self.parts(scene);
        // The picture's own settings at the right need their room.
        if parts.is_empty() || ui.available_width() < 400.0 {
            return;
        }
        let named = ui.available_width() > 820.0;
        let text: Vec<String> = parts
            .iter()
            .map(|p| {
                if named && !matches!(p.id.as_str(), peek::RESULT | "matte" | "white") && p.from.is_some() {
                    format!("{}  {}", p.label, cut(&p.name, 14))
                } else {
                    p.label.clone()
                }
            })
            .collect();
        let name: Vec<String> = parts.iter().map(|p| format!("View {}", p.label)).collect();
        let of: Vec<_> =
            (0..parts.len()).map(|i| (text[i].as_str(), name[i].as_str(), parts[i].from.is_some())).collect();
        let on = match &self.peek {
            Some(p) => parts.iter().position(|q| q.id == p.part),
            None => parts.iter().position(|q| {
                q.id == peek::RESULT && scene.editing == self.slot(scene.comp).1 && q.layer == self.layer
            }),
        };
        let pictures = self.thumbs.textures();
        let pick = crate::controls::segments(ui, &of, on, |i, r| {
            let p = &parts[i];
            r.on_hover_ui(|ui| {
                ui.set_max_width(260.0);
                let title = if p.name.is_empty() { p.label.clone() } else { format!("{} · {}", p.label, p.name) };
                ui.label(egui::RichText::new(title).family(theme::semibold()));
                let Some((node, _)) = &p.from else {
                    ui.label(format!("{}. Nothing is connected to this input.", p.role));
                    return;
                };
                // The cards' pictures are of rgba.
                if let Some(t) =
                    pictures.get(node).filter(|_| p.layer == "rgba" && !matches!(p.id.as_str(), "matte" | "white"))
                {
                    let size = Vec2::new(240.0, 240.0 * crate::thumbs::SIZE[1] as f32 / crate::thumbs::SIZE[0] as f32);
                    ui.image((*t, size));
                }
                ui.label(format!("{}, image layer {}.", p.role, p.layer));
                let text = "Click to look at it. The viewer's slot stays as it is, and nothing in the comp changes.";
                ui.label(egui::RichText::new(text).color(token::MUTED));
            })
        });
        if let Some(i) = pick {
            self.look_into(&parts[i].clone(), scene);
        }
    }

    /// The comp's edits waiting for U in Manual mode.
    #[must_use]
    pub fn waiting(&self, comp: &Comp) -> bool {
        comp.viewer.update == UpdateMode::Manual
            && self.snapshot.as_ref().is_some_and(|(_, s)| !renders_the_same(s, comp))
    }

    /// The config `spec` names, if it is loaded.
    pub(crate) fn loaded(&self, spec: &str) -> Option<&Colour> {
        self.colours.get(spec).map(|c| &**c)
    }

    pub(crate) fn colour(&mut self, spec: &str) -> Result<Arc<Colour>, String> {
        if let Some(c) = self.colours.get(spec).filter(|c| c.is_current()) {
            return Ok(Arc::clone(c));
        }
        let c = Arc::new(Colour::load(spec).map_err(|e| format!("Can't load the OCIO config {spec}: {e}."))?);
        self.colours.insert(spec.to_owned(), Arc::clone(&c));
        Ok(c)
    }

    /// The viewport over `size` screen pixels, in format pixels.
    fn viewport(&self, comp: &Comp, size: [u32; 2]) -> Viewport {
        let f = &comp.settings.format;
        let fit =
            Viewport { zoom: self.viewport_fit(comp, size), ..Viewport::fit(f.width, f.height, size[0], size[1]) };
        Viewport { zoom: self.zoom.unwrap_or(fit.zoom), centre: self.centre.unwrap_or(fit.centre), ..fit }
    }

    /// Draws the viewer in `ui`'s space and returns what it asks of the app.
    pub fn ui(&mut self, ui: &mut egui::Ui, scene: &Scene<'_>) -> Asks {
        self.mind_peek(scene);
        let mut asks = Asks::default();
        let bar = egui::Frame::new().fill(token::SURFACE_1).inner_margin(egui::Margin::symmetric(8, 5));
        let top = egui::Panel::top("viewer slots").frame(bar).show_separator_line(false);
        top.show(ui, |ui| self.top_bar(ui, scene, &mut asks));
        let bottom = egui::Panel::bottom("viewer bar").frame(bar).show_separator_line(false);
        bottom.show(ui, |ui| self.transport(ui, scene, &mut asks));
        let mut rect = ui.available_rect_before_wrap();
        let scope_rect = if self.scopes.open {
            let mut area = rect;
            if rect.width() >= 655. || rect.height() < 415. {
                let w = (rect.width() * 0.36).clamp(285., 540.).min(rect.width() * 0.56);
                area.min.x = area.max.x - w;
                rect.max.x = area.min.x - 2.;
            } else {
                area.min.y = area.max.y - (rect.height() * 0.46).min(320.);
                rect.max.y = area.min.y - 2.;
            }
            Some(area)
        } else {
            self.scopes.clear();
            None
        };
        // A selected Roto's tools have a strip of their own.
        let roto =
            scene.selection.last().and_then(|id| scene.comp.node(*id)).is_some_and(|n| n.ty.is("protostar.roto"));
        self.roto.strip = (roto && rect.height() > 90.0).then(|| {
            let (strip, rest) = rect.split_top_bottom_at_y(rect.min.y + self.roto.height());
            rect = rest;
            strip
        });
        // Match the transport above, which shows the last completed UI
        // pass. Workers can finish several more frames during image().
        let ready = self.preparing.as_ref().map_or(0, |p| p.ready);
        self.image(ui, rect, scene, &mut asks);
        self.roto_strip(ui, scene, &mut asks);
        self.preparation_bar(ui, rect, ready, scene.checking_media, &mut asks);
        if let Some(area) = scope_rect {
            ui.painter().rect_filled(area, 0., token::SURFACE_1);
            let mut panel = ui.new_child(egui::UiBuilder::new().max_rect(area.shrink(8.)).id_salt("scopes panel"));
            panel.set_clip_rect(area.intersect(ui.clip_rect()));
            self.scopes.ui(&mut panel);
            rect = rect.union(area);
        }
        ui.advance_cursor_after_rect(rect);
        asks
    }

    /// The top row: what is in the slots, each a tab, and at the right how
    /// the picture is shown.
    fn top_bar(&mut self, ui: &mut egui::Ui, scene: &Scene<'_>, asks: &mut Asks) {
        ui.horizontal(|ui| {
            for n in [1u8, 2, 3, 4, 5, 6, 7, 8, 9, 0] {
                let s = n.to_string();
                let node = scene.comp.viewer.slots.get(&s).and_then(|id| scene.comp.node(*id));
                let shown = !scene.comp.viewer.wipe.on && self.shown == n && self.peek.is_none();
                let Some(nd) = node else { continue };
                let text = egui::RichText::new(format!("{s}  {}", nd.name));
                let text = text.color(if shown { token::TEXT } else { token::MUTED });
                let r = ui.selectable_label(shown, text).on_hover_text(format!(
                    "Slot {s}. Press {s} with a node selected to put it here, or with none to show this."
                ));
                if r.clicked() {
                    self.stop_peek();
                    self.shown = n;
                }
            }
            self.parts_bar(ui, scene);
            // What is edited, when that isn't what is seen.
            let seen = scene.comp.viewer.slots.get(&self.shown.to_string());
            let editing = scene.editing.filter(|id| Some(id) != seen && seen.is_some() && scene.preview.is_none());
            if let Some(n) = editing.and_then(|id| scene.comp.node(id)).filter(|_| ui.available_width() > 330.0) {
                ui.label(egui::RichText::new("Editing").color(token::MUTED));
                let name = egui::Button::new(egui::RichText::new(&n.name).color(token::ACCENT)).truncate();
                let r = ui.scope(|ui| {
                    ui.set_max_width(140.0);
                    ui.add(name.frame_when_inactive(false))
                });
                let what = seen.and_then(|id| scene.comp.node(*id)).map_or("", |n| n.name.as_str());
                let tip = format!("The picture is {what}; Properties has {}. Click to view it here.", n.name);
                if r.inner.on_hover_text(tip).clicked() {
                    asks.panel.extend(scene.editing.map(Ask::View));
                }
            }
            let w = &scene.comp.viewer.wipe;
            if let Some(p) = &scene.preview {
                ui.label(egui::RichText::new(format!("Preview: the comp | {}", p.label)).color(token::STAGED));
            } else if w.on {
                ui.label(egui::RichText::new(format!("Wipe {} | {}", w.a, w.b)).color(token::ACCENT));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.options(ui, scene, asks);
                if ui.available_width() > 175. {
                    ui.toggle_value(&mut self.scopes.open, "Scopes")
                        .on_hover_text("Waveform, RGB parade, histogram and vectorscope for the visible image.");
                }
                self.view_menu(ui, scene, asks);
                // What is not as usual, so a picture that looks odd says why.
                let mut odd = Vec::new();
                if self.layer != "rgba" {
                    odd.push(self.layer.clone());
                }
                if self.channels != ChannelKey::Rgb {
                    odd.push(self.channels.name().to_owned());
                }
                if self.exposure != 0.0 {
                    odd.push(format!("{:+.2} stops", self.exposure));
                }
                if self.gamma != 1.0 {
                    odd.push(format!("gamma {:.2}", self.gamma));
                }
                if self.proxy != Proxy::Full {
                    odd.push(format!("{} proxy", proxy_label(self.proxy)));
                }
                if !odd.is_empty() {
                    ui.label(egui::RichText::new(odd.join(" · ")).color(token::MUTED));
                }
            });
        });
    }

    /// The menu of how the picture is shown: its layer and channels,
    /// exposure and gamma, proxy, when it updates, display and view.
    fn options(&mut self, ui: &mut egui::Ui, scene: &Scene<'_>, asks: &mut Asks) {
        /// A row of the menu: its label, defined on hover, then its control.
        fn row(ui: &mut egui::Ui, label: &str, means: &str, add: impl FnOnce(&mut egui::Ui, egui::Id)) {
            ui.horizontal(|ui| {
                let text = egui::RichText::new(label).color(token::MUTED);
                let l = theme::label_cell(ui, text, 76.0);
                let id = l.id;
                l.on_hover_text(means);
                add(ui, id);
            });
        }
        let button = egui::Button::new("View options").frame_when_inactive(false);
        let keep =
            egui::containers::menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        egui::containers::menu::MenuButton::from_button(button).config(keep).ui(ui, |ui| {
            ui.set_min_width(290.0);
            ui.checkbox(&mut self.scopes.open, "Show scopes");
            let mut layers = self.layers.clone();
            if !layers.contains(&self.layer) {
                layers.insert(0, self.layer.clone());
            }
            row(ui, "Layer", "Which of the image's layers shows, such as depth or a light.", |ui, _| {
                ui.menu_button(self.layer.clone(), |ui| {
                    for l in layers {
                        if ui.selectable_label(self.layer == l, &l).clicked() {
                            self.layer = l;
                        }
                    }
                });
            });
            row(ui, "Channels", "All together, or one as grey. The keys R, G, B, A and L do the same.", |ui, _| {
                for c in [
                    ChannelKey::Rgb,
                    ChannelKey::Red,
                    ChannelKey::Green,
                    ChannelKey::Blue,
                    ChannelKey::Alpha,
                    ChannelKey::Luma,
                ] {
                    if ui.selectable_label(self.channels == c, c.letter()).on_hover_text(c.name()).clicked() {
                        self.channels = c;
                    }
                }
            });
            row(ui, "Exposure", "Brightens the view in stops. The comp isn't changed.", |ui, id| {
                ui.add(egui::DragValue::new(&mut self.exposure).speed(0.05).range(-16.0..=16.0).suffix(" stops"))
                    .labelled_by(id);
                if self.exposure != 0.0 && ui.button("Reset").accessible_name("Reset exposure").clicked() {
                    self.exposure = 0.0;
                }
            });
            row(ui, "Gamma", "Bends the view's middle tones. The comp isn't changed.", |ui, id| {
                ui.add(egui::DragValue::new(&mut self.gamma).speed(0.01).range(0.1..=4.0)).labelled_by(id);
                if self.gamma != 1.0 && ui.button("Reset").accessible_name("Reset gamma").clicked() {
                    self.gamma = 1.0;
                }
            });
            row(ui, "Proxy", "Renders at a half or a quarter of the size, to play and tune faster.", |ui, _| {
                for p in [Proxy::Full, Proxy::Half, Proxy::Quarter] {
                    ui.selectable_value(&mut self.proxy, p, proxy_label(p));
                }
            });
            let mode = scene.comp.viewer.update;
            row(ui, "Update", "Render on every change, when a drag ends, or only when U is pressed.", |ui, _| {
                for m in [UpdateMode::Auto, UpdateMode::OnRelease, UpdateMode::Manual] {
                    if ui.selectable_label(m == mode, update_label(m)).clicked() && m != mode {
                        asks.commands.push(json!({"cmd": "viewer.set_update", "mode": m}));
                    }
                }
            });
            let Some(c) = self.colours.get(&scene.comp.settings.colour.config).cloned() else { return };
            let (display, _) = self.screen(&c);
            row(ui, "Display", "The screen the colours are made for.", |ui, _| {
                ui.menu_button(display.clone(), |ui| {
                    for d in c.displays() {
                        if ui.selectable_label(d == display, &d).clicked() {
                            self.display = d;
                            self.view.clear();
                        }
                    }
                });
            });
        });
    }

    /// The display and view to draw through: the ones picked, when this
    /// comp's config has them, or the config's.
    fn screen(&self, c: &Colour) -> (String, String) {
        let display = if c.displays().contains(&self.display) { self.display.clone() } else { c.default_display() };
        let view = if c.views(&display).contains(&self.view) { self.view.clone() } else { c.default_view(&display) };
        (display, view)
    }

    pub(crate) fn reload_lut(&mut self) {
        self.lut.bypass = false;
        self.lut.reload();
    }

    /// The view transform, on the bar where it can't be missed.
    fn view_menu(&mut self, ui: &mut egui::Ui, scene: &Scene<'_>, asks: &mut Asks) {
        let Some(c) = self.colours.get(&scene.comp.settings.colour.config).cloned() else { return };
        let (display, view) = self.screen(&c);
        self.lut.sync(scene.comp, scene.generation, &c, ui.ctx());
        let lut = scene.comp.settings.colour.display_lut.as_ref();
        let shown = match lut {
            Some(_) if self.lut.problem().is_some() => egui::RichText::new("LUT unavailable").color(token::WARN),
            Some(l) if self.lut.active() => {
                let name = l.path.rsplit(['/', '\\']).next().unwrap_or(&l.path);
                egui::RichText::new(format!("LUT · {name}")).color(token::STAGED)
            }
            Some(_) => egui::RichText::new(format!("LUT off · {view}")).color(token::MUTED),
            None => egui::RichText::new(&view).color(token::MUTED),
        };
        let button = egui::Button::new(shown).frame_when_inactive(false).truncate();
        let (r, _) = egui::containers::menu::MenuButton::from_button(button).ui(ui, |ui| {
            if let Some(l) = lut {
                if let Some(error) = self.lut.problem() {
                    ui.set_max_width(335.);
                    ui.add(egui::Label::new(egui::RichText::new(error).color(token::WARN)).wrap())
                        .on_hover_text(&l.path);
                }
                let label = if self.lut.bypass { "Use display LUT" } else { "Bypass LUT" };
                if ui.button(label).on_hover_text("Viewer only. Write settings stay the same.").clicked() {
                    self.lut.bypass = !self.lut.bypass;
                }
                if ui.button("Reload LUT").on_hover_text(&l.path).clicked() {
                    self.reload_lut();
                }
            }
            if ui
                .button("Load display LUT…")
                .on_hover_text("Choose a .cube file. Set its input and interpolation in Comp properties.")
                .clicked()
            {
                asks.panel.push(Ask::BrowseLut);
            }
            ui.separator();
            for v in c.views(&display) {
                if ui.selectable_label(!self.lut.active() && v == view, &v).on_hover_text(view_means(&v)).clicked() {
                    self.lut.bypass = lut.is_some();
                    self.view = v;
                }
            }
        });
        r.on_hover_text(if let Some(error) = self.lut.problem() {
            error.to_owned()
        } else if let Some(l) = lut.filter(|_| self.lut.active()) {
            format!("{}\nDisplay LUT replaces the view. Click for bypass and reload.", l.path)
        } else {
            format!("The view transform, from scene light to {display}. {}", view_means(&view))
        })
        .accessible_name("View transform");
    }

    #[allow(clippy::too_many_lines)]
    fn image(&mut self, ui: &mut egui::Ui, rect: ERect, scene: &Scene<'_>, asks: &mut Asks) {
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let size = [(rect.width() * ppp).round().max(1.0) as u32, (rect.height() * ppp).round().max(1.0) as u32];
        self.size = size;
        self.image_rect = Some(rect);
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, token::BG);

        // The comp to render, by the update mode.
        let gen_rev = (scene.generation, scene.rev);
        let follow = match scene.comp.viewer.update {
            UpdateMode::Auto => true,
            UpdateMode::OnRelease => !scene.dragging,
            UpdateMode::Manual => false,
        };
        let new_session = self.snapshot.as_ref().is_none_or(|((g, _), _)| *g != scene.generation);
        let stale = follow && self.same != Some(gen_rev) && self.snapshot.as_ref().is_some_and(|(k, _)| *k != gen_rev);
        if stale && self.snapshot.as_ref().is_some_and(|(_, s)| renders_the_same(s, scene.comp)) {
            // A node moved, or a slot changed: nothing to render again.
            self.same = Some(gen_rev);
        } else if self.refresh || new_session || stale {
            self.snapshot = Some((gen_rev, Arc::new(scene.comp.clone())));
            self.refresh = false;
        }
        let staged_key = scene.preview.as_ref().map(|p| (p.id.to_owned(), p.rev));
        if self.staged.as_ref().map(|(k, _)| k) != staged_key.as_ref() {
            self.staged = staged_key.clone().zip(scene.preview.as_ref().map(|p| Arc::new(p.staged.clone())));
        }
        let Some((snap_key, snap)) = self.snapshot.clone() else { return };
        if let Some([x0, y0, x1, y1]) = self.looking.take() {
            // The region fills a third of the viewer, never past 8 to 1.
            let fit = self.viewport_fit(scene.comp, size);
            let of = |a: f64, b: f64, side: u32| side as f32 / 3.0 / (b - a).max(1.0) as f32;
            self.zoom = Some(of(x0, x1, size[0]).min(of(y0, y1, size[1])).clamp(fit, fit.max(8.0)));
            self.centre = Some([((x0 + x1) / 2.0) as f32, ((y0 + y1) / 2.0) as f32]);
        }
        if self.marked.is_some_and(|(f, _)| f != scene.frame) {
            self.marked = None;
        }

        // Input: drag pans, the wheel zooms about the pointer, Ctrl+drag
        // probes a box, hovering probes a pixel; the wipe's line drags.
        let response = ui.interact(rect, ui.scope_id().with("viewer image"), Sense::click_and_drag());
        let vp = self.viewport(scene.comp, size);
        // Over the image, whether or not an overlay's handle is too.
        let over = ui.rect_contains_pointer(rect);
        let left = PointerButton::Primary;
        let to_image = |p: Pos2, vp: &Viewport| -> [f32; 2] {
            let s = 1.0 / vp.zoom;
            [
                vp.centre[0] + ((p.x - rect.min.x) * ppp - size[0] as f32 / 2.0) * s,
                vp.centre[1] + ((p.y - rect.min.y) * ppp - size[1] as f32 / 2.0) * s,
            ]
        };
        let to_screen = |x: f32, y: f32, vp: &Viewport| -> Pos2 {
            pos2(
                rect.min.x + ((x - vp.centre[0]) * vp.zoom + size[0] as f32 / 2.0) / ppp,
                rect.min.y + ((y - vp.centre[1]) * vp.zoom + size[1] as f32 / 2.0) / ppp,
            )
        };
        let format = scene.comp.settings.format;
        let mut wipe = scene.comp.viewer.wipe.clone();
        let previewing = scene.preview.is_some();
        if previewing {
            (wipe.on, wipe.position) = (true, self.preview_at);
        }
        let wipe_x = to_screen(wipe.position as f32 * format.width as f32, 0.0, &vp).x;
        let ctrl = ui.input(|i| i.modifiers.command);
        if response.drag_started_by(left) {
            // Where it was pressed: by now the pointer is past the line.
            let at = ui.input(|i| i.pointer.press_origin()).or(response.interact_pointer_pos()).unwrap_or_default();
            let knob = previewing && (at - pos2(wipe_x, rect.center().y)).length() < 16.0;
            if wipe.on && ((at.x - wipe_x).abs() < 6.0 || knob) {
                self.wipe_drag = true;
                if !previewing {
                    asks.commands.push(json!({"cmd": "txn.begin", "label": "Move the wipe"}));
                }
            } else if ctrl {
                let p = to_image(at, &vp);
                self.probe_from = Some([p[0].floor() as i32, p[1].floor() as i32]);
            }
        }
        if response.dragged_by(left) {
            let d = response.drag_delta();
            if self.wipe_drag {
                if let Some(p) = response.interact_pointer_pos() {
                    let x = f64::from((to_image(p, &vp)[0] / format.width.max(1) as f32).clamp(0.0, 1.0));
                    if previewing {
                        self.preview_at = x;
                    } else {
                        asks.commands.push(json!({"cmd": "viewer.set_wipe", "a": wipe.a, "b": wipe.b, "on": true,
                            "position": x}));
                    }
                }
            } else if self.probe_from.is_none() && d != Vec2::ZERO {
                let c = vp.centre;
                self.centre = Some([c[0] - d.x * ppp / vp.zoom, c[1] - d.y * ppp / vp.zoom]);
                self.zoom = Some(vp.zoom);
            }
        }
        let (middle, by) = ui.input(|i| (i.pointer.middle_down(), i.pointer.delta()));
        if over && middle && by != Vec2::ZERO {
            // The middle button pans, whatever is under it.
            self.centre = Some([vp.centre[0] - by.x * ppp / vp.zoom, vp.centre[1] - by.y * ppp / vp.zoom]);
            self.zoom = Some(vp.zoom);
        }
        if response.drag_stopped() {
            if self.wipe_drag {
                self.wipe_drag = false;
                if scene.dragging {
                    asks.commands.push(json!({"cmd": "txn.commit"}));
                }
            }
            if let (Some(from), Some(p)) = (self.probe_from.take(), response.interact_pointer_pos()) {
                let q = to_image(p, &vp);
                let to = [q[0].floor() as i32, q[1].floor() as i32];
                let b = [from[0].min(to[0]), from[1].min(to[1]), from[0].max(to[0]) + 1, from[1].max(to[1]) + 1];
                self.ask_sample(scene, json!(b), true, asks);
                self.probe_box = Some((self.sides(scene.comp, None, None, scene.registry).0, scene.frame));
            }
        }
        if self.probe_box.is_some() {
            let shown = (self.sides(scene.comp, None, None, scene.registry).0, scene.frame);
            if response.clicked() || self.probe_box.as_ref() != Some(&shown) {
                self.probe_box = None;
            }
        }
        let pointer = ui.input(|i| i.pointer.latest_pos());
        if over {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0
                && let Some(p) = pointer
            {
                // Zoom about the pointer: the image point under it stays.
                let before = to_image(p, &vp);
                let fit = self.viewport_fit(scene.comp, size);
                let zoom = (vp.zoom * (scroll / 400.0).exp()).clamp(fit / 8.0, 64.0);
                let s = 1.0 / zoom;
                let off =
                    [(p.x - rect.min.x) * ppp - size[0] as f32 / 2.0, (p.y - rect.min.y) * ppp - size[1] as f32 / 2.0];
                self.zoom = Some(zoom);
                self.centre = Some([before[0] - off[0] * s, before[1] - off[1] * s]);
            }
            // Not while playing: a sample is a render of its own.
            if let Some(p) = pointer
                && self.probe_from.is_none()
                && self.probe_box.is_none()
                && !self.grain.picking()
                && scene.playing.is_none()
                && !ui.input(|i| i.pointer.any_down())
            {
                let q = to_image(p, &vp);
                let at = [q[0].floor() as i32, q[1].floor() as i32];
                let inside = at[0] >= 0 && at[1] >= 0 && at[0] < format.width as i32 && at[1] < format.height as i32;
                let same = self.probe.as_ref().is_some_and(|pr| pr.at == at && pr.layer == self.layer);
                if inside && !same && ui.input(|i| i.pointer.is_still()) {
                    self.ask_sample(scene, json!([at]), false, asks);
                }
            }
        }
        if let Some(id) = self.picking_screen {
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) || response.secondary_clicked() {
                self.stop_peek();
            } else {
                response.clone().on_hover_cursor(egui::CursorIcon::Crosshair);
                painter.text(
                    rect.center_top() + egui::vec2(0.0, 10.0),
                    egui::Align2::CENTER_TOP,
                    if scene.comp.node(id).is_some_and(|n| n.ty.is("protostar.hue-correct")) {
                        "Pick the hue on the source · Esc to cancel"
                    } else {
                        "Pick the screen on the source · Esc to cancel"
                    },
                    egui::FontId::proportional(14.0),
                    token::ACCENT,
                );
                if response.clicked()
                    && scene.playing.is_none()
                    && let Some(p) = response.interact_pointer_pos()
                {
                    let [x, y] = to_image(p, &vp).map(|f| f.floor() as i32);
                    if x >= 0
                        && y >= 0
                        && x < format.width as i32
                        && y < format.height as i32
                        && let Some(src) = crate::images::connected(scene.comp, id, "in")
                    {
                        asks.sample = Some(json!({"cmd":"frame.sample","node":src.port.0,"port":src.port.1,
                            "frame":scene.frame,"layers":[self.layer],"points":[[x,y]]}));
                        asks.sample_for = Some(id);
                        self.stop_peek();
                    }
                }
            }
        }
        if response.double_clicked() {
            self.zoom = None;
            self.centre = None;
        }
        let vp = self.viewport(scene.comp, size);

        // Ask for a render if the view or the comp changed.
        let staged = self.staged.as_ref().map(|(_, c)| Arc::clone(c));
        let (a, b) = self.sides(scene.comp, staged.as_deref(), scene.compare_on, scene.registry);
        // In Fit the viewer's letterbox changes on every resize. Give it a
        // stable envelope, including overscan. The planner intersects this
        // with each frame's actual data window before it requests any tiles.
        // Very wide/tall panes must still cover every visible pixel.
        let visible = vp.at(self.proxy).region();
        let region = if self.zoom.is_none() && self.centre.is_none() {
            let f = self.proxy.format(format);
            Rect::size(f.width, f.height).expand(f.width as i32, f.height as i32).union(&visible)
        } else {
            visible
        };
        let key = Key {
            comp: snap_key,
            staged: staged_key,
            a: a.clone(),
            b: b.clone(),
            frame: scene.frame,
            region,
            layer: self.layer.clone(),
            proxy: self.proxy,
        };
        // The key of everything but the frame: what played frames are kept by.
        let still = Key { frame: 0.0, ..key.clone() };
        held(&self.played).set_budget(self.room.bytes());
        self.fill_range(&key, &still, [&snap, staged.as_ref().unwrap_or(&snap)], scene, asks);
        let mut frame = scene.frame;
        if let Some(playing) = scene.playing {
            self.idle = None;
            frame = self.play(&ctx, playing, &still, [&snap, staged.as_ref().unwrap_or(&snap)], scene, asks);
            self.submitted = Some(Key { frame, ..key });
        } else if self.submitted.as_ref() != Some(&key)
            && let Some(f) = self.already(&still, &key)
        {
            self.error = None;
            self.current = Some(f);
            self.submitted = Some(key);
        } else if self.submitted.as_ref() != Some(&key) {
            match self.colour(&snap.settings.colour.config) {
                Ok(colour) => {
                    let b = Arc::clone(staged.as_ref().unwrap_or(&snap));
                    self.submit(key, [Arc::clone(&snap), b], scene.registry, colour);
                }
                Err(e) => self.error = Some(e),
            }
        }
        if scene.playing.is_none() {
            self.player.stop();
            self.look_ahead(&ctx, &still, [&snap, staged.as_ref().unwrap_or(&snap)], scene);
        }
        self.kept = held(&self.played).frames(&still);
        if scene.playing.is_none() && self.kept.is_empty() && !self.player.filling() && self.preparing.is_none() {
            // Frames of what is no longer shown hold their textures for nothing.
            held(&self.played).clear();
        }
        if let Some((_, done)) = self.worker.take().filter(|_| scene.playing.is_none()) {
            match done {
                Ok(f) => {
                    self.error = None;
                    self.current = Some(f);
                }
                Err(e) => self.error = Some(e),
            }
        }

        // Draw the last good frame as the viewport shows it now.
        self.ensure_targets(size, wipe.on);
        let frame_proxy = self.current.as_ref().map_or(self.proxy, |f| f.key.proxy);
        let dvp = vp.at(frame_proxy);
        let look = self.look();
        let colour = self.colours.get(&snap.settings.colour.config).cloned();
        let full = ERect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let mut lut_error = false;
        let mut drew = [false, false];
        // Taken out while drawing, as drawing makes view passes.
        let current = self.current.take();
        if let (Some(f), Some(colour)) = (&current, colour) {
            if let Some(img) = f.a.as_ref().or(f.b.as_ref())
                && self.layers != img.available_layers
            {
                self.layers.clone_from(&img.available_layers);
            }
            for (side, img) in [(0, &f.a), (1, &f.b)] {
                let Some(img) = img else { continue };
                let Some(layer) = img
                    .info
                    .layer(&self.layer)
                    .map(|l| l.name.clone())
                    .or_else(|| if img.info.layers.is_empty() { Some(self.layer.clone()) } else { None })
                else {
                    continue;
                };
                let pass = if self.lut.active() {
                    match self.lut.pass(scene.comp, &colour, &img.info.colour_space, &self.exec) {
                        Ok(pass) => pass,
                        Err(_) => {
                            lut_error = true;
                            continue;
                        }
                    }
                } else {
                    match self.pass(&colour, &img.info.colour_space) {
                        Ok(key) => &self.passes[&key],
                        Err(e) => {
                            self.error = Some(e);
                            continue;
                        }
                    }
                };
                let look = Self::with_luma(look, &colour, &img.info.colour_space);
                let Some(t) = &self.targets[side] else { continue };
                if let Err(e) = self.exec.draw(img, &layer, pass, look, &dvp, &t.image) {
                    self.error = Some(e.to_string());
                    continue;
                }
                drew[side] = true;
                if side == 0 && self.scopes.open {
                    let weights = if self.scopes.display {
                        scopes::REC709
                    } else {
                        let luma = Look { channels: Channels::Luma(scopes::REC709), ..look };
                        match Self::with_luma(luma, &colour, &img.info.colour_space).channels {
                            Channels::Luma(w) if w.iter().all(|v| v.is_finite() && *v < 1.) => w,
                            _ => scopes::REC709,
                        }
                    };
                    let display = self.scopes.display;
                    let signal = scopes::Signal {
                        viewport: dvp,
                        display: display.then_some((pass.serial(), look)),
                        layer: layer.clone(),
                        space: img.info.colour_space.clone(),
                        weights,
                        lut: display && scene.comp.settings.colour.display_lut.is_some() && !self.lut.bypass,
                        side_a: wipe.on,
                        source: f.key.a.clone(),
                        generation: f.key.comp.0,
                    };
                    self.scopes.update(&ctx, &self.exec, f, signal, |sampler| {
                        sampler.start(&self.exec, img, &layer, &dvp, &t.image, display)
                    });
                }
            }
        }
        if !drew[0] && self.scopes.open {
            self.scopes.clear();
        }
        self.current = current;
        if drew[0]
            && let Some(t) = &self.targets[0]
        {
            painter.image(t.texture, rect, full, Color32::WHITE);
        }
        if wipe.on
            && drew[1]
            && let Some(t) = &self.targets[1]
        {
            let x = wipe_x.clamp(rect.min.x, rect.max.x);
            let u = (x - rect.min.x) / rect.width();
            painter.image(
                t.texture,
                ERect::from_min_max(pos2(x, rect.min.y), rect.max),
                ERect::from_min_max(pos2(u, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }

        // The windows: the format outlined, the data window dashed when it
        // differs. Then the wipe's line.
        let fr =
            ERect::from_min_max(to_screen(0.0, 0.0, &vp), to_screen(format.width as f32, format.height as f32, &vp));
        painter.rect_stroke(fr, 0.0, Stroke::new(1.0, token::MUTED), egui::StrokeKind::Outside);
        if let Some(img) = self.current.as_ref().and_then(|f| f.a.as_ref()) {
            let k = self.current.as_ref().map_or(Proxy::Full, |f| f.key.proxy).factor();
            let dw = img.info.data_window;
            let full_rect = [0, 0, (format.width as i32).div_euclid(k), (format.height as i32).div_euclid(k)];
            if !dw.is_empty() && [dw.x0, dw.y0, dw.x1, dw.y1] != full_rect {
                let k = k as f32;
                let r = ERect::from_min_max(
                    to_screen(dw.x0 as f32 * k, dw.y0 as f32 * k, &vp),
                    to_screen(dw.x1 as f32 * k, dw.y1 as f32 * k, &vp),
                );
                dashed_rect(&painter, r, Stroke::new(1.0, token::MUTED));
            }
        }
        if wipe.on {
            let x = wipe_x;
            let ink = if previewing { token::STAGED } else { token::ACCENT };
            painter.line_segment([pos2(x, rect.min.y), pos2(x, rect.max.y)], Stroke::new(2.0, ink));
            let c = pos2(x, rect.center().y);
            if previewing {
                // A knob to take hold of, and which side is which.
                painter.circle(c, 13.0, ink, Stroke::new(1.0, token::BG));
                for s in [-1.0, 1.0] {
                    let tip = c + Vec2::new(s * 7.5, 0.0);
                    let pts = vec![tip + Vec2::new(-s * 4.0, -4.0), tip, tip + Vec2::new(-s * 4.0, 4.0)];
                    painter.add(egui::Shape::line(pts, Stroke::new(1.8, token::BG)));
                }
                let tag = |text: &str, left: bool| {
                    let font = egui::FontId::new(12.0, theme::semibold());
                    let g = painter.layout_no_wrap(text.to_owned(), font, token::TEXT);
                    let top = fr.intersect(rect);
                    let w = g.size().x + 16.0;
                    let at = if left {
                        top.left_top() + Vec2::new(10.0, 10.0)
                    } else {
                        top.right_top() + Vec2::new(-10.0 - w, 10.0)
                    };
                    let r = ERect::from_min_size(at, Vec2::new(w, 24.0));
                    // Not over the other side's picture.
                    if if left { r.max.x < x } else { r.min.x > x } {
                        painter.rect_filled(r, 5.0, Color32::from_black_alpha(190));
                        painter.galley(r.center() - g.size() / 2.0, g, token::TEXT);
                    }
                };
                tag("Before", true);
                tag("Proposal", false);
            } else {
                painter.circle_filled(c, 5.0, ink);
            }
        }

        if let Some((_, [x0, y0, x1, y1])) = self.marked {
            let r = ERect::from_min_max(to_screen(x0 as f32, y0 as f32, &vp), to_screen(x1 as f32, y1 as f32, &vp));
            painter.rect_stroke(r.expand(3.0), 2.0, Stroke::new(1.5, token::WARN), egui::StrokeKind::Outside);
        }

        // The probe's box, as it is dragged and while its mean is held.
        let dragged = self.probe_from.zip(pointer).map(|([x, y], p)| {
            let q = to_image(p, &vp);
            ERect::from_two_pos(to_screen(x as f32, y as f32, &vp), to_screen(q[0], q[1], &vp))
        });
        let held = self.probe.as_ref().filter(|_| self.probe_box.is_some()).and_then(|p| match *p.at.as_slice() {
            [x0, y0, x1, y1] => {
                Some(ERect::from_min_max(to_screen(x0 as f32, y0 as f32, &vp), to_screen(x1 as f32, y1 as f32, &vp)))
            }
            _ => None,
        });
        if let Some(r) = dragged.or(held) {
            painter.rect_stroke(r, 0.0, Stroke::new(3.0, Color32::from_black_alpha(110)), egui::StrokeKind::Middle);
            painter.rect_stroke(r, 0.0, Stroke::new(1.0, token::TEXT), egui::StrokeKind::Middle);
        }

        let view = View { rect, ppp, vp };
        self.view_at = Some(view);
        if self.grain.picking() {
            let problem = if wipe.on || self.peek.is_some() {
                Some("Show a single Viewer slot before sampling.")
            } else if a.is_none() {
                Some("Choose a Viewer slot with a plate.")
            } else if self.waiting(scene.comp) {
                Some("Press U to update the image first.")
            } else if self.error.is_some() || !drew[0] || !self.settled() || scene.dragging {
                Some("Waiting for the current frame…")
            } else {
                None
            };
            if let Some(area) = self.grain.point(ui, &view, &response, problem)
                && let (Some(source), Some(colour)) =
                    (a.clone(), self.colours.get(&snap.settings.colour.config).cloned())
            {
                let with = crate::images::With {
                    engine: Arc::clone(&self.engine),
                    registry: Arc::clone(scene.registry),
                    colour,
                };
                self.grain.start(&ctx, with, snap.clone(), scene.rev, frame, source, self.layer.clone(), area);
            }
        } else {
            self.overlay(ui, &painter, &view, scene, frame, (snap_key, &snap), asks);
        }

        if (ui.rect_contains_pointer(rect) || held.is_some()) && scene.playing.is_none() {
            self.reading(&painter, rect);
        }

        // Feedback: the progress line, the Manual outline, errors and
        // empty slots.
        if self.worker.busy() {
            painter.line_segment(
                [pos2(rect.min.x, rect.max.y - 1.0), pos2(rect.max.x, rect.max.y - 1.0)],
                Stroke::new(2.0, token::ACCENT),
            );
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        if self.waiting(scene.comp) {
            painter.rect_stroke(rect.shrink(1.0), 0.0, Stroke::new(2.0, token::WARN), egui::StrokeKind::Inside);
            painter.text(
                rect.right_top() + Vec2::new(-10.0, 8.0),
                egui::Align2::RIGHT_TOP,
                "Manual · U to update",
                egui::FontId::proportional(theme::UI_SIZE),
                token::WARN,
            );
        }
        let message = if lut_error {
            Some(("Display LUT unavailable\nOpen the LUT menu to reload or bypass.".to_owned(), token::ERROR))
        } else if let Some(e) = &self.error {
            Some((e.clone(), token::ERROR))
        } else if a.is_none() && !wipe.on {
            Some(("Nothing to show yet. Click the eye on a node, or select it and press 1.".to_owned(), token::MUTED))
        } else if previewing && b.is_none() {
            Some(("Nothing in the viewer to compare. Click the eye on a node.".to_owned(), token::MUTED))
        } else if previewing && a.is_none() {
            Some(("There is nothing like it in the comp yet.".to_owned(), token::MUTED))
        } else if a.is_none() || (wipe.on && b.is_none()) {
            Some(("A wipe slot is empty.".to_owned(), token::MUTED))
        } else {
            None
        };
        if let Some((m, c)) = message {
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, m, egui::FontId::proportional(theme::UI_SIZE), c);
        }
    }

    /// The zoom that shows the whole format, with a little air round it so
    /// its edges and the handles on them are clear of the pane's.
    fn viewport_fit(&self, comp: &Comp, size: [u32; 2]) -> f32 {
        let f = &comp.settings.format;
        Viewport::fit(f.width, f.height, size[0], size[1]).zoom * 0.95
    }

    fn look(&self) -> Look {
        let channels = match self.channels {
            ChannelKey::Rgb if self.peek.as_ref().is_some_and(|p| p.part == "white") => Channels::OverWhite,
            ChannelKey::Rgb => Channels::Rgb,
            ChannelKey::Red => Channels::Red,
            ChannelKey::Green => Channels::Green,
            ChannelKey::Blue => Channels::Blue,
            ChannelKey::Alpha => Channels::Alpha,
            ChannelKey::Luma => Channels::Luma([0.2126, 0.7152, 0.0722]),
        };
        Look {
            exposure: self.exposure,
            gamma: self.gamma,
            channels,
            surround: Some(theme::display_rgb(token::BG)),
            alpha: false,
        }
    }

    /// The view pass for an image in `space` through the display and view,
    /// made once; returns its key in `passes`.
    fn pass(&mut self, colour: &Colour, space: &str) -> Result<(String, String, String), String> {
        let (d, v) = self.screen(colour);
        let key = (format!("{}/{space}", colour.spec()), d.clone(), v.clone());
        if !self.passes.contains_key(&key) {
            let t = colour.view(space, &d, &v).map_err(|e| e.to_string())?;
            let pass = self.exec.view_pass(&t).map_err(|e| e.to_string())?;
            self.passes.insert(key.clone(), pass);
        }
        Ok(key)
    }

    /// Luminance in the image's own space's weights: its primaries' shares
    /// of Rec. 709 luminance, as Despill's.
    fn with_luma(mut look: Look, colour: &Colour, space: &str) -> Look {
        if let Channels::Luma(_) = look.channels
            && let Ok(t) = colour.convert(space, "lin_rec709")
        {
            const REC709: [f32; 3] = [0.2126, 0.7152, 0.0722];
            look.channels = Channels::Luma(std::array::from_fn(|i| {
                let mut p = [0.0, 0.0, 0.0, 1.0];
                p[i] = 1.0;
                t.apply_rgba(&mut p);
                REC709[0] * p[0] + REC709[1] * p[1] + REC709[2] * p[2]
            }));
        }
        look
    }

    fn ask_sample(&mut self, scene: &Scene<'_>, at: Json, is_box: bool, asks: &mut Asks) {
        let (a, _) = self.sides(scene.comp, None, None, scene.registry);
        let Some((node, port)) = a else { return };
        let mut q = json!({"cmd": "frame.sample", "node": node, "port": port, "frame": scene.frame,
            "layers": [self.layer]});
        if is_box {
            q["box"] = at;
        } else {
            q["points"] = at;
        }
        asks.sample = Some(q);
    }

    /// Takes the probe's answer from `frame.sample`'s result.
    pub fn probed(&mut self, query: &Json, result: &Json) {
        let at: Vec<i32> = query
            .get("box")
            .or_else(|| query["points"].get(0))
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        let layer = self.layer.clone();
        let entry = &result["layers"][&layer];
        let values = entry["box"]
            .get("mean")
            .or_else(|| entry["points"].get(0).and_then(|p| p.get("value")))
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        self.probe = Some(Probe { at, layer, values });
    }

    /// Renders `key`, its A side from the first comp and B from the second.
    fn submit(&mut self, key: Key, comps: [Arc<Comp>; 2], registry: &Arc<Registry>, colour: Arc<Colour>) {
        let render = self.renderer(comps, registry, colour);
        let k = key.clone();
        self.worker.submit(move |stop: &Stop| render(&k, stop));
        self.submitted = Some(key);
    }

    /// What renders a key's two sides, the A side from the first comp and B
    /// from the second, on whatever thread.
    fn renderer(
        &self,
        comps: [Arc<Comp>; 2],
        registry: &Arc<Registry>,
        colour: Arc<Colour>,
    ) -> impl Fn(&Key, &Stop) -> Job + Send + Sync + 'static + use<> {
        let (engine, exec, registry) = (Arc::clone(&self.engine), Arc::clone(&self.exec), Arc::clone(registry));
        move |k: &Key, stop: &Stop| -> Job {
            let layer = k.layer.as_str();
            let layers = [layer];
            let render = |side: &Side, comp: &Comp| -> Result<Option<GpuImage>, String> {
                let Some((node, port)) = side else { return Ok(None) };
                let req = Request {
                    comp,
                    registry: &registry,
                    colour: &colour,
                    node: *node,
                    output: port,
                    frame: k.frame,
                    region: Some(k.region),
                    layers: Some(&layers),
                    stop: Some(stop),
                    proxy: k.proxy,
                };
                exec.render_on_gpu(&engine, &req).map(Some).map_err(|e| e.to_string())
            };
            let a = render(&k.a, &comps[0])?;
            let b = render(&k.b, &comps[1])?;
            Ok(Arc::new(Frame { key: k.clone(), a, b }))
        }
    }

    /// The frame `key` asks for, when it is shown or held already.
    fn already(&self, still: &Key, key: &Key) -> Option<Arc<Frame>> {
        if let Some(f) = self.current.as_ref().filter(|f| f.key == *key) {
            return Some(Arc::clone(f));
        }
        if key.frame.fract() != 0.0 {
            return None;
        }
        held(&self.played).get(still, key.frame as i64)
    }

    /// What renders a frame of `still` and keeps it, or finds it kept.
    fn job(
        &self,
        still: &Key,
        comps: [&Arc<Comp>; 2],
        registry: &Arc<Registry>,
        colour: Arc<Colour>,
    ) -> impl FnOnce() -> FrameJob<Job> + use<> {
        held(&self.played).start(still.clone());
        let render = self.renderer(comps.map(Arc::clone), registry, colour);
        let (played, k) = (Arc::clone(&self.played), still.clone());
        move || -> FrameJob<Job> {
            Arc::new(move |frame, stop: &Stop| {
                if let Some(f) = held(&played).get(&k, frame) {
                    return Ok(f);
                }
                let f = render(&Key { frame: frame as f64, ..k.clone() }, stop)?;
                let mut cache = held(&played);
                if !stop.is_stopped() {
                    cache.put(&k, frame, Arc::clone(&f), f.bytes());
                }
                Ok(f)
            })
        }
    }

    /// Prepare a single window for forward playback. It uses the normal
    /// render queue and the same cache budget as Play and Cache the range.
    fn look_ahead(&mut self, ctx: &egui::Context, still: &Key, comps: [&Arc<Comp>; 2], scene: &Scene<'_>) {
        let [first, last] = scene.range;
        let at = scene.frame as i64;
        if !self.room.look_ahead
            || scene.dragging
            || self.preparing.is_some()
            || scene.comp.viewer.update != UpdateMode::Auto
            || first >= last
            || !(first..=last).contains(&at)
            || scene.frame.fract() != 0.0
            || self.player.filling()
            || self.error.is_some()
            || (still.a.is_none() && still.b.is_none())
        {
            self.player.stop_priming();
            self.idle = None;
            return;
        }
        let key = Key { frame: scene.frame, ..still.clone() };
        if !self.idle.as_ref().is_some_and(|(k, r, _)| *k == key && *r == scene.range) {
            self.player.stop_priming();
            self.idle = Some((key, scene.range, Some(Instant::now() + IDLE_DELAY)));
        }
        let Some((_, _, Some(due))) = &self.idle else {
            if held(&self.played).room().1 {
                self.player.stop_priming();
            }
            return;
        };
        let wait = due.saturating_duration_since(Instant::now());
        if !wait.is_zero() || !self.settled() {
            ctx.request_repaint_after(wait.max(GRACE));
            return;
        }
        if let Some((_, _, deadline)) = &mut self.idle {
            *deadline = None;
        }
        let Some(f) = &self.current else { return };
        let playing = Playing { first, last, step: 1 };
        {
            let mut cache = held(&self.played);
            cache.start(still.clone());
            cache.put(still, at, Arc::clone(f), f.bytes());
            let (used, full) = cache.room();
            let mut next = at;
            let missing = (0..AHEAD.min((last - first) as usize))
                .filter(|_| {
                    next = playing.next(next);
                    cache.get(still, next).is_none()
                })
                .count();
            if full || missing == 0 || missing.saturating_mul(f.bytes()) > self.room.bytes().saturating_sub(used) {
                return;
            }
        }
        if let Ok(colour) = self.colour(&comps[0].settings.colour.config) {
            let job = self.job(still, comps, scene.registry, colour)();
            self.player.prime(still.clone(), playing, at, job);
        }
    }

    /// Drain the ordered queue even during playback. The playhead can then
    /// read from the cache while the workers continue at the first gap.
    fn fill_range(&mut self, key: &Key, still: &Key, comps: [&Arc<Comp>; 2], scene: &Scene<'_>, asks: &mut Asks) {
        if self.preparing.as_ref().is_some_and(|p| p.start != *key || p.range != scene.range || scene.dragging) {
            self.cancel_preparation();
        }
        if self.fill == Some(Fill::Range) && self.player.filling() {
            self.disarm_preparation();
            self.player.stop_filling();
            return;
        }
        let error = &mut self.error;
        let played = &self.played;
        self.player.go_on(still, |done| match done {
            Ok(_) => !held(played).room().1,
            Err(e) => {
                *error = Some(e);
                false
            }
        });

        let from = scene.frame.round() as i64;
        match self.fill.take() {
            Some(Fill::Range) => self.preparing = None,
            Some(Fill::PlayWhenReady) => {
                if (still.a.is_none() && still.b.is_none()) || scene.dragging {
                    return;
                }
                self.player.stop_filling();
                self.player.stop_priming();
                let mut cache = held(&self.played);
                cache.start(still.clone());
                if let Some(f) = self.current.as_ref().filter(|f| f.key == *key) {
                    cache.put(still, from, Arc::clone(f), f.bytes());
                }
                self.preparing = Some(Preparation {
                    start: key.clone(),
                    range: scene.range,
                    lead: None,
                    ready: 0,
                    seconds: None,
                    limited: false,
                });
            }
            None if self.preparing.is_none() => return,
            None => {}
        }

        if let Some(prep) = &mut self.preparing {
            if self.error.is_some() {
                self.cancel_preparation();
                return;
            }
            let (total, count) = prep.progress(&held(&self.played), still, self.room.bytes());
            if prep.limited {
                self.player.stop_filling();
                // A larger budget can resume preparation. Don't count time
                // spent waiting for it against the rendering speed.
                prep.lead = None;
                return;
            }
            if scene.checking_media {
                // Exclude network or disk latency from the render speed estimate.
                return;
            }
            let [n, d] = scene.comp.settings.fps;
            let fps = f64::from(n) / f64::from(d.max(1));
            let now = Instant::now();
            let lead = prep.lead.get_or_insert_with(|| Lead::new(now, total));
            let (goal, rate) = lead.target(now, total, count, fps);
            prep.seconds = rate.map(|speed| goal.saturating_sub(prep.ready) as f64 / speed);
            if prep.ready >= goal {
                if asks.panel.is_empty() && asks.commands.is_empty() {
                    self.preparing = None;
                    asks.panel.push(Ask::Act(Action::Play));
                }
                return;
            }
            if self.player.filling() {
                return;
            }
        }

        let [first, last] = scene.range;
        let playing = Playing { first, last, step: 1 };
        match self.colour(&comps[0].settings.colour.config) {
            Ok(colour) => {
                let job = self.job(still, comps, scene.registry, colour)();
                self.player.fill(still.clone(), playing, from, job);
            }
            Err(e) => {
                self.cancel_preparation();
                self.error = Some(e);
            }
        }
    }

    /// Floating above the ruler so neither the visible region nor the
    /// cache key changes when preparation starts or finishes.
    fn preparation_bar(&mut self, ui: &mut egui::Ui, rect: ERect, ready: usize, checking: bool, asks: &mut Asks) {
        let Some(prep) = &self.preparing else { return };
        let total = prep.range[1] - prep.range[0] + 1;
        let text = if prep.limited {
            "Cache too small · Shorten the range or try a smaller proxy".to_owned()
        } else if checking {
            "Checking media…".to_owned()
        } else {
            let wait = match prep.seconds {
                Some(t) if t < 1.0 => "starting soon".to_owned(),
                Some(t) => format!("about {:.0} s left", t.ceil()),
                None => "estimating…".to_owned(),
            };
            format!("{ready}/{total} ready · {wait}")
        };
        let width = (rect.width() - 16.0).clamp(1.0, 544.0);
        let stacked = width < if prep.limited { 530.0 } else { 406.0 };
        let height = if stacked { 64.0 } else { 40.0 };
        let area = ERect::from_center_size(
            rect.center_bottom() - egui::vec2(0.0, 8.0 + height / 2.0),
            egui::vec2(width, height),
        );
        let p = ui.painter_at(rect);
        p.rect_filled(area, 6.0, token::WINDOW);
        p.rect_stroke(area, 6.0, Stroke::new(1.0, token::LINE), egui::StrokeKind::Inside);
        let ratio = ready as f32 / total.max(1) as f32;
        let track = area.shrink2(egui::vec2(8.0, 3.0));
        p.hline(track.x_range(), track.bottom(), Stroke::new(2.0, token::RAIL));
        let ink = if prep.limited { token::WARN } else { token::OK };
        p.hline(track.left()..=track.left() + track.width() * ratio, track.bottom(), Stroke::new(2.0, ink));
        let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(area.shrink(8.0)).id_salt("play when ready"));
        bar.set_clip_rect(rect.intersect(ui.clip_rect()));
        let label = |ui: &mut egui::Ui| {
            let t = egui::RichText::new(&text).color(if prep.limited { token::WARN } else { token::TEXT });
            ui.add(egui::Label::new(t).truncate()).on_hover_text(&text);
        };
        if stacked {
            label(&mut bar);
        }
        let (mut cancel, mut play) = (false, false);
        bar.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            cancel = ui.button("Cancel").on_hover_text("Keep prepared frames and stay paused (Esc)").clicked();
            play = ui.button("Play now").on_hover_text("Start immediately (P)").clicked();
            if !stacked {
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), label);
            }
        });
        if cancel {
            self.cancel_preparation();
        } else if play {
            asks.panel.push(Ask::Act(Action::Play));
        }
    }

    /// Plays: shows the next frame once it is due and ready, and returns
    /// the frame now shown.
    fn play(
        &mut self,
        ctx: &egui::Context,
        playing: Playing,
        still: &Key,
        comps: [&Arc<Comp>; 2],
        scene: &Scene<'_>,
        asks: &mut Asks,
    ) -> f64 {
        let at = scene.frame.round() as i64;
        let colour = match self.colour(&comps[0].settings.colour.config) {
            Ok(c) => c,
            Err(e) => {
                self.error = Some(e);
                asks.panel.push(Ask::Act(Action::Play));
                return scene.frame;
            }
        };
        let job = self.job(still, comps, scene.registry, colour);
        let [n, d] = scene.comp.settings.fps;
        self.player.play(still.clone(), playing, at, f64::from(n) / f64::from(d.max(1)), job);
        match self.player.turn(at, |next| held(&self.played).get(still, next).map(Ok)) {
            Ok((f, Ok(image))) => {
                self.error = None;
                self.current = Some(image);
                asks.panel.push(Ask::Frame(f as f64));
                // The ruler, the fields and the timeline move with it.
                ctx.request_repaint();
                f as f64
            }
            Ok((_, Err(e))) => {
                self.error = Some(e);
                asks.panel.push(Ask::Act(Action::Play));
                scene.frame
            }
            Err(wait) => {
                ctx.request_repaint_after(wait);
                scene.frame
            }
        }
    }

    /// A selected Roto's tools, which are there without an image too.
    fn roto_strip(&mut self, ui: &mut egui::Ui, scene: &Scene<'_>, asks: &mut Asks) {
        let Some((node, n)) = scene.selection.last().and_then(|id| Some((*id, scene.comp.node(*id)?))) else { return };
        let Some(value) = n.params.get("shapes").filter(|_| self.roto.strip.is_some()) else { return };
        let on = RotoScene { node, name: &n.name, value, frame: scene.frame, editable: scene.playing.is_none() };
        let seen = self.slot(scene.comp).1.is_some();
        asks.panel.extend(self.roto.tools(ui, &on, seen));
    }

    /// The selected node's overlay: a Roto's shapes, a Transform's box, or
    /// a CornerPin's, Shape's or Text's handles.
    #[allow(clippy::too_many_arguments)]
    fn overlay(
        &mut self,
        ui: &mut egui::Ui,
        painter: &egui::Painter,
        view: &View,
        scene: &Scene<'_>,
        frame: f64,
        (snap_key, snap): ((u64, u64), &Comp),
        asks: &mut Asks,
    ) {
        let selected = scene.selection.last().and_then(|id| Some((*id, scene.comp.node(*id)?)));
        let editable = scene.playing.is_none();
        let text_target = selected.filter(|(_, n)| {
            n.ty.is("protostar.text")
                && !n.disabled
                && editable
                && !scene.comp.viewer.wipe.on
                && scene.preview.is_none()
                && self.peek.is_none()
        });
        if let Some((id, _)) = text_target
            && let Some(output) = self.slot(scene.comp).1
            && let Ok(colour) = self.colour(&scene.comp.settings.colour.config)
        {
            asks.panel.extend(self.text_handles.show(ui, view, scene, &colour, id, output));
        } else {
            self.text_handles.cancel();
        }
        let Some((id, node)) = selected else { return };
        match node.ty.id.as_str() {
            "protostar.tracker-2d"
            | "protostar.planar-tracker"
            | "protostar.clone-paint"
            | "protostar.lens-distortion"
                if !node.disabled
                    && self.slot(scene.comp).1 == Some(id)
                    && !scene.comp.viewer.wipe.on
                    && self.peek.is_none() =>
            {
                let ready = self.current.as_ref().is_some_and(|f| {
                    self.submitted.as_ref() == Some(&f.key) && f.a.is_some() && f.key.staged.is_none()
                });
                let key = (snap_key, id, frame);
                let size = match self.box_size {
                    Some((k, s)) if k == key => s,
                    _ => {
                        let s = self.input_size(snap, id, frame, scene.registry);
                        self.box_size = Some((key, s));
                        s
                    }
                };
                let on = PinScene { id, node, frame, size, editable: editable && ready };
                if node.ty.is("protostar.lens-distortion") {
                    if on.editable {
                        crate::lens::guides(ui, painter, view, id, size);
                    }
                } else if node.ty.is("protostar.clone-paint") {
                    asks.panel.extend(crate::paint::overlay(ui, painter, view, &on));
                } else {
                    asks.panel.extend(crate::tracker::overlay(ui, painter, view, &on));
                }
            }
            "protostar.text"
                if node.params.get("guides").and_then(|v| v.at(frame)).is_some_and(|p| p.as_bool() == Some(true)) =>
            {
                let f = scene.comp.settings.format;
                let at = |p: f64| view.to_screen([p * f64::from(f.width), p * f64::from(f.height)]);
                dashed_rect(painter, ERect::from_min_max(at(0.1), at(0.9)), Stroke::new(1.0, token::ACCENT));
            }
            "protostar.roto" => {
                let Some(value) = node.params.get("shapes") else { return };
                let on = RotoScene { node: id, name: &node.name, value, frame, editable };
                asks.panel.extend(self.roto.show(ui, painter, view, &on));
            }
            "protostar.transform" => {
                let key = (snap_key, id, frame);
                let size = match self.box_size {
                    Some((k, s)) if k == key => s,
                    _ => {
                        let s = self.input_size(snap, id, frame, scene.registry);
                        self.box_size = Some((key, s));
                        s
                    }
                };
                let on = BoxScene { id, node, frame, size, editable };
                asks.panel.extend(self.handles.show(ui, painter, view, &on));
            }
            "protostar.crop" => {
                // In resize mode the image origin has moved. Adjust the box
                // in input space before switching to the smaller canvas.
                if node.params.get("mode").and_then(|p| p.at(frame)).is_some_and(|p| p.as_str() == Some("resize")) {
                    return;
                }
                let size = self.input_size(scene.comp, id, frame, scene.registry);
                let on = PinScene { id, node, frame, size, editable };
                asks.panel.extend(self.pins.show(ui, painter, view, &on));
            }
            "protostar.corner-pin" | "protostar.shape" => {
                let f = scene.comp.settings.format;
                let size = [f64::from(f.width), f64::from(f.height)];
                let on = PinScene { id, node, frame, size, editable };
                asks.panel.extend(self.pins.show(ui, painter, view, &on));
            }
            _ => {}
        }
    }

    /// The size of the frame that `id`'s first input gives, or the comp's
    /// when it can't say.
    fn input_size(&mut self, comp: &Comp, id: Id, frame: f64, registry: &Registry) -> [f64; 2] {
        let format = comp.settings.format;
        let of = |f: protostar_graph::comp::Format| [f64::from(f.width), f64::from(f.height)];
        let Some(node) = comp.node(id) else { return of(format) };
        let Some(Some(src)) = node.inputs.get("in") else { return of(format) };
        let Ok(colour) = self.colour(&comp.settings.colour.config) else { return of(format) };
        let req = Request {
            comp,
            registry,
            colour: &colour,
            node: src.node,
            output: &src.port,
            frame: frame - node.time.map_or(0.0, |t| t.offset as f64),
            region: None,
            layers: None,
            stop: None,
            proxy: Proxy::Full,
        };
        self.engine.info(&req).map_or(of(format), |i| of(i.format))
    }

    /// Pictures the next of `wanted` that has none, or an old one, while
    /// nothing else renders.
    pub fn picture(&mut self, scene: &Scene<'_>, wanted: &[Id]) {
        if scene.playing.is_some() || self.worker.busy() {
            return;
        }
        let Some((snap_key, snap)) = self.snapshot.clone() else { return };
        self.draw_pictures(false, (snap_key, scene.frame.to_bits()), &snap, scene.registry, wanted);
    }

    /// Pictures the footage picker's lines, each a Read in `comp`; `serial`
    /// tells one folder's from another's.
    pub fn picture_files(&mut self, serial: u64, comp: &Arc<Comp>, registry: &Arc<Registry>, wanted: &[Id]) {
        self.draw_pictures(true, ((serial, 0), 0), comp, registry, wanted);
    }

    /// Draws the picture just rendered, and asks for the next: the cards',
    /// or the footage picker's.
    fn draw_pictures(
        &mut self,
        files: bool,
        (snap_key, frame): ((u64, u64), u64),
        comp: &Arc<Comp>,
        registry: &Arc<Registry>,
        wanted: &[Id],
    ) {
        let Ok(colour) = self.colour(&comp.settings.colour.config) else { return };
        let done = if files { self.files.take() } else { self.thumbs.take() };
        if let Some((id, key, image)) = done
            && let Some(layer) = image.info.layer("rgba").or(image.info.layers.first()).map(|l| l.name.clone())
        {
            match self.pass(&colour, &image.info.colour_space) {
                Ok(pass) => {
                    let pass = &self.passes[&pass];
                    let thumbs = if files { &mut self.files } else { &mut self.thumbs };
                    if let Err(e) = thumbs.draw(&self.exec, &self.render_state, id, key, &image, &layer, pass) {
                        self.error = Some(e);
                    }
                }
                Err(e) => self.error = Some(e),
            }
        }
        let (display, view) = self.screen(&colour);
        let look = format!("{display}/{view}");
        let (engine, exec) = (Arc::clone(&self.engine), Arc::clone(&self.exec));
        let thumbs = if files { &mut self.files } else { &mut self.thumbs };
        thumbs.ask(&self.render_state, (snap_key, frame, look), comp, registry, &colour, wanted, engine, exec);
    }

    /// Lets the nodes' pictures go, freeing what they hold on the GPU.
    pub fn forget_pictures(&mut self) {
        self.thumbs.clear(&self.render_state);
    }

    /// Lets the footage picker's pictures go.
    pub fn forget_files(&mut self) {
        self.grain.arm(None);
        self.files.clear(&self.render_state);
    }

    fn ensure_targets(&mut self, size: [u32; 2], wipe: bool) {
        for side in 0..if wipe { 2 } else { 1 } {
            if self.targets[side].as_ref().is_some_and(|t| [t.image.width, t.image.height] == size) {
                continue;
            }
            let image = self.exec.viewer_image(size[0], size[1]);
            let view = image.texture.create_view(&wgpu::TextureViewDescriptor::default());
            let mut renderer = self.render_state.renderer.write();
            let texture = match self.targets[side].take() {
                Some(t) => {
                    renderer.update_egui_texture_from_wgpu_texture(
                        &self.render_state.device,
                        &view,
                        wgpu::FilterMode::Nearest,
                        t.texture,
                    );
                    t.texture
                }
                None => renderer.register_native_texture(&self.render_state.device, &view, wgpu::FilterMode::Nearest),
            };
            self.targets[side] = Some(Target { image, texture });
        }
    }

    /// Reads back what the viewer drew on `side`, 0 (A) or 1 (B), rows
    /// from the top: for tests.
    ///
    /// # Errors
    /// When nothing is drawn yet, or the GPU refuses.
    pub fn read_back(&self, side: usize) -> Result<(u32, u32, Vec<[u8; 4]>), String> {
        let t = self.targets.get(side).and_then(Option::as_ref).ok_or("nothing drawn")?;
        self.exec.wait().map_err(|e| e.to_string())?;
        let px = self.exec.read_viewer(&t.image).map_err(|e| e.to_string())?;
        Ok((t.image.width, t.image.height, px))
    }

    /// One row: the play controls, the frame, the ruler, the range and the
    /// rate.
    fn transport(&mut self, ui: &mut egui::Ui, scene: &Scene<'_>, asks: &mut Asks) {
        let f = scene.comp.settings.frames;
        ui.horizontal(|ui| {
            ui.set_min_height(32.0);
            ui.spacing_mut().item_spacing.x = 5.0;
            let [first, last] = scene.range;
            let step = scene.playing.map(|p| p.step);
            let mut button = |ui: &mut egui::Ui, icon: Icon, name: &str, hint: &str, ask: Ask| {
                if icon_button(ui, icon, name).on_hover_text(hint).clicked() {
                    asks.panel.push(ask);
                }
            };
            button(ui, Icon::First, "First frame", "To the start of the range", Ask::Frame(first as f64));
            let (icon, name) = if step == Some(-1) { (Icon::Stop, "Stop") } else { (Icon::Back, "Play backwards") };
            button(ui, icon, name, "Play backwards (Shift+P)", Ask::Act(Action::PlayBack));
            let (icon, name) = if step == Some(1) { (Icon::Stop, "Stop") } else { (Icon::Play, "Play") };
            button(ui, icon, name, "Play (P) · Play when ready (Ctrl+P)", Ask::Act(Action::Play));
            button(ui, Icon::Last, "Last frame", "To the end of the range", Ask::Frame(last as f64));
            // A number box as wide as the widest frame, so the ruler after it
            // holds still while the frame changes: digits differ in width.
            let digits = f.first.to_string().len().max(f.last.to_string().len()).max(4);
            let number = |ui: &mut egui::Ui, label: &str, v: f64, range: [i64; 2], hint: &str| -> Option<f64> {
                let font = ui.style().override_font_id.clone().unwrap_or_else(|| egui::TextStyle::Button.resolve(ui.style()));
                let widest = (0..10)
                    .map(|d| ui.painter().layout_no_wrap(d.to_string().repeat(digits), font.clone(), token::TEXT).size().x)
                    .fold(0.0, f32::max);
                let size = egui::vec2(widest + 2.0 * ui.spacing().button_padding.x + 4.0, ui.spacing().interact_size.y);
                let mut x = v;
                let d = egui::DragValue::new(&mut x).speed(0.2).range(range[0] as f64..=range[1] as f64);
                let d = d.max_decimals(0).update_while_editing(false);
                let r = ui.add_sized(size, d).accessible_name(label).on_hover_text(hint);
                (r.changed() && x.round() != v).then(|| x.round())
            };
            // The numbers are fields, as Properties' are.
            let w = &mut ui.visuals_mut().widgets;
            for w in [&mut w.inactive, &mut w.hovered] {
                (w.weak_bg_fill, w.bg_fill) = (token::FIELD, token::FIELD);
                w.corner_radius = egui::CornerRadius::same(crate::controls::CORNER);
            }
            ui.visuals_mut().widgets.hovered.bg_stroke = Stroke::new(1.0, token::FIELD_HOVER);
            ui.add_space(4.0);
            ui.scope(|ui| {
                ui.style_mut().override_font_id = Some(egui::FontId::new(15.0, theme::semibold()));
                let hint = "The frame. ← and → step; Shift goes to the next key.";
                if let Some(v) = number(ui, "Frame", scene.frame, [f.first, f.last], hint) {
                    asks.panel.push(Ask::Frame(v));
                }
            });
            ui.add_space(4.0);

            let wide = ui.available_width() > if scene.ruled { 200.0 } else { 420.0 };
            let tail = if wide { 216.0 } else { 0.0 };
            // The cache says as much as leaves the ruler room.
            let cached = self.cached(scene.range);
            let (now, left) = (self.room.now(), ui.available_width() - tail);
            let says = [(crate::cache::Says::All, 480.0), (crate::cache::Says::Count, 260.0)]
                .into_iter()
                .find(|(s, ruler)| s.width(ui, cached.of, now) + if scene.ruled { 20.0 } else { *ruler } <= left)
                .map_or(crate::cache::Says::Mark, |(s, _)| s);
            let tail = tail + says.width(ui, cached.of, now) + 10.0;
            let (rect, _) =
                ui.allocate_exact_size(egui::vec2((ui.available_width() - tail).max(if scene.ruled { 0.0 } else { 60.0 }), RULER), Sense::hover());
            let marks = marks_of(scene.comp, scene.selection);
            let on = RulerScene {
                axis: Axis::over(rect.x_range(), f.first, f.last),
                first: f.first,
                last: f.last,
                range: scene.range,
                frame: scene.frame,
                marks: &marks,
                kept: &self.kept,
            };
            if !scene.ruled {
                asks.panel.extend(self.ruler.ui(ui, rect, "Ruler", &on));
            }
            match crate::cache::readout(ui, &cached, says, &mut self.room) {
                Some(crate::cache::Do::PlayWhenReady) => asks.panel.push(Ask::Act(Action::PlayWhenReady)),
                Some(crate::cache::Do::Range) => asks.panel.push(Ask::Act(Action::CacheRange)),
                Some(crate::cache::Do::Clear) => asks.panel.push(Ask::Act(Action::ClearCache)),
                None => {}
            }
            if !wide {
                return;
            }
            ui.style_mut().override_font_id = Some(theme::mono());
            // What each is, drawn: the field beside it has the name.
            let what = |ui: &mut egui::Ui, text: &str| {
                let g = ui.painter().layout_no_wrap(text.to_owned(), egui::FontId::proportional(12.0), token::MUTED);
                let (at, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                ui.painter().galley(at.min, g, token::MUTED);
            };
            what(ui, "In");
            if let Some(v) = number(ui, "In", first as f64, [f.first, last], "Play from here. I sets it at the playhead.")
            {
                asks.panel.push(Ask::Range([v as i64, last]));
            }
            what(ui, "Out");
            if let Some(v) = number(ui, "Out", last as f64, [first, f.last], "Play to here. O sets it at the playhead.") {
                asks.panel.push(Ask::Range([first, v as i64]));
            }
            let [n, d] = scene.comp.settings.fps;
            let fps = f64::from(n) / f64::from(d.max(1));
            let want = crate::fields::show_number(fps, 3);
            match self.player.rate() {
                Some(r) => {
                    let slow = r < fps * 0.97;
                    let hint = format!(
                        "Playing at {r:.1} of {want} frames a second. Every frame is shown. A frame that isn't rendered \
                         in time holds the one before it; the green line marks those held, which play at full speed."
                    );
                    let text = egui::RichText::new(format!("{r:.1} fps"));
                    ui.label(text.color(if slow { token::WARN } else { token::MUTED })).on_hover_text(hint);
                }
                None => {
                    ui.label(egui::RichText::new(format!("{want} fps")).color(token::MUTED));
                }
            }
        });
    }

    /// What the probe reads, over the picture's lower left.
    fn reading(&self, painter: &egui::Painter, rect: ERect) {
        let Some(p) = &self.probe else { return };
        let at = match p.at.as_slice() {
            [x, y] => format!("{x}, {y}"),
            [x0, y0, x1, y1] => format!("mean {x0}, {y0} to {x1}, {y1}"),
            _ => String::new(),
        };
        let values: Vec<String> = p.values.iter().map(|v| format!("{v:.4}")).collect();
        let text = painter.layout_no_wrap(format!("{at}   {}", values.join("  ")), theme::mono(), token::TEXT);
        let r = ERect::from_min_size(
            rect.left_bottom() + Vec2::new(8.0, -text.size().y - 16.0),
            text.size() + Vec2::new(16.0, 8.0),
        );
        painter.rect_filled(r, 6.0, Color32::from_black_alpha(170));
        painter.galley(r.min + Vec2::new(8.0, 4.0), text, token::TEXT);
    }
}

/// `name`, cut to `most` letters.
fn cut(name: &str, most: usize) -> String {
    if name.chars().count() <= most { name.to_owned() } else { name.chars().take(most - 1).chain(['…']).collect() }
}

/// A play control's picture.
#[derive(Clone, Copy, PartialEq)]
enum Icon {
    First,
    Back,
    Play,
    Last,
    Stop,
}

fn icon_button(ui: &mut egui::Ui, icon: Icon, name: &str) -> egui::Response {
    let big = matches!(name, "Play") || icon == Icon::Stop;
    let side = if big { 30.0 } else { 24.0 };
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let p = ui.painter();
    // Play is the one that stands out.
    let colour = if big {
        p.circle_filled(rect.center(), side / 2.0, if r.hovered() { Color32::WHITE } else { token::TEXT });
        token::BG
    } else {
        if r.hovered() {
            p.rect_filled(rect, 6.0, token::SURFACE_2);
        }
        if r.hovered() { token::TEXT } else { token::MUTED }
    };
    let c = rect.center();
    let tri = |dx: f32, way: f32| {
        let at = |x: f32, y: f32| c + Vec2::new(dx + x * way, y);
        egui::Shape::convex_polygon(vec![at(-4.0, -5.0), at(5.0, 0.0), at(-4.0, 5.0)], colour, Stroke::NONE)
    };
    let bar = |dx: f32| ERect::from_center_size(c + Vec2::new(dx, 0.0), Vec2::new(2.0, 10.0));
    match icon {
        Icon::Play => {
            p.add(tri(0.0, 1.0));
        }
        Icon::Back => {
            p.add(tri(0.0, -1.0));
        }
        Icon::First => {
            p.add(tri(1.0, -1.0));
            p.rect_filled(bar(-6.0), 0.0, colour);
        }
        Icon::Last => {
            p.add(tri(-1.0, 1.0));
            p.rect_filled(bar(6.0), 0.0, colour);
        }
        Icon::Stop => {
            p.rect_filled(ERect::from_center_size(c, Vec2::splat(9.0)), 1.0, colour);
        }
    }
    r
}

/// Whether two comps render the same pixels from every node: everything but
/// where nodes sit and what backdrops say.
fn renders_the_same(a: &Comp, b: &Comp) -> bool {
    fn graphs(a: &Graph, b: &Graph) -> bool {
        a.nodes.len() == b.nodes.len()
            && a.nodes.iter().zip(&b.nodes).all(|((ia, a), (ib, b))| {
                ia == ib
                    && a.name == b.name
                    && a.ty == b.ty
                    && a.disabled == b.disabled
                    && a.time == b.time
                    && a.inputs == b.inputs
                    && a.params == b.params
                    && match (&a.graph, &b.graph) {
                        (Some(a), Some(b)) => graphs(a, b),
                        (None, None) => true,
                        _ => false,
                    }
            })
    }
    // A display-only edit can redraw the current images and keep the
    // scene-linear playback cache. All other settings retain their effect.
    let same_settings = if a.settings.colour.display_lut == b.settings.colour.display_lut {
        a.settings == b.settings
    } else {
        let mut previous = a.settings.clone();
        previous.colour.display_lut.clone_from(&b.settings.colour.display_lut);
        previous == b.settings
    };
    same_settings && graphs(&a.graph, &b.graph)
}

fn view_means(view: &str) -> &'static str {
    match view {
        "Un-tone-mapped" => "Only the display's encoding, as ACEScg is usually viewed in Nuke and Houdini.",
        "Raw" => "The numbers as they are, with no transform.",
        v if v.starts_with("ACES") => "The ACES output transform: highlights roll off, as on a finished film.",
        v if v.starts_with("Video") => "The colours as measured, for video that is already graded.",
        _ => "A view of the OCIO config.",
    }
}

pub fn proxy_label(p: Proxy) -> &'static str {
    match p {
        Proxy::Full => "Full",
        Proxy::Half => "½",
        Proxy::Quarter => "¼",
    }
}

pub fn update_label(m: UpdateMode) -> &'static str {
    match m {
        UpdateMode::Auto => "Auto",
        UpdateMode::OnRelease => "On release",
        UpdateMode::Manual => "Manual",
    }
}

fn dashed_rect(painter: &egui::Painter, r: ERect, stroke: Stroke) {
    let pts = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    painter.extend(egui::Shape::dashed_line(&pts, stroke, 6.0, 4.0));
}
