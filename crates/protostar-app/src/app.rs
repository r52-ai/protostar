// SPDX-License-Identifier: MIT OR Apache-2.0
//! The app (ADR 0045): a session of the command layer, the shell around
//! it and the viewer.
//!
//! The app holds a [`Session`] as the CLI and the MCP server do, and every
//! edit it makes is a request through [`App::send`], with sender `ui`
//! (ADR 0004): there is no other way for it to change the comp. Panels read
//! the comp and hand back what they want done, as [`Ask`]s. What is the app's
//! own and changes no comp, it keeps itself: the selection, the frame, the
//! layout, and the viewer's look.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use egui::{Color32, RichText};
use protostar_commands::keep::Kept;
use protostar_commands::{Kind, Session, entry};
use protostar_gpu::GpuExecutor;
use protostar_graph::comp::{ColourSettings, Frames, Settings};
use protostar_graph::{Comp, Id, Interp, Level, Node, Registry, Source, UpdateMode};
use protostar_io::movie;
use serde_json::{Value as Json, json};

use crate::animate;
use crate::ask::Ask;
use crate::assistant::{Assistant, Checks, SENDER, Service};
use crate::changes::{self, Changes};
use crate::clients::Clients;
use crate::command_bar::{CommandBar, Run};
use crate::fields::Fields;
use crate::files;
use crate::footage::{self, Footage};
use crate::graph::{self, GraphScene, GraphView};
use crate::images::{self, ImageLayers};
use crate::keys::{Action, Keys};
use crate::layers::{LayersScene, LayersView};
use crate::layout::{Focus, Layout, Pane, WorkView};
use crate::picker::ScreenColour;
use crate::play::Playing;
use crate::props::{PropScene, Properties};
use crate::recipe_form::{FormOut, RecipeForm};
use crate::render::{self, Renders};
use crate::roto::Act;
use crate::roto_panel::INVERT_ALPHA;
use crate::spaces::{self, Names};
use crate::theme::{self, token};
use crate::time::{marks_of, next_key};
use crate::tracks::Arrange;
use crate::viewer::{ChannelKey, Scene, ViewerPanel};

/// How the app starts.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// A comp to open.
    pub comp: Option<PathBuf>,
    /// This machine's `layout.json`; `None` keeps the layout in memory
    /// only, as tests do.
    pub layout: Option<PathBuf>,
    /// Dedicated local proxy storage. None keeps tests and headless uses isolated.
    pub proxy_dir: Option<PathBuf>,
    /// Write `<comp>.journal` as edits are made: autosave (on by default
    /// in the app, off in tests).
    pub journal: bool,
    /// Where comps that have no name yet are kept as they change; `None`
    /// keeps none, as tests do.
    pub unsaved: Option<PathBuf>,
    /// Extra folders of recipes.
    pub recipe_paths: Vec<PathBuf>,
    /// The folder of the lesson library, with progress and drafts; `None`
    /// has the built-in lessons alone, as most tests do.
    pub lessons: Option<PathBuf>,
    /// Where the assistant's calls go and which key pays for them; none
    /// unless given.
    pub assistant: Service,
    /// The control file that tells agents on this machine where the app
    /// listens; `None` doesn't listen, as in most tests.
    pub control: Option<PathBuf>,
}

/// A message under the header: a refused command, a recovered journal.
#[derive(Clone, Debug)]
pub struct Toast {
    pub text: String,
    pub hint: Option<String>,
    pub colour: Color32,
    /// Offer to undo the edits a journal replayed on open.
    pub recovered: usize,
}

/// What a file is asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PathFor {
    Open,
    Save,
    /// A lesson file to review.
    Import,
    /// Where to write a copy of this installed lesson.
    Copy(String),
    /// Where to write the lesson being made.
    Export,
}

impl PathFor {
    fn saves(&self) -> bool {
        !matches!(self, Self::Open | Self::Import)
    }

    fn lesson(&self) -> bool {
        !matches!(self, Self::Open | Self::Save)
    }

    fn heading(&self) -> &'static str {
        match self {
            Self::Open => "Open a comp",
            Self::Save => "Save the comp as",
            Self::Import => "Import a lesson",
            Self::Copy(_) => "Export a copy of the lesson",
            Self::Export => "Export the lesson",
        }
    }
}

/// A prompt the app shows over everything.
#[derive(Clone, Debug, PartialEq)]
enum Prompt {
    /// A path to open or save as, typed (where there is no file dialog).
    Path { what: PathFor, text: String },
    /// Leave a shape that is begun, for this?
    Unfinished(Box<Next>),
    /// Applying this preset would turn off an explicit LUT bake.
    YouTube(Id),
    /// Render over files that are there?
    Replace { node: Id, first: i64, last: i64, count: usize, path: String },
}

/// What waits for a shape that is begun to be finished or dropped.
#[derive(Clone, Debug, PartialEq)]
enum Next {
    Ask(Ask),
    Act(Action),
    Run(Run),
}

/// Whether an action goes to another frame, comp or node.
fn leaves(a: Action) -> bool {
    use Action::{AddNode, Duplicate, Group, New, NextFrame, NextKey, Open, Play, PlayBack, PrevFrame, PrevKey};
    matches!(
        a,
        New | Open
            | PrevFrame
            | NextFrame
            | PrevKey
            | NextKey
            | Play
            | PlayBack
            | Action::PlayWhenReady
            | Duplicate
            | Group
            | AddNode(_)
    )
}

/// Why a request was refused.
#[derive(Clone, Debug, PartialEq)]
pub struct Refusal {
    pub text: String,
    pub hint: Option<String>,
}

impl Refusal {
    fn line(&self) -> String {
        self.hint.as_ref().map_or_else(|| self.text.clone(), |h| format!("{} {h}", self.text))
    }
}

/// A drag or a run of steps in progress: an open transaction.
#[derive(Clone, Debug, PartialEq)]
struct Gesture {
    what: String,
    /// When a run of steps ends; a drag ends with the pointer let go.
    until: Option<f64>,
    /// What a [`Ask::Redrag`] sent last that was taken.
    good: Vec<Json>,
}

/// How long after its last step a run of steps is one undo step.
const STEP_RUN: f64 = 0.8;

/// The artist's session and all the app holds about its comp, put aside
/// while a lesson is made in a session of its own (ADR 0063). Nothing done
/// there can reach it.
pub struct Desk {
    pub(crate) session: Session,
    selection: Vec<Id>,
    graph: GraphView,
    layers: LayersView,
    fields: Fields,
    props: Properties,
    form: Option<RecipeForm>,
    changeset: Option<String>,
    changes: BTreeMap<String, (u64, Changes)>,
    checked: BTreeMap<Id, (Node, Checks)>,
    checking: Option<(Json, Receiver<Json>)>,
    history_open: Option<String>,
    focus: Focus,
    frame: f64,
    frames: Frames,
    footage: Option<((Id, String), Option<Footage>)>,
    found: HashMap<Id, String>,
    found_in: String,
    range: Option<[i64; 2]>,
    lesson: Option<crate::lessons::Open>,
    learning: bool,
    done: std::collections::BTreeSet<String>,
    renders: Renders,
    /// The viewer's slot, zoom and centre.
    view: (u8, Option<f32>, Option<[f32; 2]>),
}

impl std::fmt::Debug for Desk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Desk").finish_non_exhaustive()
    }
}

pub struct App {
    pub(crate) session: Session,
    /// Bumped each time the session is replaced (New, Open).
    generation: u64,
    media: crate::media::Media,
    tracking: crate::tracker::Jobs,
    pub(crate) registry: Arc<Registry>,
    pub keys: Keys,
    pub layout: Layout,
    layout_path: Option<PathBuf>,
    pub focus: Focus,
    /// The selected nodes, the leading one last.
    pub selection: Vec<Id>,
    pub graph: GraphView,
    pub layers: LayersView,
    pub fields: Fields,
    pub props: Properties,
    /// A recipe's slots being filled in.
    pub form: Option<RecipeForm>,
    /// The change set picked to show in the graph.
    changeset: Option<String>,
    /// What each open change set changes, as of its revision.
    pub(crate) changes: BTreeMap<String, (u64, Changes)>,
    pub assistant: Assistant,
    pub clients: Clients,
    /// Each recipe group's last checks, and the group as it was then.
    pub(crate) checked: BTreeMap<Id, (Node, Checks)>,
    /// The artist's own run of checks, while it runs.
    pub(crate) checking: Option<(Json, Receiver<Json>)>,
    /// History's open entry.
    pub(crate) history_open: Option<String>,
    pub(crate) screen: Option<(ColourSettings, ScreenColour)>,
    gesture: Option<Gesture>,
    /// A field had the keyboard last frame: its Esc or Enter isn't a key
    /// of the app's.
    typing: bool,
    /// The pane the pointer was last over, which has the keys, as in Nuke;
    /// and the pass the graph was last drawn in.
    keys_pane: Option<Pane>,
    /// Where the pointer was over a menu, which is in no pane.
    over_menu: Option<egui::Pos2>,
    graph_drawn: u64,
    /// The playhead.
    pub frame: f64,
    /// The comp's frames, as of the last change.
    frames: Frames,
    /// The path the Read in the inspector has, and the frames it covers.
    pub(crate) footage: Option<((Id, String), Option<Footage>)>,
    /// The space each Read looked at so far takes its file to be in, and
    /// the colour config that says so.
    pub(crate) found: HashMap<Id, String>,
    found_in: String,
    /// The play range; `None` is the comp's frames.
    range: Option<[i64; 2]>,
    /// Playing: 1 forward, -1 backward.
    playing: Option<i64>,
    pub viewer: ViewerPanel,
    /// The layers of the images at the nodes' inputs.
    pub images: ImageLayers,
    pub bar: CommandBar,
    pub toasts: Vec<Toast>,
    /// A comp left unsaved, offered at start.
    offered: Option<Kept>,
    /// The lesson whose comp is open.
    pub lesson: Option<crate::lessons::Open>,
    /// Learn mode's column.
    pub learn: crate::learn::Learn,
    /// The lesson library's screen.
    pub library: crate::library::Library,
    /// The lesson being made, while it is.
    pub studio: Option<Box<crate::studio::Studio>>,
    prompt: Option<Prompt>,
    /// The footage picker, while it is open, and the folder last picked in.
    pub picking: Option<files::Picker>,
    pub footage_dir: Option<PathBuf>,
    pub renders: Renders,
    /// A new layout's name being typed, and why the last wasn't taken.
    pub(crate) layout_name: String,
    pub(crate) layout_trouble: Option<String>,
    /// Every request the app sent, in order: what the UI did, as commands.
    pub sent: Vec<Json>,
    /// Native file dialogs; off in tests, which type paths instead.
    pub file_dialogs: bool,
    title: String,
}

impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App")
            .field("generation", &self.generation)
            .field("selection", &self.selection)
            .finish_non_exhaustive()
    }
}

impl App {
    /// The app on eframe's renderer, which must draw with `exec`'s device
    /// (ADR 0038).
    ///
    /// # Panics
    /// When eframe isn't on wgpu, or not on `exec`'s device.
    #[must_use]
    pub fn new(cc: &eframe::CreationContext<'_>, exec: Arc<GpuExecutor>, options: Options) -> Self {
        let render_state = cc.wgpu_render_state.clone().expect("the app draws with wgpu");
        assert!(render_state.device == exec.gpu().device, "eframe must draw with the engine's device (ADR 0038)");
        theme::install(&cc.egui_ctx);
        let (reg, mut engine) = protostar_nodes::standard();
        let disk = options.proxy_dir.and_then(|p| protostar_nodes::proxy_store::ProxyStore::new(p).ok());
        if let Some(store) = &disk {
            engine.register("protostar.read@1", Arc::new(protostar_nodes::read::Read::with_proxies(store.clone())));
        }
        let engine = Arc::new(engine);
        let registry = Arc::new(reg.clone());
        let mut session = Session::new(reg);
        session.journal = options.journal;
        session.keep_unsaved_in(options.unsaved.clone());
        session.set_recipe_paths(options.recipe_paths.clone());
        session.share_renderer(Arc::clone(&engine), Some(Arc::clone(&exec)));
        session.keep_lessons_in(options.lessons.clone());
        let layout = options.layout.as_deref().map(Layout::load).unwrap_or_default();
        let mut viewer = ViewerPanel::new(&cc.egui_ctx, exec, engine, render_state);
        (viewer.display, viewer.view) = (layout.display.clone(), layout.view.clone());
        viewer.room.look_ahead = layout.look_ahead;
        viewer.room.disk = disk;
        if layout.proxy_gb != 0 {
            viewer.room.set_disk_budget(layout.proxy_gb);
        }
        if layout.cache_gb.is_finite() && layout.cache_gb > 0.0 {
            viewer.room.gb = layout.cache_gb.clamp(0.5, 256.0);
        }
        let arrange = if layout.connections { Arrange::Connections } else { Arrange::Sources };
        let mut app = Self {
            session,
            generation: 0,
            media: crate::media::Media::new(&cc.egui_ctx),
            tracking: crate::tracker::Jobs::default(),
            registry,
            keys: Keys::default(),
            layout,
            layout_path: options.layout,
            focus: Focus::None,
            selection: Vec::new(),
            graph: GraphView::default(),
            layers: LayersView::arranged_by(arrange),
            fields: Fields::default(),
            props: Properties::default(),
            form: None,
            changeset: None,
            changes: BTreeMap::new(),
            assistant: Assistant::new(options.assistant),
            clients: Clients::default(),
            checked: BTreeMap::new(),
            checking: None,
            history_open: None,
            screen: None,
            gesture: None,
            typing: false,
            keys_pane: None,
            over_menu: None,
            graph_drawn: 0,
            frame: 1001.0,
            frames: Settings::default().frames,
            footage: None,
            found: HashMap::new(),
            found_in: String::new(),
            range: None,
            playing: None,
            viewer,
            images: ImageLayers::new({
                let ctx = cc.egui_ctx.clone();
                move || ctx.request_repaint()
            }),
            bar: CommandBar::default(),
            toasts: Vec::new(),
            offered: None,
            lesson: None,
            learn: crate::learn::Learn::default(),
            library: crate::library::Library::default(),
            studio: None,
            prompt: None,
            picking: None,
            footage_dir: None,
            renders: Renders::default(),
            layout_name: String::new(),
            layout_trouble: None,
            sent: Vec::new(),
            file_dialogs: true,
            title: String::new(),
        };
        app.frame = app.session.comp().settings.frames.first as f64;
        app.refresh_learned();
        if let Some(p) = &options.control
            && let Err(e) = app.clients.listen(p, &cc.egui_ctx)
        {
            app.hint("Agents outside the app can't reach it.", &format!("It couldn't listen for them: {e}."));
        }
        if let Some(p) = &options.comp {
            app.send(json!({"cmd": "session.open", "path": p.to_string_lossy()}));
        }
        app.offered = options.unsaved.as_deref().and_then(|f| left_behind(f, &app.session.never_saved()));
        app
    }

    /// The comp as it stands.
    #[must_use]
    pub fn session(&self) -> &Session {
        &self.session
    }

    /// The artist's session: aside while a lesson is being made.
    #[must_use]
    pub fn artists(&self) -> &Session {
        self.studio.as_ref().map_or(&self.session, |s| &s.desk.session)
    }

    /// A desk with an empty comp, which is never written to a file of its
    /// own. It shares the renderer and the lesson library.
    pub(crate) fn fresh_desk(&self) -> Desk {
        let mut session = Session::new((*self.registry).clone());
        session.journal = false;
        let (engine, exec) = self.viewer.engine();
        session.share_renderer(engine, Some(exec));
        session.keep_lessons_of(&self.session);
        let frames = session.comp().settings.frames;
        Desk {
            session,
            selection: Vec::new(),
            graph: GraphView::default(),
            layers: LayersView::arranged_by(self.layers.arrange),
            fields: Fields::default(),
            props: Properties::default(),
            form: None,
            changeset: None,
            changes: BTreeMap::new(),
            checked: BTreeMap::new(),
            checking: None,
            history_open: None,
            focus: Focus::None,
            frame: frames.first as f64,
            frames,
            footage: None,
            found: HashMap::new(),
            found_in: String::new(),
            range: None,
            lesson: None,
            learning: false,
            done: std::collections::BTreeSet::new(),
            renders: Renders::default(),
            view: (1, None, None),
        }
    }

    /// Puts the desk in use aside, and takes the other up.
    pub(crate) fn swap_desk(&mut self, d: &mut Desk) {
        use std::mem::swap;
        self.end_gesture();
        (self.playing, self.screen) = (None, None);
        swap(&mut self.session, &mut d.session);
        swap(&mut self.selection, &mut d.selection);
        swap(&mut self.graph, &mut d.graph);
        swap(&mut self.layers, &mut d.layers);
        swap(&mut self.fields, &mut d.fields);
        swap(&mut self.props, &mut d.props);
        swap(&mut self.form, &mut d.form);
        swap(&mut self.changeset, &mut d.changeset);
        swap(&mut self.changes, &mut d.changes);
        swap(&mut self.checked, &mut d.checked);
        swap(&mut self.checking, &mut d.checking);
        swap(&mut self.history_open, &mut d.history_open);
        swap(&mut self.focus, &mut d.focus);
        swap(&mut self.frame, &mut d.frame);
        swap(&mut self.frames, &mut d.frames);
        swap(&mut self.footage, &mut d.footage);
        swap(&mut self.found, &mut d.found);
        swap(&mut self.found_in, &mut d.found_in);
        swap(&mut self.range, &mut d.range);
        swap(&mut self.lesson, &mut d.lesson);
        swap(&mut self.learn.on, &mut d.learning);
        swap(&mut self.learn.done, &mut d.done);
        swap(&mut self.renders, &mut d.renders);
        let view = (self.viewer.shown, self.viewer.zoom, self.viewer.centre);
        self.generation += 1;
        self.viewer.reset();
        (self.viewer.shown, self.viewer.zoom, self.viewer.centre) = std::mem::replace(&mut d.view, view);
    }

    /// The leading selected node.
    #[must_use]
    pub fn selected(&self) -> Option<Id> {
        self.selection.last().copied()
    }

    /// The play range: the comp's frames until the artist sets one.
    #[must_use]
    pub fn range(&self) -> [i64; 2] {
        let f = self.session.comp().settings.frames;
        let [a, b] = self.range.unwrap_or([f.first, f.last]);
        let a = a.clamp(f.first, f.last);
        [a, b.clamp(a, f.last)]
    }

    /// Whether point or planar tracking is pending.
    #[must_use]
    pub fn tracking(&self) -> bool {
        self.tracking.running()
    }

    /// Whether the viewer is playing.
    #[must_use]
    pub fn playing(&self) -> bool {
        self.playing.is_some()
    }

    /// Sends one request through the command layer, as sender `ui`, and
    /// returns its result, or `None` when it was refused: the refusal shows
    /// as a toast with its hint.
    pub fn send(&mut self, request: Json) -> Option<Json> {
        match self.try_send(request) {
            Ok(v) => Some(v),
            Err(r) => {
                self.toasts.push(Toast { text: r.text, hint: r.hint, colour: token::ERROR, recovered: 0 });
                None
            }
        }
    }

    /// As [`App::send`], with a refusal handed back for the caller to show
    /// where the artist is looking. A drag or run of steps in progress is
    /// committed first, so this is an undo step of its own.
    ///
    /// # Errors
    /// When the command layer refuses the request.
    pub fn try_send(&mut self, request: Json) -> Result<Json, Refusal> {
        self.end_gesture();
        self.request(request)
    }

    /// A request from another client of the app's session, such as an agent
    /// ([`crate::clients`]). Returns the whole envelope.
    pub fn receive(&mut self, request: Json, sender: &str) -> Json {
        // Reading, and commands to a change set, leave a drag alone.
        let staged = sender.starts_with("mcp:") && !self.session.just_do_it || request["changeset"].is_string();
        let aside = match entry(request["cmd"].as_str().unwrap_or_default()).map(|e| e.kind) {
            Some(Kind::Query) => true,
            Some(Kind::Command) => staged,
            _ => false,
        };
        if !aside {
            self.end_gesture();
            self.viewer.roto.drop_drag();
        }
        let cmd = request["cmd"].as_str().unwrap_or_default().to_owned();
        let renders = cmd == "render.range";
        let reply = self.session.handle(request, sender);
        if cmd == "viewer.update" && reply["ok"] == json!(true) {
            self.refresh_media();
        }
        if renders && reply["ok"] == json!(true) {
            self.renders.follow(self.session.comp(), &reply["result"]);
        }
        if reply["ok"] == json!(true)
            && matches!(cmd.as_str(), "session.open" | "session.new" | "example.open" | "lesson.open")
        {
            self.opened(&reply["result"]);
        }
        self.prune();
        reply
    }

    fn request(&mut self, request: Json) -> Result<Json, Refusal> {
        self.sent.push(request.clone());
        let cmd = request["cmd"].as_str().unwrap_or_default().to_owned();
        // A proposal of the assistant's that this answers.
        let answered =
            self.session.changesets().find(|c| c.owner == SENDER && Some(c.id) == request["changeset"].as_str());
        let answered = answered.map(|c| (c.id.to_owned(), c.label.to_owned()));
        let reply = self.session.handle(request, "ui");
        if reply["ok"] != json!(true) {
            let e = &reply["error"];
            return Err(Refusal {
                text: e["message"].as_str().unwrap_or("The command was refused.").to_owned(),
                hint: e["hint"].as_str().map(str::to_owned),
            });
        }
        let result = reply["result"].clone();
        match cmd.as_str() {
            "session.open" | "session.new" | "example.open" | "lesson.open" | "lesson.draft_open" => {
                self.opened(&result);
            }
            "lesson.resume" => self.lesson_opened(),
            "viewer.update" => self.refresh_media(),
            "render.range" => self.renders.follow(self.session.comp(), &result),
            "changeset.accept" | "changeset.reject" => {
                if let Some((id, label)) = answered {
                    self.answered(&id, &label, if cmd == "changeset.accept" { "accepted" } else { "turned down" });
                }
            }
            _ => {}
        }
        self.prune();
        Ok(result)
    }

    /// Another comp is open: nothing on screen belongs to it yet.
    fn opened(&mut self, result: &Json) {
        self.generation += 1;
        self.lesson_opened();
        self.comp_changed();
        self.viewer.reset();
        self.selection.clear();
        self.props.pinned = None;
        self.graph.reset();
        self.layers.reset();
        (self.range, self.playing) = (None, None);
        self.fields.clear();
        self.form = None;
        self.changeset = None;
        self.changes.clear();
        self.history_open = None;
        self.frame = self.session.comp().settings.frames.first as f64;
        self.toasts.clear();
        self.frame_lesson();
        for w in result["warnings"].as_array().into_iter().flatten() {
            let text = w.as_str().unwrap_or_default().to_owned();
            let recovered = if text.starts_with("Recovered") { self.session_undo_count() } else { 0 };
            self.toasts.push(Toast { text, hint: None, colour: token::WARN, recovered });
        }
        if result["attempt"].is_object() {
            self.resume_lesson(&result["attempt"]);
        }
    }

    /// Drops what the comp no longer has from the selection. When the
    /// comp's frames changed, the playhead and play range follow them.
    fn prune(&mut self) {
        let comp = self.session.comp();
        let f = comp.settings.frames;
        if f != self.frames {
            (self.frames, self.range) = (f, None);
            self.frame = self.frame.clamp(f.first as f64, f.last as f64);
        }
        self.selection.retain(|id| comp.node(*id).is_some());
        self.props.pinned = self.props.pinned.filter(|id| comp.node(*id).is_some());
    }

    /// The node Properties shows: the one pinned there, or the selected one.
    #[must_use]
    pub fn inspected(&self) -> Option<Id> {
        self.props.pinned.or_else(|| self.selected())
    }

    /// Sends `requests` as one undo step; if one is refused, none lands.
    fn together(&mut self, label: &str, requests: Vec<Json>) -> Result<(), Refusal> {
        self.try_send(json!({"cmd": "txn.begin", "label": label}))?;
        for r in requests {
            if let Err(e) = self.request(r) {
                self.request(json!({"cmd": "txn.abort"}))?;
                return Err(e);
            }
        }
        self.request(json!({"cmd": "txn.commit"})).map(|_| ())
    }

    /// Create a branch and show it in one edit, including any change to the wipe.
    fn add_lens_branch(&mut self, request: Json) -> Result<Id, Refusal> {
        self.try_send(json!({"cmd":"txn.begin","label":"Add lens branch"}))?;
        let done = self.request(request).and_then(|result| {
            let id = serde_json::from_value::<Id>(result["id"].clone())
                .map_err(|_| Refusal { text: "The lens node could not be identified.".into(), hint: None })?;
            self.request(json!({"cmd":"viewer.set_slot","slot":self.viewer.shown.to_string(),"node":id}))?;
            let w = &self.session.comp().viewer.wipe;
            if w.on {
                self.request(json!({"cmd":"viewer.set_wipe","a":w.a,"b":w.b,"on":false,"position":w.position}))?;
            }
            Ok(id)
        });
        let end = if done.is_ok() { "txn.commit" } else { "txn.abort" };
        self.request(json!({"cmd":end}))?;
        done
    }

    /// Adds a Read or sets one's path, as one undo step with fitting the
    /// comp to it when it is the comp's first sequence.
    fn read_files(&mut self, label: &str, request: Json, fit: bool) -> Result<Json, Refusal> {
        self.try_send(json!({"cmd": "txn.begin", "label": label}))?;
        let done = self.request(request.clone()).and_then(|result| {
            let id = if result["id"].is_string() { &result["id"] } else { &request["node"] };
            let id: Option<Id> = serde_json::from_value(id.clone()).ok();
            if fit && let Some(f) = id.and_then(|id| footage::fit(self.session.comp(), id)) {
                self.request(f)?;
            }
            // The first footage in goes in the viewer, in the same undo step.
            let slot = self.viewer.shown.to_string();
            let comp = self.session.comp();
            if let Some(id) = id.filter(|_| request["cmd"] == "node.add")
                && comp.viewer.slots.get(&slot).is_none_or(|n| comp.node(*n).is_none())
            {
                self.request(json!({"cmd": "viewer.set_slot", "slot": slot, "node": id}))?;
            }
            Ok(result)
        });
        let end = if done.is_ok() { "txn.commit" } else { "txn.abort" };
        self.request(json!({"cmd": end}))?;
        done
    }

    /// Sets a parameter; a Read's path through [`App::read_files`].
    fn set_param(&mut self, request: Json) -> Result<Json, Refusal> {
        let node =
            serde_json::from_value::<Id>(request["node"].clone()).ok().and_then(|id| self.session.comp().node(id));
        match node.filter(|n| n.ty.is("protostar.read") && request["cmd"] == "param.set" && request["param"] == "path")
        {
            Some(n) => {
                let label = format!("Set {}.path", n.name);
                self.read_files(&label, request, footage::path_of(n).is_none())
            }
            None => self.try_send(request),
        }
    }

    /// Looks for the files of the Read in the inspector, when its path or
    /// the selection has changed: a folder can be slow to list.
    pub(crate) fn refresh_footage(&mut self) {
        let comp = self.session.comp();
        let at = self.inspected().and_then(|id| {
            // Share the cached media probe between a Read and its TimeOffset.
            let node = comp.node(id)?;
            let id = if node.ty.is("protostar.time-offset") { node.inputs.get("in")?.as_ref()?.node } else { id };
            Some((id, protostar_engine::expand(&footage::path_of(comp.node(id)?)?, &comp.settings.variables)))
        });
        let config = comp.settings.colour.config.clone();
        if self.found_in != config {
            (self.footage, self.found_in) = (None, config.clone());
            self.found.clear();
        }
        if self.footage.as_ref().map(|(at, _)| at) != at.as_ref() {
            if let Some((id, full)) = &at {
                let space = self.viewer.colour(&config).ok().and_then(|c| spaces::of_file(&c, full));
                match space {
                    Some(s) => self.found.insert(*id, s),
                    None => self.found.remove(id),
                };
            }
            self.footage = at.map(|(id, full)| {
                let path = comp.node(id).and_then(footage::path_of).unwrap_or_default();
                let f = Footage::of(&path, &comp.settings.variables);
                ((id, full), f)
            });
        }
    }

    /// A drag's or step's next value, inside its transaction.
    fn gesture(&mut self, what: String, until: Option<f64>, request: Json) {
        if self.gesture.as_ref().is_none_or(|g| g.what != what) {
            self.end_gesture();
            if self.request(json!({"cmd": "txn.begin", "label": what})).is_err() {
                return;
            }
        }
        self.gesture = Some(Gesture { what, until, good: Vec::new() });
        // A value refused on the way is passed over: the last good one stays.
        let _ = self.request(request);
    }

    /// A drag's whole effect so far: what it did last is taken back and
    /// these are sent, as one undo step. If one is refused, as when a key
    /// would land on another, the last that were taken stand.
    fn redrag(&mut self, what: String, requests: Vec<Json>) {
        let good = match &mut self.gesture {
            Some(g) if g.what == what => std::mem::take(&mut g.good),
            _ => {
                self.end_gesture();
                if self.request(json!({"cmd": "txn.begin", "label": what})).is_err() {
                    return;
                }
                Vec::new()
            }
        };
        if good == requests {
            self.gesture = Some(Gesture { what, until: None, good });
            return;
        }
        let begin = json!({"cmd": "txn.begin", "label": what});
        let again = |app: &mut Self, requests: &[Json]| -> bool {
            app.request(json!({"cmd": "txn.abort"})).is_ok()
                && app.request(begin.clone()).is_ok()
                && requests.iter().all(|r| app.request(r.clone()).is_ok())
        };
        let good = if again(self, &requests) {
            requests
        } else {
            again(self, &good);
            good
        };
        self.gesture = Some(Gesture { what, until: None, good });
    }

    pub(crate) fn end_gesture(&mut self) {
        if self.gesture.take().is_some() {
            let _ = self.request(json!({"cmd": "txn.commit"}));
        }
    }

    /// Does what the panels asked for.
    pub fn answer(&mut self, asks: Vec<Ask>, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let show = |app: &mut Self, r: Refusal, at: Option<egui::Pos2>| match at {
            Some(p) => app.graph.refuse(r.text, r.hint, p, now),
            None => app.toasts.push(Toast { text: r.text, hint: r.hint, colour: token::ERROR, recovered: 0 }),
        };
        for ask in asks {
            if self.would_leave(&ask) {
                self.prompt = Some(Prompt::Unfinished(Box::new(Next::Ask(ask))));
                continue;
            }
            match ask {
                Ask::Roto { node, act } => self.roto_act(node, &act),
                Ask::InvertAlpha { from, into } => self.invert_alpha(from, into),
                Ask::Send { request, at } => {
                    if let Err(r) = self.try_send(request) {
                        show(self, r, at);
                    }
                }
                Ask::Together { label, requests, at } => {
                    if let Err(r) = self.together(&label, requests) {
                        show(self, r, at);
                    }
                }
                Ask::Typed { field, request } => match self.set_param(request) {
                    Ok(_) => self.fields.taken(&field),
                    Err(r) => self.fields.refused(&field, r.line()),
                },
                Ask::Drag { what, request } => self.gesture(what, None, request),
                Ask::Step { what, request } => self.gesture(what, Some(now + STEP_RUN), request),
                Ask::Redrag { what, requests } => self.redrag(what, requests),
                Ask::Select(ids) => {
                    // K is for a value of what is selected.
                    let of = |at: &mut Option<(Id, String)>| *at = at.take().filter(|(n, _)| ids.contains(n));
                    of(&mut self.fields.focused);
                    of(&mut self.fields.target);
                    self.selection = ids;
                    self.sync_roto();
                    // Delete and F9 are the nodes' again.
                    self.layers.keys.clear();
                    self.viewer.roto.let_go();
                }
                Ask::SelectWithKeys(ids) => self.selection = ids,
                Ask::Touched { node, param } => self.touched(node, param),
                Ask::Range([a, b]) => self.range = Some([a, b]),
                Ask::Level(l) => self.show_level(l),
                Ask::Frame(f) => self.frame = f,
                Ask::Act(a) => self.act(a, ctx),
                Ask::Recipe { id, pos } => self.open_form(&id, pos),
                Ask::Browse { node, param }
                    if self.session.comp().node(node).is_some_and(|n| n.ty.is("protostar.read")) =>
                {
                    self.pick_footage(files::For::Param { node, param }, ctx);
                }
                Ask::NewRead => self.pick_footage(files::For::NewRead, ctx),
                Ask::Add(ty) => match ty.parse() {
                    Ok(ty) => self.add_node(&ty, None),
                    Err(e) => unreachable!("a button's node type: {e}"),
                },
                Ask::BrowseLut => {
                    if self.file_dialogs
                        && let Some(path) = rfd::FileDialog::new()
                            .set_title("Display LUT")
                            .add_filter("Cube LUT", &["cube"])
                            .pick_file()
                    {
                        let mut colour = self.session.comp().settings.colour.clone();
                        colour.display_lut.get_or_insert_with(Default::default).path =
                            path.to_string_lossy().replace('\\', "/");
                        self.send(json!({"cmd":"comp.set_settings","colour":colour}));
                        self.viewer.reload_lut();
                    }
                }
                Ask::Browse { node, param } if param == "audio_path" => {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter(
                            "Sound source",
                            &["wav", "mp4", "mov", "m4v", "mkv", "webm", "avi", "mxf", "mpg", "mpeg", "ts", "mts"],
                        )
                        .pick_file()
                    {
                        let request = json!({"cmd":"param.set","node":node,"param":param,"value":path.to_string_lossy().replace('\\', "/")});
                        if let Err(r) = self.set_param(request) {
                            show(self, r, None);
                        }
                    }
                }
                Ask::Browse { node, .. }
                    if self.session.comp().node(node).is_some_and(|n| n.ty.is("protostar.write")) =>
                {
                    self.pick_target(node);
                }
                Ask::ConfirmYouTube(node) => self.prompt = Some(Prompt::YouTube(node)),
                Ask::Render { node, first, last } => self.render(node, first, last, false),
                Ask::Browse { node, param } => {
                    if let Some(p) = rfd::FileDialog::new().pick_file() {
                        let request =
                            json!({"cmd": "param.set", "node": node, "param": param, "value": as_sequence(&p)});
                        if let Err(r) = self.set_param(request) {
                            show(self, r, None);
                        }
                    }
                }
                Ask::Footage { node, path } => {
                    let request = json!({"cmd": "param.set", "node": node, "param": "path", "value": path});
                    if let Err(r) = self.read_files("Read the whole sequence", request, true) {
                        show(self, r, None);
                    }
                }
                Ask::ShowChangeset(id) => self.changeset = Some(id),
                Ask::Stage { label, requests } => self.stage(&label, requests),
                Ask::Guide(ty) => self.read_guide(&ty),
                Ask::Explain { node, param } => {
                    self.fields.focused = Some((node, param));
                    self.props.explained = Some(true);
                }
                Ask::ByHand(id) => self.by_hand(&id),
                Ask::Checks(group) => {
                    self.show_pane(Pane::Assistant);
                    self.run_checks(group, ctx);
                }
                Ask::Pin(id) => self.props.pinned = id,
                Ask::MeasureCoverage(id) => {
                    self.props.coverage = None;
                    if let Some(stats) = self.send(
                        json!({"cmd":"frame.stats","node":id,"frame":self.frame,"layers":["rgba"],"coverage":true}),
                    ) && let Ok(bins) = serde_json::from_value(stats["layers"]["rgba"]["a"]["coverage"].clone())
                    {
                        self.props.coverage = Some((id, self.session.rev(), self.frame, bins));
                    }
                }
                Ask::PickGrain(target) => {
                    if let Some(id) = target {
                        self.playing = None;
                        self.viewer.stop_peek();
                        self.answer(vec![Ask::Select(vec![id])], ctx);
                    }
                    self.viewer.grain.arm(target);
                }
                Ask::SampleSource(id) => {
                    self.turn_wipe_off();
                    self.viewer.sample_source(id, self.session.comp(), self.session.registry());
                }
                Ask::ShowTracker(id) | Ask::ShowPaint(id) => {
                    self.playing = None;
                    self.answer(vec![Ask::Select(vec![id]), Ask::View(id)], ctx);
                }
                Ask::Track { node, end } => self.track(ctx, node, end),
                Ask::AddLensBranch(request) => match self.add_lens_branch(request) {
                    Ok(id) => {
                        self.playing = None;
                        self.viewer.stop_peek();
                        self.viewer.layer = "rgba".into();
                        self.answer(vec![Ask::Select(vec![id])], ctx);
                    }
                    Err(r) => show(self, r, None),
                },
                Ask::CancelTrack => self.tracking.cancel(ctx),
                Ask::ExportTracks { node, request } => {
                    if let Some(result) = self.send(request)
                        && let Ok(id) = serde_json::from_value::<Id>(result["id"].clone())
                        && let Some(n) = self.session.comp().node(id)
                    {
                        if n.ty.is("protostar.clone-paint") {
                            self.answer(vec![Ask::ShowPaint(id)], ctx);
                            continue;
                        }
                        let next = if n.inputs.get("in").is_some_and(Option::is_some) {
                            "Select it and press 1 to view the result."
                        } else {
                            "Connect the insert to its image input."
                        };
                        crate::tracker::notify(ctx, node, format!("Created {}. {next}", n.name), false);
                    }
                }
                Ask::View(id) => {
                    self.viewer.stop_peek();
                    let slot = self.viewer.shown.to_string();
                    self.send(json!({"cmd": "viewer.set_slot", "slot": slot, "node": id}));
                    self.turn_wipe_off();
                }
                Ask::ViewLayer { node, layer } => {
                    self.viewer.stop_peek();
                    self.viewer.layer = layer;
                    self.answer(vec![Ask::View(node)], ctx);
                }
                Ask::Look { group, frame, region, changeset } => self.look(group, frame, region, changeset),
            }
        }
    }

    /// Shows where a check failed, on the staged copy it ran on if that
    /// still waits.
    fn look(&mut self, group: Id, frame: f64, region: Option<[f64; 4]>, changeset: Option<String>) {
        (self.playing, self.frame) = (None, frame);
        // An empty slot has nothing to show it on, so the group goes in.
        let comp = self.session.comp();
        let slot = self.viewer.shown.to_string();
        let empty = comp.viewer.slots.get(&slot).is_none_or(|id| comp.node(*id).is_none());
        if empty && !comp.viewer.wipe.on && comp.node(group).is_some() {
            self.send(json!({"cmd": "viewer.set_slot", "slot": slot, "node": group}));
        }
        if let Some(r) = region {
            self.viewer.look_at(frame, r);
        }
        let previewed = self.session.previewed().map(|c| c.id.to_owned());
        if let Some(id) = changeset.filter(|id| self.session.changesets().any(|c| c.id == id))
            && previewed.as_ref() != Some(&id)
        {
            self.send(json!({"cmd": "changeset.preview", "changeset": id, "on": true}));
            self.changeset = Some(id);
            // The staged copy is right of the line: give it the room.
            self.viewer.preview_at = 0.2;
        }
    }

    /// Opens a recipe's slot form. Recipes go at the top of the comp.
    fn open_form(&mut self, id: &str, pos: Option<[f64; 2]>) {
        if self.studio.is_some() {
            self.hint("Lessons can’t use recipes.", "They are made of single nodes, so the learner sees each one.");
            return;
        }
        let form = match self.session.recipes().get(id) {
            Ok((r, _)) => RecipeForm::new(r, self.session.comp(), &self.registry, &self.selection, pos),
            Err(e) => {
                self.toasts.push(Toast { text: e.message, hint: e.hint, colour: token::ERROR, recovered: 0 });
                return;
            }
        };
        if self.graph.level() != Level::Root {
            self.show_level(Level::Root);
        }
        self.form = Some(form);
    }

    fn show_level(&mut self, level: Level) {
        // Select the group visible at the destination, even when skipping levels.
        let path = self.graph.group_path(self.session.comp());
        let left = match level {
            Level::Root => path.first(),
            Level::In(g) => path.iter().position(|(id, _)| *id == g).and_then(|i| path.get(i + 1)),
        }
        .map(|&(id, _)| id);
        self.graph.show_level(level);
        self.selection = left.into_iter().collect();
    }

    /// The graph level shown, as a command's `graph` argument names it.
    fn level_arg(&self) -> Option<Id> {
        match self.graph.level() {
            Level::Root => None,
            Level::In(g) => Some(g),
        }
    }

    /// Adds a Read for each file, side by side, or opens a comp.
    fn drop_files(&mut self, files: &[PathBuf], at: Option<egui::Pos2>) {
        let is_lesson = |f: &PathBuf| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("pslesson"));
        if files.iter().any(is_lesson) || self.library.on || self.studio.is_some() {
            match files {
                _ if self.studio.is_some() => {
                    self.hint("Finish this lesson first.", "Lessons are made of nodes alone: they can’t carry files.");
                }
                [f] if is_lesson(f) => self.review_lesson(&f.clone()),
                f if f.iter().any(is_lesson) => {
                    self.hint("One lesson at a time.", "Drop the .pslesson files one by one.")
                }
                _ => self.hint("That isn’t a lesson.", "A lesson’s file name ends in .pslesson."),
            }
            return;
        }
        if let [f] = files
            && f.extension().is_some_and(|e| e.eq_ignore_ascii_case("comp"))
        {
            self.take_path(&PathFor::Open, f);
            return;
        }
        self.add_reads(files.iter().map(|f| as_sequence(f)), self.graph.place(at));
    }

    /// Adds a Read for each path, one under the other.
    fn add_reads(&mut self, paths: impl Iterator<Item = String>, place: [f64; 2]) {
        let mut seen: Vec<String> = Vec::new();
        let mut added = Vec::new();
        for path in paths {
            if seen.contains(&path) {
                continue;
            }
            let mut pos = [place[0], place[1] + 160.0 * seen.len() as f64];
            if let Ok(g) = self.session.comp().graph_at(self.graph.level()) {
                pos = graph::free_spot(g, pos);
            }
            let mut req = json!({"cmd": "node.add", "type": "protostar.read@1", "params": {"path": path}, "pos": pos});
            if let Some(g) = self.level_arg() {
                req["graph"] = json!(g);
            }
            let name = path.rsplit('/').next().unwrap_or(&path);
            match self.read_files(&format!("Read {name}"), req, true) {
                Ok(r) => added.extend(serde_json::from_value::<Id>(r["id"].clone()).ok()),
                Err(r) => {
                    self.toasts.push(Toast { text: r.text, hint: r.hint, colour: token::ERROR, recovered: 0 });
                }
            }
            seen.push(path);
        }
        if !added.is_empty() {
            self.selection = added;
        }
    }

    /// Opens the footage picker where the Read's files are, or else where
    /// footage was last picked, or beside the comp.
    fn pick_footage(&mut self, what: files::For, ctx: &egui::Context) {
        if self.studio.is_some() {
            self.hint("Lessons can’t read files.", "Make the picture with Noise, Constant, Shape and Text.");
            return;
        }
        let comp = self.session.comp();
        let now = match &what {
            files::For::Param { node, .. } => comp.node(*node).and_then(footage::path_of),
            files::For::NewRead => None,
        };
        let now = now.map(|p| protostar_engine::expand(&p, &comp.settings.variables).replace('\\', "/"));
        let beside = self.session.path().and_then(Path::parent).map(Path::to_path_buf);
        let dir = now.as_ref().and_then(|p| Path::new(p).parent()).filter(|d| d.is_dir()).map(Path::to_path_buf);
        let dir = dir.or_else(|| self.footage_dir.clone()).or_else(|| beside.clone()).or_else(std::env::home_dir);
        let settings = comp.settings.clone();
        self.picking = Some(files::Picker::new(ctx, what, dir.unwrap_or_default(), now, beside, settings));
    }

    /// The footage picker, when it is open.
    fn footage_picker(&mut self, ctx: &egui::Context) {
        let Some(mut p) = self.picking.take() else { return };
        let out = p.ui(ctx, &self.viewer.files.textures());
        if out == files::Out::Open {
            if let Some((_, comp)) = &p.listing {
                self.viewer.picture_files(p.serial, comp, &self.registry, &p.wanted);
            }
            self.picking = Some(p);
            return;
        }
        self.viewer.forget_files();
        let files::Out::Take(path) = out else { return };
        self.footage_dir = Path::new(&path).parent().map(Path::to_path_buf);
        match p.what {
            files::For::NewRead => {
                self.add_reads(std::iter::once(path), self.graph.place(None));
            }
            files::For::Param { node, param } => {
                let request = json!({"cmd": "param.set", "node": node, "param": param, "value": path});
                if let Err(r) = self.set_param(request) {
                    self.toasts.push(Toast { text: r.text, hint: r.hint, colour: token::ERROR, recovered: 0 });
                }
            }
        }
    }

    // ---- Renders --------------------------------------------------------

    /// Asks where a Write writes, with the system's save dialog. A shot
    /// gets a place for the frame number if the name has none.
    fn pick_target(&mut self, node: Id) {
        let comp = self.session.comp();
        let now = comp.node(node).and_then(|n| render::target(comp, n));
        let beside = self.session.path().and_then(Path::parent);
        let dir = now.as_deref().and_then(|p| Path::new(p).parent()).filter(|d| d.is_dir()).or(beside);
        let name = now.as_deref().and_then(|p| p.rsplit('/').next()).map(str::to_owned);
        let preset = comp.node(node).and_then(|n| render::MoviePreset::selected(comp, n));
        let mut d = rfd::FileDialog::new().set_title("Write to");
        if let Some(preset) = preset {
            let filter = match preset {
                render::MoviePreset::Review => "Review & Share · H.264",
                render::MoviePreset::Master => "Production Master · ProRes 422 HQ",
                render::MoviePreset::YouTube => "YouTube SDR · H.264 High",
            };
            d = d.add_filter(filter, &[preset.ext()]);
        }
        let name = name.unwrap_or_else(|| {
            let suffix = preset.map_or("####.exr", render::MoviePreset::ext);
            format!("{}.{suffix}", self.comp_name())
        });
        d = d
            .add_filter("EXR", &["exr"])
            .add_filter("PNG", &["png"])
            .add_filter("JPEG", &["jpg", "jpeg"])
            .add_filter("Movie", &["mp4", "mov"])
            .set_file_name(name);
        if let Some(dir) = dir {
            d = d.set_directory(dir);
        }
        let Some(p) = d.save_file() else { return };
        let frames = comp.settings.frames;
        let path = as_sequence(&p);
        let path = if frames.first < frames.last { render::numbered(&path) } else { path };
        self.send(json!({"cmd": "param.set", "node": node, "param": "path", "value": path}));
    }

    /// Renders a Write's frames. Files that are there are asked about,
    /// unless the app wrote them or `replace` says that was answered.
    fn render(&mut self, node: Id, first: i64, last: i64, replace: bool) {
        let comp = self.session.comp();
        let Some(path) = comp.node(node).and_then(|n| render::target(comp, n)) else { return };
        if !replace {
            if let Err(e) = protostar_commands::render::preflight(comp, node, first, last) {
                self.hint(&e.message, e.hint.as_deref().unwrap_or("Check the Write settings."));
                return;
            }
            let count = self.renders.strangers(&path, first, last);
            if count > 0 {
                self.prompt = Some(Prompt::Replace { node, first, last, count, path });
                return;
            }
        }
        self.send(json!({"cmd": "render.range", "node": node, "first": first, "last": last}));
    }

    /// Renders the selected Write, or the comp's only one, over the play
    /// range.
    fn render_write(&mut self) {
        let comp = self.session.comp();
        let picked = self.selected().filter(|_| self.selected_is("protostar.write"));
        let all = render::writes(&comp.graph);
        let id = match (picked, all.as_slice()) {
            (Some(id), _) => id,
            (None, [id]) => *id,
            (None, []) => {
                self.hint("There is no Write to render.", "Add one after the last node, and choose its file.");
                return;
            }
            (None, _) => {
                self.hint("Which Write?", "Select the one to render.");
                return;
            }
        };
        let [first, last] = self.range();
        let Some(n) = comp.node(id) else { return };
        let why = if self.renders.busy(id) {
            Some("It is rendering now.")
        } else if n.disabled {
            Some("This Write is off.")
        } else {
            render::missing(comp, n, first, last)
        };
        match why {
            None => self.render(id, first, last, false),
            Some(why) => {
                let text = format!("{} can't render yet.", n.name);
                self.selection = vec![id];
                self.show_pane(Pane::Properties);
                self.hint(&text, why);
            }
        }
    }

    /// The strip that follows the renders.
    fn render_strip(&mut self, ui: &mut egui::Ui) {
        match self.renders.strip(ui) {
            Some(render::Out::Stop(job)) => {
                self.send(json!({"cmd": "render.cancel", "job": job}));
            }
            Some(render::Out::Folder(dir)) => {
                if let Err(e) = render::show_folder(&dir) {
                    self.hint(&format!("Can't open {}.", dir.display()), &e.to_string());
                }
            }
            None => {}
        }
    }

    fn session_undo_count(&self) -> usize {
        self.session.info()["undo"].as_u64().unwrap_or(0) as usize
    }

    /// Runs what a key, a menu item or the command bar asked for.
    pub fn act(&mut self, action: Action, ctx: &egui::Context) {
        if self.studio.is_some() && !crate::studio::takes(action) {
            if matches!(action, Action::Save | Action::SaveVersion) {
                self.save_draft();
            }
            return;
        }
        if action == Action::Escape
            && let Some(s) = self.studio.as_mut().filter(|s| s.drawing.on)
        {
            s.drawing = crate::studio::checks::Drawing::default();
            return;
        }
        if self.viewer.roto.unfinished() && leaves(action) {
            self.prompt = Some(Prompt::Unfinished(Box::new(Next::Act(action))));
            return;
        }
        match action {
            Action::CommandBar => {
                let at = ctx.pointer_latest_pos().unwrap_or_else(|| ctx.content_rect().center());
                self.bar.open_at(at);
            }
            Action::Slot(n) => {
                let slot = n.to_string();
                if let Some(id) = self.selected() {
                    self.send(json!({"cmd": "viewer.set_slot", "slot": slot, "node": id}));
                }
                self.viewer.stop_peek();
                self.viewer.shown = n;
                self.turn_wipe_off();
            }
            Action::Wipe => {
                let w = self.session.comp().viewer.wipe.clone();
                self.send(json!({"cmd": "viewer.set_wipe", "a": w.a, "b": w.b, "on": !w.on, "position": w.position}));
            }
            Action::FocusViewer => {
                self.focus = if self.focus == Focus::Viewer { Focus::None } else { Focus::Viewer };
            }
            Action::FocusWorkArea => {
                self.focus = if self.focus == Focus::WorkArea { Focus::None } else { Focus::WorkArea };
            }
            Action::Escape => {
                if egui::Popup::is_any_open(ctx) {
                    // A menu first, and nothing else with it.
                    egui::Popup::close_all(ctx);
                } else if self.bar.open {
                    self.bar.open = false;
                } else if self.prompt.is_some() {
                    self.prompt = None;
                } else if self.viewer.cancel_preparation()
                    || self.playing.take().is_some()
                    || self.selected_is("protostar.roto") && self.viewer.roto.cancel()
                    || self.graph.cancel()
                {
                } else if let Some(id) = self.session.previewed().map(|p| p.id.to_owned()) {
                    // The proposal stays; only the comparison ends.
                    self.send(json!({"cmd": "changeset.preview", "changeset": id, "on": false}));
                } else if self.focus != Focus::None {
                    self.focus = Focus::None;
                } else if let Level::In(g) = self.graph.level() {
                    let up = self.session.comp().level_of(g).unwrap_or(Level::Root);
                    self.show_level(up);
                }
            }
            // A shape that is begun isn't in the comp yet: its last point goes.
            Action::Undo if self.viewer.roto.take_back() => {}
            Action::Redo if self.viewer.roto.unfinished() => {}
            Action::Undo => {
                self.viewer.roto.let_go();
                self.send(json!({"cmd": "undo"}));
            }
            Action::Redo => {
                self.viewer.roto.let_go();
                self.send(json!({"cmd": "redo"}));
            }
            Action::Save => {
                if self.session.path().is_some() {
                    self.send(json!({"cmd": "session.save"}));
                } else {
                    self.ask_path(true);
                }
            }
            Action::SaveVersion => {
                self.send(json!({"cmd": "session.save_version"}));
            }
            Action::New => {
                self.send(json!({"cmd": "session.new"}));
            }
            Action::Open => self.ask_path(false),
            Action::PrevFrame | Action::NextFrame => {
                self.playing = None;
                let f = &self.session.comp().settings.frames;
                let step = if action == Action::NextFrame { 1.0 } else { -1.0 };
                self.frame = (self.frame + step).clamp(f.first as f64, f.last as f64);
            }
            Action::PrevKey | Action::NextKey => {
                self.playing = None;
                let comp = self.session.comp();
                let all: Vec<Id>;
                let nodes = if self.selection.is_empty() {
                    all = comp.graph.nodes.keys().copied().collect();
                    &all
                } else {
                    &self.selection
                };
                let step = if action == Action::NextKey { 1 } else { -1 };
                if let Some(f) = next_key(&marks_of(comp, nodes), self.frame, step) {
                    self.frame = f;
                }
            }
            Action::Play | Action::PlayBack => {
                self.viewer.disarm_preparation();
                let step = if action == Action::Play { 1 } else { -1 };
                // Either key stops what the other started.
                self.playing = if self.playing.is_some() { None } else { Some(step) };
            }
            Action::PlayWhenReady => {
                if !self.viewer.cancel_preparation() {
                    self.playing = None;
                    let [first, last] = self.range();
                    let at = self.frame.round() as i64;
                    self.frame = if (first..=last).contains(&at) { at } else { first } as f64;
                    if self.studio.is_none()
                        && !self.session.in_transaction()
                        && self.media.before_play(self.session.comp(), (self.generation, self.session.rev()))
                    {
                        self.refresh_media();
                    }
                    self.viewer.play_when_ready();
                    if self.focus == Focus::WorkArea {
                        self.focus = Focus::None;
                    }
                    if !self.layout.shows(Pane::Viewer) {
                        self.show_pane(Pane::Viewer);
                    }
                }
            }
            Action::CacheRange => {
                self.playing = None;
                self.viewer.cache_range();
            }
            Action::ClearCache => self.viewer.clear_cache(),
            Action::RangeIn => {
                let [_, b] = self.range();
                let f = self.frame.round() as i64;
                self.range = Some([f, b.max(f)]);
            }
            Action::RangeOut => {
                let [a, _] = self.range();
                let f = self.frame.round() as i64;
                self.range = Some([a.min(f), f]);
            }
            Action::Curves => {
                self.layers.curves = !self.layers.curves;
                if !self.layout.shows(Pane::Layers) {
                    self.set_work_view(WorkView::Split);
                }
            }
            Action::Ease | Action::EaseIn | Action::EaseOut => {
                let ease = Some(Interp::Ease);
                let ask = match action {
                    Action::EaseIn => self.layers.interp(ease, None),
                    Action::EaseOut => self.layers.interp(None, ease),
                    _ => self.layers.interp(ease, ease),
                };
                match ask {
                    Some(a) => self.answer(vec![a], ctx),
                    None => self.hint("F9 eases the picked keys.", "Pick some in the timeline first."),
                }
            }
            Action::UpdateViewer => {
                self.send(json!({"cmd": "viewer.update"}));
            }
            Action::CycleUpdate => {
                let next = match self.session.comp().viewer.update {
                    UpdateMode::Auto => "on_release",
                    UpdateMode::OnRelease => "manual",
                    UpdateMode::Manual => "auto",
                };
                self.send(json!({"cmd": "viewer.set_update", "mode": next}));
            }
            Action::Workspace(n) => self.use_layout(n),
            Action::ViewGraph => self.set_work_view(WorkView::Graph),
            Action::ViewLayers => self.set_work_view(WorkView::Layers),
            Action::ViewSplit => self.set_work_view(WorkView::Split),
            Action::Disable => {
                if let Some(id) = self.selected() {
                    let off = self.session.comp().node(id).is_some_and(|n| n.disabled);
                    self.send(json!({"cmd": "node.set_disabled", "nodes": self.selection, "disabled": !off}));
                }
            }
            Action::Delete => {
                // The innermost thing picked: points, then keys, then nodes.
                let roto = self.selected().and_then(|id| {
                    let value = self.session.comp().node(id)?.params.get("shapes")?;
                    // The graph's own Delete, where the keys are the graph's.
                    let drawing = !self.graph_has_focus(ctx);
                    self.viewer.roto.delete(id, value, drawing)
                });
                if let Some(asks) = roto {
                    self.answer(asks, ctx);
                } else if !self.layers.keys.is_empty() {
                    let keys = std::mem::take(&mut self.layers.keys);
                    self.send(json!({"cmd": "key.remove", "keys": keys}));
                } else if !self.selection.is_empty() {
                    self.send(json!({"cmd": "node.remove", "nodes": self.selection, "bridge": true}));
                }
            }
            Action::Duplicate => {
                if !self.selection.is_empty()
                    && let Some(r) = self.send(json!({"cmd": "node.duplicate", "nodes": self.selection}))
                    && let Ok(copies) = serde_json::from_value::<BTreeMap<Id, Id>>(r["copies"].clone())
                {
                    self.selection = self.selection.iter().filter_map(|id| copies.get(id).copied()).collect();
                }
            }
            Action::Group => {
                if !self.selection.is_empty()
                    && let Some(r) = self.send(json!({"cmd": "group.create", "nodes": self.selection}))
                    && let Ok(id) = serde_json::from_value::<Id>(r["id"].clone())
                {
                    self.selection = vec![id];
                }
            }
            Action::Enter => {
                let roto = &self.viewer.roto;
                let drawing = roto.unfinished() || roto.draw && !self.graph_has_focus(ctx);
                if let Some(node) = roto.node().filter(|_| drawing) {
                    self.roto_act(node, &Act::Finish);
                } else if let Some(id) =
                    self.selected().filter(|id| self.session.comp().node(*id).is_some_and(|n| n.is_group()))
                {
                    self.show_level(Level::In(id));
                }
            }
            Action::FrameSelected => self.graph.frame(self.selection.clone()),
            Action::FrameAll => self.graph.frame(Vec::new()),
            Action::AddBackdrop => {
                let at = self.graph.place(ctx.pointer_latest_pos());
                let rect = graph::backdrop_rect(self.session.comp(), &self.selection, at);
                let mut req = json!({"cmd": "backdrop.add", "label": "Backdrop", "rect": rect, "colour": "#5a5f68"});
                if let Some(g) = self.level_arg() {
                    req["graph"] = json!(g);
                }
                self.send(req);
            }
            Action::ShowProperties => {
                self.show_pane(Pane::Properties);
            }
            Action::Render => self.render_write(),
            Action::SetKey => self.set_key(),
            Action::ChannelRed => self.toggle_channel(ChannelKey::Red),
            Action::ChannelGreen => self.toggle_channel(ChannelKey::Green),
            Action::ChannelBlue => self.toggle_channel(ChannelKey::Blue),
            Action::ChannelAlpha => self.toggle_channel(ChannelKey::Alpha),
            Action::ChannelLuma => self.toggle_channel(ChannelKey::Luma),
            Action::Learn => self.toggle_learn(),
            Action::AddNode(ty) => {
                if ty == protostar_graph::registry::DOT {
                    if let Some(m) = self.registry.latest(ty) {
                        let ty = m.type_ref();
                        self.add_node(&ty, ctx.pointer_latest_pos());
                    }
                } else if ty == "protostar.read" {
                    self.answer(vec![Ask::NewRead], ctx);
                } else if let Some(m) = self.registry.latest(ty) {
                    let ty = m.type_ref().to_string();
                    self.answer(vec![Ask::Add(ty)], ctx);
                }
            }
            Action::SwapInputs => {
                // Nodes with two inputs or more; Nuke does nothing on others.
                let comp = self.session.comp();
                let two = |id: &Id| comp.ports(&self.registry, *id).is_ok_and(|p| p.inputs.len() >= 2);
                let nodes: Vec<Id> = self.selection.iter().filter(|id| two(id)).copied().collect();
                if !nodes.is_empty() {
                    self.send(json!({"cmd": "node.swap_inputs", "nodes": nodes}));
                }
            }
        }
    }

    pub(crate) fn hint(&mut self, text: &str, hint: &str) {
        self.toasts.push(Toast { text: text.into(), hint: Some(hint.into()), colour: token::WARN, recovered: 0 });
    }

    /// Whether the leading selected node is of type `ty`, such as
    /// `protostar.roto`.
    fn selected_is(&self, ty: &str) -> bool {
        self.selected().and_then(|id| self.session.comp().node(id)).is_some_and(|n| n.ty.is(ty))
    }

    /// The value being animated ([`crate::animate`]): the one last touched
    /// that takes keys, or the first with keys of the node Properties shows.
    #[must_use]
    pub fn active(&self) -> Option<(Id, String)> {
        animate::target(self.session.comp(), &self.registry, self.fields.target.as_ref(), self.inspected())
    }

    /// The value of `node` whose curve Properties draws.
    pub(crate) fn animated(&self, node: Id) -> Option<(Id, String)> {
        animate::keyed(self.session.comp(), &self.registry, self.fields.target.as_ref(), node)
    }

    /// The artist is at this setting, other than by its field.
    fn touched(&mut self, node: Id, param: String) {
        if animate::may(self.session.comp(), &self.registry, node, &param).is_ok() {
            self.fields.target = Some((node, param.clone()));
        }
        self.fields.focused = Some((node, param));
    }

    /// Sets or removes a key at the playhead on the value being animated.
    fn set_key(&mut self) {
        let comp = self.session.comp();
        let Some((node, param)) = self.active() else {
            let still = self.fields.focused.as_ref().and_then(|(n, p)| {
                let why = animate::may(comp, &self.registry, *n, p).err()?;
                Some(why.says(&format!("{} · {}", comp.label(*n), animate::label(comp, &self.registry, *n, p))))
            });
            let text = still.unwrap_or_else(|| "No parameter to key.".into());
            self.hint(&text, "Click a value with a diamond beside it, then press K.");
            return;
        };
        match animate::toggle(comp, &self.registry, node, &param, self.frame) {
            Some(Ask::Send { request, .. }) => {
                self.send(request);
            }
            Some(Ask::Together { label, requests, .. }) => {
                if let Err(r) = self.together(&label, requests) {
                    self.toasts.push(Toast { text: r.text, hint: r.hint, colour: token::ERROR, recovered: 0 });
                }
            }
            _ => {}
        }
    }

    /// Has the image layers the pickers drawn just now ask about read, on a
    /// thread of their own. Not while a drag goes on.
    pub(crate) fn refresh_images(&mut self) {
        if self.props.coverage.as_ref().is_some_and(|(id, rev, frame, _)| {
            self.inspected() != Some(*id)
                || *rev != self.session.rev()
                || *frame != self.frame
                || self.session.in_transaction()
        }) {
            self.props.coverage = None;
        }
        if self.session.in_transaction() {
            return;
        }
        let stamp = (self.generation, self.session.rev());
        let comp = self.session.comp();
        let (viewer, registry) = (&mut self.viewer, &self.registry);
        self.images.refresh(comp, stamp, self.frame, || {
            let colour = viewer.colour(&comp.settings.colour.config).ok()?;
            let (engine, _) = viewer.engine();
            Some(images::With { engine, registry: Arc::clone(registry), colour })
        });
    }

    /// Showing one slot turns the wipe off.
    fn turn_wipe_off(&mut self) {
        let w = self.session.comp().viewer.wipe.clone();
        if w.on {
            self.send(json!({"cmd": "viewer.set_wipe", "a": w.a, "b": w.b, "on": false, "position": w.position}));
        }
    }

    fn toggle_channel(&mut self, c: ChannelKey) {
        self.viewer.channels = if self.viewer.channels == c { ChannelKey::Rgb } else { c };
    }

    fn set_work_view(&mut self, v: WorkView) {
        self.layout.view(v);
        self.save_layout();
    }

    /// Brings a pane to the front.
    pub fn show_pane(&mut self, pane: Pane) {
        if !self.layout.shows(pane) {
            self.layout.show(pane);
            self.save_layout();
        }
    }

    pub(crate) fn save_layout(&mut self) {
        if let Some(p) = &self.layout_path
            && let Err(e) = self.layout.save(p)
        {
            self.toasts.push(Toast {
                text: format!("Can't save the layout to {}: {e}.", p.display()),
                hint: None,
                colour: token::WARN,
                recovered: 0,
            });
        }
    }

    /// Asks where to open from or save to: the system's file dialog, or a
    /// typed path.
    fn ask_path(&mut self, save: bool) {
        self.ask_for(if save { PathFor::Save } else { PathFor::Open });
    }

    pub(crate) fn ask_for(&mut self, what: PathFor) {
        if !self.file_dialogs {
            self.prompt = Some(Prompt::Path { what, text: String::new() });
            return;
        }
        let mut d = rfd::FileDialog::new().set_title(what.heading());
        if what.lesson() {
            d = d.add_filter("ProtoStar lesson", &["pslesson"]);
            if let Some(name) = self.lesson_file_name(&what) {
                d = d.set_file_name(name);
            }
        } else {
            d = d.add_filter("ProtoStar comp", &["comp"]);
            if let Some(dir) = self.session.path().and_then(Path::parent) {
                d = d.set_directory(dir);
            }
        }
        let picked = if what.saves() { d.save_file() } else { d.pick_file() };
        if let Some(p) = picked {
            self.take_path(&what, &p);
        }
    }

    /// Does what a path was asked for.
    fn take_path(&mut self, what: &PathFor, path: &Path) {
        let text = path.to_string_lossy();
        match what {
            PathFor::Save => drop(self.send(json!({"cmd": "session.save_as", "path": text}))),
            PathFor::Open => drop(self.send(json!({"cmd": "session.open", "path": text}))),
            PathFor::Import => self.review_lesson(path),
            PathFor::Copy(id) => self.copy_lesson(id, path),
            PathFor::Export => self.export_lesson(path),
        }
    }

    /// Whether something is asked over the window.
    pub(crate) fn asking(&self) -> bool {
        self.prompt.is_some()
    }

    /// The window's title: the comp, as the header shows it.
    /// The file's name, or the lesson's until it is saved.
    pub(crate) fn comp_name(&self) -> String {
        let unsaved = || self.lesson.as_ref().map_or_else(|| "Untitled".to_owned(), |l| l.plan.comp.label.clone());
        self.session.path().and_then(Path::file_stem).map_or_else(unsaved, |s| s.to_string_lossy().into_owned())
    }

    // ---- Drawing --------------------------------------------------------

    fn header(&mut self, ui: &mut egui::Ui) {
        let info = self.session.info();
        let row = ui.available_rect_before_wrap();
        let part = |ui: &mut egui::Ui, r: egui::Rect, layout: egui::Layout, id: &str| {
            ui.new_child(egui::UiBuilder::new().max_rect(r).layout(layout).id_salt(id))
        };
        let along = egui::Layout::left_to_right(egui::Align::Center);
        let mut left = part(ui, row, along, "menus");
        self.menu(&mut left);
        let from = left.min_rect().max.x + 12.0;
        let back = egui::Layout::right_to_left(egui::Align::Center);
        let mut right = part(ui, row.with_min_x(from), back, "right of the header");
        self.header_right(&mut right);
        let to = right.min_rect().min.x - 12.0;
        // The workspaces in the window's middle, or as near as there is
        // room; with names while that leaves the comp's name some.
        let wide = self.switch_width(ui, true);
        let names = to - from - wide >= 130.0;
        let w = if names { wide } else { self.switch_width(ui, false) };
        let x = (row.center().x - w / 2.0).clamp((from + 130.0).min(to - w), (to - w).max(from));
        let at = egui::Rect::from_min_max(egui::pos2(x, row.min.y), egui::pos2(x + w, row.max.y));
        self.workspace_switch(ui, at, names);
        let name = egui::Rect::from_min_max(egui::pos2(from, row.min.y), egui::pos2(x - 10.0, row.max.y));
        let mut ui = part(ui, name, along, "breadcrumb");
        ui.set_clip_rect(name.intersect(ui.clip_rect()));
        let ui = &mut ui;
        {
            let mut path: Vec<String> = Vec::new();
            for k in ["project", "shot"] {
                if let Some(s) = info[k].as_str() {
                    path.push(s.to_owned());
                }
            }
            path.push(self.comp_name());
            let dot = self.session.unsaved();
            // The dot for unsaved changes goes first in a narrow window, so
            // a long name can't push it out.
            let unsaved = |ui: &mut egui::Ui| {
                ui.label(RichText::new("•").color(token::ACCENT)).on_hover_text("Unsaved changes");
            };
            let first = name.width() < 220.0;
            if dot && first {
                unsaved(ui);
            }
            // Only earlier levels are interactive, as in the graph panel.
            let mut to = None;
            let mut crumb = |ui: &mut egui::Ui, name: &str, level: Level| {
                let label = egui::Label::new(RichText::new(name).family(theme::semibold())).truncate();
                if level == self.graph.level() {
                    ui.add(label);
                } else if ui
                    .add(label.sense(egui::Sense::click()))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(if level == Level::Root { "Go to Main graph" } else { name })
                    .clicked()
                {
                    to = Some(level);
                }
            };
            crumb(ui, &path.join(" › "), Level::Root);
            for (g, name) in self.graph.group_path(self.session.comp()) {
                ui.label(RichText::new("›").color(token::MUTED));
                crumb(ui, name, Level::In(g));
            }
            if let Some(l) = to {
                self.show_level(l);
            }
            if dot && !first {
                unsaved(ui);
            }
        }
    }

    /// The header's right: Lessons, what becomes of agents' edits, and the
    /// changes to review.
    fn header_right(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        self.learn_button(ui);
        self.edit_policy(ui);
        let n = self.session.changesets().count();
        if n > 0 {
            let text = RichText::new(format!("{n} to review")).color(token::STAGED);
            let r = ui.add(egui::Button::new(text).frame_when_inactive(false)).on_hover_text("Changes waiting for you");
            if r.clicked() {
                // The artist's own trial is in Properties; an agent's step
                // is in its chat.
                let own = self.session.changesets().all(|c| c.owner == "ui");
                self.show_pane(if own { Pane::Properties } else { Pane::Assistant });
            }
        }
    }

    fn menu(&mut self, ui: &mut egui::Ui) {
        const MENUS: [&str; 7] = ["File", "Edit", "View", "Node", "Viewer", "Window", "Help"];
        let mut act: Option<Action> = None;
        let (mut example, mut lesson, mut unsaved) = (None, None, None);
        let mut library = false;
        let ctx = ui.ctx().clone();
        let mut add: Option<Ask> = None;
        let mut help: Option<&str> = None;
        // The bar takes the whole row unless it is given only what its
        // titles need.
        let font = egui::TextStyle::Button.resolve(ui.style());
        let pad = 2.0 * ui.spacing().button_padding.x + ui.spacing().item_spacing.x;
        let width: f32 = MENUS
            .iter()
            .map(|m| ui.painter().layout_no_wrap((*m).to_owned(), font.clone(), token::TEXT).size().x + pad)
            .sum();
        let size = egui::vec2(width, ui.available_height());
        ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                let item = |ui: &mut egui::Ui, keys: &Keys, a: Action| -> bool {
                    let mut b = egui::Button::new(a.label());
                    if let Some(s) = keys.shortcut(a) {
                        b = b.shortcut_text(s.text());
                    }
                    ui.add(b).clicked()
                };
                ui.menu_button("File", |ui| {
                    for a in [Action::New, Action::Open] {
                        if item(ui, &self.keys, a) {
                            act = Some(a);
                        }
                    }
                    if ui
                        .button("Media & relink…")
                        .on_hover_text("Check Reads and preview replacement files or folders")
                        .clicked()
                    {
                        self.playing = None;
                        self.media.show();
                        ui.close();
                    }
                    ui.menu_button("Open an example", |ui| {
                        for e in protostar_commands::examples::EXAMPLES {
                            let Ok(c) = e.content() else { continue };
                            if ui.button(&c.label).on_hover_text(&c.summary).clicked() {
                                example = Some(e.id);
                            }
                        }
                    });
                    if let Some(id) = crate::lessons::menu(ui) {
                        lesson = Some(id);
                    }
                    let tip = "Every lesson: built in, sent to you, or made by you.";
                    library |= ui.button("Lesson library…").on_hover_text(tip).clicked();
                    // The list is read from disk, so only while its menu is open.
                    ui.menu_button("Open a comp never saved", |ui| {
                        let kept = self.session.never_saved();
                        if kept.is_empty() {
                            ui.label(RichText::new("None. Comps you don't save are kept here.").color(token::MUTED));
                        }
                        for k in kept.into_iter().take(12) {
                            if ui.button(format!("Changed {}", ago(k.changed))).clicked() {
                                unsaved = Some(k.path);
                            }
                        }
                    });
                    ui.separator();
                    for a in [Action::Save, Action::SaveVersion] {
                        if item(ui, &self.keys, a) {
                            act = Some(a);
                        }
                    }
                    if ui.button("Save as…").clicked() {
                        self.ask_path(true);
                    }
                    ui.separator();
                    if item(ui, &self.keys, Action::Render) {
                        act = Some(Action::Render);
                    }
                });
                ui.menu_button("Edit", |ui| {
                    for a in [
                        Action::Undo,
                        Action::Redo,
                        Action::Duplicate,
                        Action::Delete,
                        Action::Group,
                        Action::SwapInputs,
                        Action::AddBackdrop,
                    ] {
                        if item(ui, &self.keys, a) {
                            act = Some(a);
                        }
                    }
                });
                ui.menu_button("View", |ui| {
                    let mut on = self.layout.thumbnails;
                    if ui.checkbox(&mut on, "Pictures on nodes").changed() {
                        self.show_pictures(on);
                    }
                    ui.separator();
                    for a in [
                        Action::ViewGraph,
                        Action::ViewLayers,
                        Action::ViewSplit,
                        Action::Curves,
                        Action::FocusViewer,
                        Action::FocusWorkArea,
                        Action::FrameAll,
                        Action::FrameSelected,
                    ] {
                        if item(ui, &self.keys, a) {
                            act = Some(a);
                        }
                    }
                });
                // Every node, by the shelf's kinds, and the recipes.
                ui.menu_button("Node", |ui| {
                    for (i, (name, _)) in crate::graph::SHELF.iter().enumerate().skip(1) {
                        ui.menu_button(*name, |ui| {
                            if i == crate::graph::SHELF.len() - 1 {
                                for r in self.session.recipes().usable() {
                                    if ui.button(&r.label).on_hover_text(&r.summary).clicked() {
                                        add = Some(Ask::Recipe { id: r.id.clone(), pos: None });
                                    }
                                }
                                return;
                            }
                            for m in crate::graph::shelf_nodes(&self.registry, i) {
                                let mut b = egui::Button::new(crate::props::type_name(&m));
                                if let Some(k) = self.keys.node_key(&m.id) {
                                    b = b.shortcut_text(k.text());
                                }
                                if ui.add(b).on_hover_text(crate::graph::node_tip(&m)).clicked() {
                                    let ty = m.type_ref().to_string();
                                    add = Some(if m.id == "protostar.read" { Ask::NewRead } else { Ask::Add(ty) });
                                }
                            }
                        });
                    }
                    ui.separator();
                    let find = egui::Button::new("Find any node…").shortcut_text("Tab");
                    if ui.add(find).clicked() {
                        act = Some(Action::CommandBar);
                    }
                });
                ui.menu_button("Viewer", |ui| {
                    for a in [
                        Action::Play,
                        Action::PlayBack,
                        Action::PlayWhenReady,
                        Action::CacheRange,
                        Action::ClearCache,
                        Action::RangeIn,
                        Action::RangeOut,
                        Action::PrevKey,
                        Action::NextKey,
                        Action::Wipe,
                        Action::UpdateViewer,
                        Action::CycleUpdate,
                    ] {
                        if item(ui, &self.keys, a) {
                            act = Some(a);
                        }
                    }
                });
                ui.menu_button("Window", |ui| self.layout_items(ui));
                ui.menu_button("Help", |ui| {
                    if item(ui, &self.keys, Action::Learn) {
                        act = Some(Action::Learn);
                    }
                    if ui.button("The book of lessons").on_hover_text("Every lesson, in your browser.").clicked() {
                        help = Some("book");
                    }
                    if ui.button("Ask the assistant").clicked() {
                        help = Some("assistant");
                    }
                    ui.separator();
                    if ui.button("About ProtoStar").clicked() {
                        help = Some("about");
                    }
                });
            });
        });
        if let Some(a) = add {
            self.answer(vec![a], &ctx);
        }
        match help {
            Some("book") => self.open_book(&ctx),
            Some("assistant") => self.show_pane(Pane::Assistant),
            Some("about") => self.toasts.push(Toast {
                text: format!("ProtoStar {}", env!("CARGO_PKG_VERSION")),
                hint: Some("An open-source node compositor. Code: MIT or Apache-2.0; lessons: CC BY 4.0.".into()),
                colour: token::TEXT,
                recovered: 0,
            }),
            _ => {}
        }
        if let Some(a) = act {
            self.act(a, &ctx);
        }
        if let Some(id) = example {
            self.open_example(id);
        }
        if let Some(id) = lesson {
            self.open_lesson(id);
        }
        if library {
            self.open_library(None);
        }
        if let Some(p) = unsaved {
            self.open_kept(&p);
        }
    }

    /// Opens an example comp, with what it teaches above it.
    pub fn open_example(&mut self, id: &str) {
        let Some(r) = self.send(json!({"cmd": "example.open", "id": id})) else { return };
        let e = &r["example"];
        self.frame = e["frame"].as_f64().unwrap_or(self.frame);
        let said = |k: &str| e[k].as_str().unwrap_or_default().to_owned();
        self.toasts.push(Toast {
            text: said("label"),
            hint: Some(format!("{} Compare viewer slots 1 and 2.", said("summary"))),
            colour: token::TEXT,
            recovered: 0,
        });
    }

    fn open_kept(&mut self, path: &std::path::Path) {
        self.offered = None;
        self.send(json!({"cmd": "session.open", "path": path.to_string_lossy()}));
    }

    /// Offers the comp left behind unsaved, once.
    fn offer(&mut self, ui: &mut egui::Ui) {
        let Some(k) = self.offered.clone() else { return };
        egui::Frame::new().fill(token::SURFACE_2).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Previous session available").color(token::TEXT));
                ui.label(RichText::new(format!("· {}", ago(k.changed))).color(token::MUTED));
                ui.add_space(8.0);
                if ui.small_button("Review recovery").on_hover_text("Open the comp you left without saving").clicked() {
                    self.open_kept(&k.path);
                }
                if ui.small_button("Later").on_hover_text("It stays under File, Open a comp never saved.").clicked() {
                    self.offered = None;
                }
            });
        });
    }

    fn toasts(&mut self, ui: &mut egui::Ui) {
        let mut close = None;
        let mut discard = None;
        for (i, t) in self.toasts.iter().enumerate() {
            egui::Frame::new().fill(token::SURFACE_2).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&t.text).color(t.colour));
                    if let Some(h) = &t.hint {
                        ui.label(RichText::new(h).color(token::MUTED));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Close").clicked() {
                            close = Some(i);
                        }
                        if t.recovered > 0 && ui.small_button("Discard the recovered edits").clicked() {
                            discard = Some((i, t.recovered));
                        }
                    });
                });
            });
        }
        if let Some((i, n)) = discard {
            for _ in 0..n {
                self.send(json!({"cmd": "undo"}));
            }
            self.toasts.remove(i);
        } else if let Some(i) = close {
            self.toasts.remove(i);
        }
    }

    /// Whether the graph has the keys: the pointer was last over it, and it
    /// is on screen.
    pub fn graph_has_focus(&self, ctx: &egui::Context) -> bool {
        self.keys_pane == Some(Pane::Graph) && self.graph_drawn + 2 >= ctx.cumulative_pass_nr()
    }

    /// Whether the keys go to `pane`: the pointer was last over it.
    pub(crate) fn has_keys(&self, pane: Pane) -> bool {
        self.keys_pane == Some(pane)
    }

    /// One pane's contents.
    pub(crate) fn pane(&mut self, ui: &mut egui::Ui, pane: Pane) -> Vec<Ask> {
        let mut asks = Vec::new();
        let area = ui.available_rect_before_wrap();
        if let Some(p) = ui.input(|i| i.pointer.hover_pos()).filter(|p| area.contains(*p)) {
            // A menu that hangs over this pane is the one's it opened from,
            // and so are the keys after a click in it.
            let clear = |from: egui::Pos2| from.distance(p) > 24.0 || ui.input(|i| i.pointer.any_pressed());
            if ui.ctx().layer_id_at(p).is_some_and(|l| l != ui.layer_id()) {
                self.over_menu = Some(p);
            } else if self.over_menu.is_none_or(clear) {
                self.over_menu = None;
                self.keys_pane = Some(pane);
            }
        }
        if pane == Pane::Graph {
            self.graph_drawn = ui.ctx().cumulative_pass_nr();
        }
        match pane {
            Pane::Viewer => {
                ui.painter().rect_filled(area, 0.0, token::BG);
                asks = self.viewer_zone(ui);
            }
            Pane::Graph => self.graph_view(ui, &mut asks),
            Pane::Layers => {
                ui.painter().rect_filled(area, 0.0, token::SURFACE_1);
                asks = self.layers_view(ui);
            }
            _ => {
                ui.painter().rect_filled(area, 0.0, token::SURFACE_1);
                let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(area.shrink(10.0)).id_salt(pane.label()));
                ui.set_clip_rect(area.intersect(ui.clip_rect()));
                match pane {
                    Pane::Properties => self.properties(&mut ui, &mut asks),
                    Pane::Assistant => self.assistant_tab(&mut ui, &mut asks),
                    Pane::Recipes => self.recipes(&mut ui, &mut asks),
                    _ => self.history(&mut ui, &mut asks),
                }
            }
        }
        asks
    }

    /// The graph, the timeline or both, over the whole window.
    fn work_area(&mut self, ui: &mut egui::Ui) -> Vec<Ask> {
        let area = ui.available_rect_before_wrap();
        let shown: Vec<Pane> = [Pane::Graph, Pane::Layers].into_iter().filter(|p| self.layout.shows(*p)).collect();
        let shown = if shown.is_empty() { vec![Pane::Graph] } else { shown };
        let h = area.height() / shown.len() as f32;
        let mut asks = Vec::new();
        for (i, p) in shown.into_iter().enumerate() {
            let at = egui::Rect::from_min_size(area.min + egui::vec2(0.0, h * i as f32), egui::vec2(area.width(), h));
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(at).id_salt(p.label()));
            asks.extend(self.pane(&mut ui, p));
        }
        asks
    }

    fn layers_view(&mut self, ui: &mut egui::Ui) -> Vec<Ask> {
        let comp = self.session.comp();
        self.layers.prune(comp, &self.selection);
        let slot = comp.viewer.slots.get(&self.viewer.shown.to_string()).copied();
        let active = self.active();
        let scene = LayersScene {
            active: active.as_ref(),
            comp,
            registry: &self.registry,
            top: slot.filter(|id| comp.node(*id).is_some()).or(self.selection.last().copied()),
            selection: &self.selection,
            shown: self.inspected(),
            frame: self.frame,
            range: self.range(),
            kept: self.viewer.kept(),
        };
        let area = ui.available_rect_before_wrap();
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).id_salt("layers view"));
        let asks = self.layers.ui(&mut child, &scene);
        let connections = self.layers.arrange == Arrange::Connections;
        if connections != self.layout.connections {
            self.layout.connections = connections;
            self.save_layout();
        }
        asks
    }

    fn graph_view(&mut self, ui: &mut egui::Ui, asks: &mut Vec<Ask>) {
        let thumbs = if self.layout.thumbnails { self.viewer.thumbs.textures() } else { BTreeMap::new() };
        let shown = self.shown_changeset();
        let badges = self.badges();
        let staged = shown.as_ref().and_then(|id| {
            let set = self.session.changesets().find(|c| c.id == id)?;
            Some((set.staged, &self.changes.get(id)?.1))
        });
        let target = self.active();
        let scene = GraphScene {
            props: PropScene {
                grain: None,
                comp: self.session.comp(),
                registry: &self.registry,
                recipes: self.session.recipes(),
                frame: self.frame,
                screen: self.screen.as_ref().map(|(_, s)| s),
                probe: self.probed_colour(),
                footage: None,
                names: Names::of(&self.viewer, self.session.comp(), &self.found),
                renders: None,
                images: Some(&self.images),
                target: target.as_ref(),
                roto: None,
            },
            selection: &self.selection,
            staged,
            thumbs: self.layout.thumbnails.then_some(&thumbs),
            badges: &badges,
        };
        // Its own child, so its clip and cursor don't reach the panel.
        let area = ui.available_rect_before_wrap();
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).id_salt("graph view"));
        asks.extend(self.graph.ui(&mut child, &scene, &mut self.fields));
        if std::mem::take(&mut self.graph.pictures_switched) {
            self.show_pictures(!self.layout.thumbnails);
        }
    }

    /// Turns the nodes' pictures on or off. Off, the ones made are let go,
    /// so a big graph holds none on the GPU, and no more are rendered.
    pub(crate) fn show_pictures(&mut self, on: bool) {
        self.layout.thumbnails = on;
        if !on {
            self.viewer.forget_pictures();
        }
        self.save_layout();
    }

    // ---- Change sets ----------------------------------------------------

    /// The change set drawn in the graph: the one picked, or the first.
    pub(crate) fn shown_changeset(&self) -> Option<String> {
        let picked = self.session.changesets().find(|c| Some(c.id) == self.changeset.as_deref());
        picked.or_else(|| self.session.changesets().next()).map(|c| c.id.to_owned())
    }

    /// Draws this change set's ghosts, and shows it in Properties.
    pub(crate) fn show_changeset(&mut self, id: &str) {
        self.changeset = Some(id.to_owned());
        self.refresh_changes();
    }

    /// What an open change set changes, once that is worked out.
    pub(crate) fn changes_of(&self, id: &str) -> Option<&Changes> {
        self.changes.get(id).map(|(_, c)| c)
    }

    /// Works out what each open change set changes, when it has changed.
    pub(crate) fn refresh_changes(&mut self) {
        let mut changes = BTreeMap::new();
        for set in self.session.changesets() {
            let known = self.changes.get(set.id).filter(|(rev, _)| *rev == set.rev);
            let c = match known {
                Some((_, c)) => c.clone(),
                None => match Comp::from_text(&set.base.to_string()) {
                    Ok(base) => changes::between(&base, set.staged, &self.registry),
                    Err(_) => Changes::default(),
                },
            };
            changes.insert(set.id.to_owned(), (set.rev, c));
        }
        self.changes = changes;
    }

    /// What the probe last read from `rgba`, as a colour.
    pub(crate) fn probed_colour(&self) -> Option<[f64; 3]> {
        let p = self.viewer.probe.as_ref().filter(|p| p.layer == "rgba" && p.values.len() >= 3)?;
        Some([p.values[0], p.values[1], p.values[2]])
    }

    /// The working space's way to the screen and back, for swatches.
    fn refresh_screen(&mut self) {
        let want = self.session.comp().settings.colour.clone();
        if self.screen.as_ref().is_some_and(|(c, _)| *c == want) {
            return;
        }
        self.screen = self.viewer.colour(&want.config).ok().and_then(|c| {
            let to = c.convert(&want.working, "lin_rec709").ok()?;
            let from = c.convert("lin_rec709", &want.working).ok()?;
            Some((want, ScreenColour { to, from }))
        });
    }

    fn viewer_zone(&mut self, ui: &mut egui::Ui) -> Vec<Ask> {
        let dragging = self.session.in_transaction();
        let [first, last] = self.range();
        let scene = Scene {
            comp: self.session.comp(),
            registry: &self.registry,
            generation: self.generation,
            rev: self.session.rev(),
            dragging,
            frame: self.frame,
            preview: self.session.previewed(),
            compare_on: self.compare_on(),
            selection: &self.selection,
            range: [first, last],
            playing: self.playing.map(|step| Playing { first, last, step }),
            checking_media: self.studio.is_none() && self.media.checking_for_play(),
            editing: self.inspected(),
            // A wider one than the viewer's could be.
            ruled: self.focus == Focus::None && self.layers.shown && self.layers.ruled > ui.available_width(),
        };
        let asks = self.viewer.ui(ui, &scene);
        let rescreen = self.viewer.display != self.layout.display || self.viewer.view != self.layout.view;
        if self.layout.thumbnails {
            let mut wanted = self.graph.visible.clone();
            wanted.extend(self.viewer.parts(&scene).into_iter().filter_map(|p| Some(p.from?.0)));
            self.viewer.picture(&scene, &wanted);
        }
        let mut out = asks.panel;
        if let Some(q) = asks.sample {
            let reply = self.session.handle(q.clone(), "ui");
            if let Some(id) = asks.sample_for {
                let layer = q["layers"][0].as_str().unwrap_or("rgba");
                let sample = &reply["result"]["layers"][layer];
                let values = sample["points"][0]["value"].as_array();
                let component = |name: &str| {
                    let i = sample["channels"].as_array()?.iter().position(|v| v == name)?;
                    values?.get(i)?.as_f64()
                };
                if let (Some(r), Some(g), Some(b)) = (component("r"), component("g"), component("b")) {
                    if self.session.comp().node(id).is_some_and(|n| n.ty.is("protostar.hue-correct")) {
                        crate::hue_panel::picked(ui.ctx(), id, [r as f32, g as f32, b as f32]);
                    } else {
                        out.push(Ask::send(
                            json!({"cmd":"param.set","node":id,"param":"screen_colour","frame":q["frame"],
                            "value":[r,g,b,1.0]}),
                        ));
                    }
                } else {
                    self.toasts.push(Toast {
                        text: "Could not sample the source plate.".into(),
                        hint: reply["error"]["message"].as_str().map(str::to_owned),
                        colour: token::ERROR,
                        recovered: 0,
                    });
                }
            } else if reply["ok"] == json!(true) {
                self.viewer.probed(&q, &reply["result"]);
            }
        }
        out.extend(asks.commands.into_iter().map(Ask::send));
        // Once a drag of it ends, not at each step.
        if (self.viewer.room.gb != self.layout.cache_gb
            || self.viewer.room.look_ahead != self.layout.look_ahead
            || self.viewer.room.proxy_gb != self.layout.proxy_gb)
            && !ui.input(|i| i.pointer.any_down())
        {
            self.layout.cache_gb = self.viewer.room.gb;
            self.layout.look_ahead = self.viewer.room.look_ahead;
            self.layout.proxy_gb = self.viewer.room.proxy_gb;
            self.save_layout();
        }
        if rescreen {
            (self.layout.display, self.layout.view) = (self.viewer.display.clone(), self.viewer.view.clone());
            self.save_layout();
        }
        out
    }

    fn prompts(&mut self, ctx: &egui::Context) {
        let Some(prompt) = self.prompt.clone() else { return };
        match prompt {
            Prompt::Path { what, mut text } => {
                let mut done = None;
                let mut cancel = false;
                egui::Modal::new(egui::Id::unique("path")).show(ctx, |ui| {
                    ui.heading(what.heading());
                    let kind = if what.lesson() { "A .pslesson file's path" } else { "A .comp file's path" };
                    let r = ui.add(egui::TextEdit::singleline(&mut text).hint_text(kind).desired_width(420.0));
                    r.clone().accessible_name("Path");
                    r.request_focus();
                    ui.horizontal(|ui| {
                        if ui.button(if what.saves() { "Save" } else { "Open" }).clicked()
                            || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                        {
                            done = Some(text.clone());
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
                if let Some(t) = done {
                    self.prompt = None;
                    self.take_path(&what, Path::new(&t));
                } else if cancel {
                    self.prompt = None;
                } else {
                    self.prompt = Some(Prompt::Path { what, text });
                }
            }
            Prompt::Unfinished(next) => self.unfinished(*next, ctx),
            Prompt::YouTube(id) => {
                let Some(node) =
                    self.session.comp().node(id).filter(|n| n.ty.is("protostar.write") && !self.renders.busy(id))
                else {
                    self.prompt = None;
                    return;
                };
                let mut apply = false;
                let mut cancel = false;
                let modal = egui::Modal::new(egui::Id::unique("youtube lut")).show(ctx, |ui| {
                    ui.set_max_width(390.);
                    ui.heading("Turn off Bake LUT for YouTube SDR?");
                    ui.label(format!("{} will use the default Rec.709 view for a local H.264 High MP4. The comp LUT, Viewer and audio settings stay as they are.", node.name));
                    ui.horizontal(|ui| {
                        cancel = ui.button("Cancel").clicked();
                        apply = ui.add(crate::theme::main_button("Apply preset")).clicked();
                    });
                });
                if apply || cancel || modal.should_close() {
                    self.prompt = None;
                }
                if apply {
                    let ask = render::MoviePreset::YouTube.apply(node, id);
                    self.answer(vec![ask], ctx);
                }
            }
            Prompt::Replace { node, first, last, count, path } => {
                let mut answer = None;
                let modal = egui::Modal::new(egui::Id::unique("replace")).show(ctx, |ui| {
                    ui.set_max_width(460.0);
                    ui.heading(if count == 1 { "Replace this file?" } else { "Replace these files?" });
                    let there = match count {
                        _ if movie::is_movie(Path::new(&path)) => "This movie is",
                        1 => "1 of these frames is",
                        n => &format!("{n} of these frames are"),
                    };
                    ui.label(format!("{there} already there:"));
                    ui.label(RichText::new(&path).monospace().color(token::MUTED));
                    ui.horizontal(|ui| {
                        if ui.button("Replace").clicked() {
                            answer = Some(true);
                        }
                        if ui.button("Cancel").clicked() {
                            answer = Some(false);
                        }
                    });
                });
                let answer = answer.or(modal.should_close().then_some(false));
                if answer.is_some() {
                    self.prompt = None;
                }
                if answer == Some(true) {
                    self.render(node, first, last, true);
                }
            }
        }
    }

    fn track_stamp(&self) -> Option<crate::tracker::Stamp> {
        if self.playing.is_some() || self.session.in_transaction() {
            return None;
        }
        Some(crate::tracker::Stamp {
            node: self.selected()?,
            doc: (self.generation, self.session.rev()),
            frame: self.frame,
        })
    }

    fn track(&mut self, ctx: &egui::Context, node: Id, end: i64) {
        self.playing = None;
        self.answer(vec![Ask::Select(vec![node])], ctx);
        let Some(stamp) = self.track_stamp() else {
            return;
        };
        let comp = self.session.comp();
        match self.viewer.colour(&comp.settings.colour.config) {
            Ok(colour) => {
                let with =
                    crate::images::With { engine: self.viewer.engine().0, registry: self.registry.clone(), colour };
                self.tracking.start(ctx, stamp, end, comp.clone(), with);
            }
            Err(e) => crate::tracker::notify(ctx, node, e, true),
        }
    }

    fn finish_tracking(&mut self, ctx: &egui::Context) {
        if let Some((id, last, request)) = self.tracking.poll(ctx, self.track_stamp()) {
            if self.send(request).is_some() {
                self.frame = last as f64;
            } else {
                crate::tracker::notify(ctx, id, "Couldn't save the run. Your track is unchanged.".into(), true);
            }
        }
    }

    fn refresh_media(&mut self) {
        self.tracking.invalidate();
        self.playing = None;
        self.viewer.update_now();
        self.viewer.forget_files();
        self.footage = None;
        self.found.clear();
        self.images.invalidate();
        self.props.coverage = None;
    }

    fn check_media(&mut self, ctx: &egui::Context) {
        if self.studio.is_some() || self.session.in_transaction() {
            return;
        }
        let stamp = (self.generation, self.session.rev());
        if self.media.open {
            // Relinking can replace a pending preflight with a preview.
            self.viewer.cancel_preparation();
        }
        let update = self.media.poll(ctx, self.session.comp(), stamp, self.playing.is_some());
        if !update.relink.is_empty() {
            match self.together("Relink media", update.relink) {
                Ok(()) => {
                    self.media.close();
                    // Observe the new paths before the next Viewer draw.
                    self.media.sync(self.session.comp(), (self.generation, self.session.rev()));
                    self.refresh_media();
                    ctx.request_repaint();
                }
                Err(e) => self.media.error = Some(e.line()),
            }
        } else if update.invalidate {
            self.refresh_media();
        }
    }

    /// One frame of the whole window.
    pub fn frame_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        // Keys, unless a field is being typed in: Tab must not move focus.
        let now = ctx.input(|i| i.time);
        match self.gesture.as_ref().map(|g| g.until) {
            Some(None) if !ctx.input(|i| i.pointer.any_down()) => self.end_gesture(),
            Some(Some(t)) if now > t => self.end_gesture(),
            Some(Some(t)) => ctx.request_repaint_after(std::time::Duration::from_secs_f64(t - now + 0.01)),
            _ => {}
        }
        self.serve_clients(&ctx);
        // Its turn waits while a lesson is made: it works on the comp that
        // is put aside.
        if self.studio.is_none() {
            self.run_assistant(&ctx);
        }
        self.checks_done();
        let session = &mut self.session;
        self.renders.refresh(|job| session.handle(json!({"cmd": "render.status", "job": job}), "ui")["result"].take());
        if self.renders.jobs.iter().any(render::Job::running) {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        self.refresh_changes();
        self.refresh_screen();
        self.finish_tracking(&ctx);
        self.viewer.grain.update(&ctx, self.inspected(), self.session.rev(), self.frame, self.playing.is_some());
        let typing = std::mem::replace(&mut self.typing, ctx.egui_wants_keyboard_input()) || self.typing;
        let helped = self.studio.as_ref().is_some_and(|s| s.help.on());
        let over = self.library.on || self.library.dialog.is_some() || helped || self.media.open;
        if self.prompt.is_none() && self.picking.is_none() && self.form.is_none() && !self.bar.open && !typing && !over
        {
            if ctx.input(|i| i.key_pressed(egui::Key::Tab)) {
                ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
            }
            // While a shape is drawn, Backspace takes its last point too.
            let back = |i: &mut egui::InputState| i.consume_key(egui::Modifiers::NONE, egui::Key::Backspace);
            if self.viewer.roto.draw && ctx.input_mut(back) {
                self.viewer.roto.take_back();
            }
            for a in self.keys.pressed(&ctx, self.graph_has_focus(&ctx)) {
                self.act(a, &ctx);
            }
        }
        let dropped = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect::<Vec<_>>());
        if !dropped.is_empty() {
            self.drop_files(&dropped, ctx.pointer_latest_pos());
        }

        self.check_media(&ctx);
        self.sync_roto();

        let title = match &self.studio {
            Some(_) => "Create lesson — ProtoStar".to_owned(),
            None => format!("{} — ProtoStar", self.comp_name()),
        };
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }

        let bar = egui::Frame::new().fill(token::WINDOW).inner_margin(egui::Margin::symmetric(8, 4));
        let making = self.studio.is_some();
        egui::Panel::top("header")
            .exact_size(42.0)
            .show_separator_line(false)
            .frame(bar)
            .show(ui, |ui| if making { self.studio_bar(ui) } else { self.header(ui) });
        if !making && !self.library.on {
            self.media.notice(ui);
        }
        if self.offered.is_some() && !making {
            egui::Panel::top("offer").frame(egui::Frame::new().fill(token::SURFACE_1)).show(ui, |ui| self.offer(ui));
        }
        if !self.toasts.is_empty() {
            egui::Panel::top("toasts").frame(egui::Frame::new().fill(token::SURFACE_1)).show(ui, |ui| self.toasts(ui));
        }
        if !self.renders.jobs.is_empty() {
            let bar = egui::Frame::new().fill(token::SURFACE_1);
            egui::Panel::top("renders").frame(bar).show(ui, |ui| self.render_strip(ui));
        }
        if self.files_asked() {
            let bar = egui::Frame::new().fill(token::SURFACE_1);
            egui::Panel::top("files question").frame(bar).show(ui, |ui| self.files_question(ui));
        }
        let plain = egui::Frame::new().fill(token::WINDOW);
        if self.library.on {
            // Over the panes, which wait as they are.
            egui::CentralPanel::no_frame().frame(plain).show(ui, |ui| self.library_screen(ui));
            self.prompts(&ctx);
            return;
        }
        if self.studio.is_some() {
            egui::CentralPanel::no_frame().frame(plain).show(ui, |ui| self.studio_screen(ui));
            self.graph.learning = true;
            let (recipes, comp) = (self.session.recipes(), self.session.comp());
            if let Some(run) = self.bar.ui(&ctx, &self.keys, &self.registry, recipes, comp, false) {
                self.run(run, &ctx);
            }
            self.prompts(&ctx);
            return;
        }
        if self.learn.on {
            let room = plain.inner_margin(egui::Margin { left: 6, right: 0, top: 0, bottom: 6 });
            egui::Panel::left("learn")
                .frame(room)
                .resizable(true)
                .show_separator_line(false)
                .default_size((ui.available_width() * 0.27).clamp(300.0, 400.0))
                .size_range(300.0..=720.0)
                .show(ui, |ui| self.learn_column(ui));
        }
        self.graph.learning = self.learn.on;
        let mut asks = Vec::new();
        match self.focus {
            Focus::Viewer => {
                egui::CentralPanel::no_frame().frame(plain).show(ui, |ui| asks = self.pane(ui, Pane::Viewer));
            }
            Focus::WorkArea => {
                egui::CentralPanel::no_frame().frame(plain).show(ui, |ui| asks = self.work_area(ui));
            }
            Focus::None => {
                let room = plain.inner_margin(egui::Margin { left: 6, right: 6, top: 0, bottom: 6 });
                egui::CentralPanel::no_frame().frame(room).show(ui, |ui| self.docked(ui));
            }
        }
        self.answer(asks, &ctx);

        let (recipes, comp) = (self.session.recipes(), self.session.comp());
        let in_group = self.graph.level() != Level::Root;
        if let Some(run) = self.bar.ui(&ctx, &self.keys, &self.registry, recipes, comp, in_group) {
            self.run(run, &ctx);
        }
        if self.media.dialog(&ctx, &self.session.comp().settings.variables, self.file_dialogs) {
            self.refresh_media();
            ctx.request_repaint();
        }
        self.recipe_form(&ctx);
        self.footage_picker(&ctx);
        self.prompts(&ctx);
    }

    fn recipe_form(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.form.take() else { return };
        match form.ui(ctx, self.session.comp(), &self.registry, self.session.recipes()) {
            FormOut::Open => self.form = Some(form),
            FormOut::Cancel => {}
            FormOut::Apply(request) => match self.try_send(request) {
                Ok(r) => {
                    if let Ok(g) = serde_json::from_value::<Id>(r["group"].clone()) {
                        self.selection = vec![g];
                        self.graph.frame(Vec::new());
                    }
                }
                Err(r) => {
                    form.error = Some(r.line());
                    self.form = Some(form);
                }
            },
        }
    }

    /// Runs a command bar result.
    pub fn run(&mut self, run: Run, ctx: &egui::Context) {
        match run {
            run @ (Run::AddNode(_) | Run::Recipe(_) | Run::Select(_)) if self.viewer.roto.unfinished() => {
                self.prompt = Some(Prompt::Unfinished(Box::new(Next::Run(run))));
            }
            Run::Action(a) => self.act(a, ctx),
            Run::Select(id) => {
                if let Some(l) = self.session.comp().level_of(id) {
                    self.graph.show_level(l);
                }
                self.selection = vec![id];
                self.graph.frame(vec![id]);
            }
            Run::Recipe(id) => self.open_form(&id, None),
            // A Read is nothing without its files.
            Run::AddNode(ty) if ty.is("protostar.read") && self.file_dialogs => {
                self.pick_footage(files::For::NewRead, ctx);
            }
            Run::AddNode(ty) => self.add_node(&ty, Some(self.bar.at())),
        }
    }

    /// Adds a node after the selection, or at `at` or the middle of the view.
    /// After a node it goes into its wire, as in Nuke: below it, taking its
    /// output, and giving its own to what the selected node fed. Nodes below
    /// move down to make room, in the same undo step.
    fn add_node(&mut self, ty: &protostar_graph::TypeRef, at: Option<egui::Pos2>) {
        use protostar_graph::OutputSpec;
        use protostar_graph::registry::{DOT, OUTPUT};
        let mut req = json!({"cmd": "node.add", "type": ty.to_string()});
        let comp = self.session.comp();
        let pictures = self.layout.thumbnails;
        let label = self.registry.get(ty).map_or("Node", |m| m.label.as_str()).to_owned();
        let new = Node::new(&format!("{label}1"), ty.clone());
        let mut pos = self.graph.place(at);
        let mut push: Option<(Vec<Id>, f64)> = None;
        let mut into = false;
        if let Some((sel, n)) = self.selected().and_then(|s| Some((s, comp.node(s)?))) {
            let m = self.registry.get(ty);
            let outs = comp.ports(&self.registry, sel).map(|p| p.outputs).unwrap_or_default();
            // An inverted matte is for one place, so it takes the output that
            // is a matte, and changes no wire: a new branch (ADR 0067).
            let branch = ty.is(INVERT_ALPHA);
            let matte = |t| m.is_some_and(|m| m.inputs.iter().any(|(_, i)| i.ty.accepts(t)));
            let out = outs.into_iter().find(|(_, t)| !branch || matte(*t));
            let fits = m.zip(out).and_then(|(m, (port, t))| {
                if ty.id == OUTPUT {
                    // A group's Output gives out what it is given.
                    req["params"] = json!({"type": t.as_str()});
                    return Some(("in".to_owned(), port, t));
                }
                if ty.id == DOT {
                    return Some(("in".to_owned(), port, t));
                }
                m.inputs.iter().find(|(_, i)| i.ty.accepts(t)).map(|(i, _)| (i.clone(), port, t))
            });
            if let (Some((input, port, t)), Some(m)) = (fits, m) {
                req["inputs"] = json!({ input.clone(): {"node": sel, "port": port} });
                pos = graph::below(n, &new, pictures);
                // What the new node gives: a Dot or an Output what it is given.
                let made = match m.outputs.first().map(|o| &o.1) {
                    _ if ty.id == DOT || ty.id == OUTPUT => Some(t),
                    Some(OutputSpec::Fixed(x)) => Some(*x),
                    Some(OutputSpec::Same(i)) if *i == input => Some(t),
                    Some(OutputSpec::Same(i)) => m.inputs.iter().find(|(n, _)| n == i).map(|(_, s)| s.ty),
                    None => None,
                };
                if let (Some(made), Ok(g)) = (made.filter(|_| !branch), comp.graph_at(self.graph.level())) {
                    let takes = |id: Id, i: &str| {
                        comp.node(id).is_some_and(|n| n.ty.id == DOT)
                            || comp
                                .ports(&self.registry, id)
                                .ok()
                                .and_then(|p| p.input(i).map(|s| s.ty.accepts(made)))
                                .unwrap_or(false)
                    };
                    let fed: Vec<(Id, String)> = g
                        .nodes
                        .iter()
                        .flat_map(|(id, m)| {
                            m.inputs
                                .iter()
                                .filter(|(_, s)| s.as_ref().is_some_and(|s| s.node == sel && s.port == port))
                                .map(move |(i, _)| (*id, i.clone()))
                        })
                        .filter(|(id, i)| takes(*id, i))
                        .collect();
                    if !fed.is_empty() {
                        into = true;
                        req["feeds"] = fed.iter().map(|(id, i)| json!({"node": id, "input": i})).collect();
                        // Room for it above the highest node it feeds.
                        let ids: Vec<Id> = fed.iter().map(|(id, _)| *id).collect();
                        let top =
                            ids.iter().filter_map(|id| g.nodes.get(id)).map(|m| m.pos[1]).fold(f64::INFINITY, f64::min);
                        let need = (pos[1] + graph::tall(&new, pictures) + 40.0 - top).ceil();
                        if need > 0.0 {
                            push = Some((graph::downstream(g, &ids), need));
                        }
                    }
                }
            }
        }
        if !into && let Ok(g) = comp.graph_at(self.graph.level()) {
            pos = graph::free_spot(g, pos);
        }
        req["pos"] = json!(pos);
        let level = self.level_arg();
        if let Some(g) = &level {
            req["graph"] = json!(g);
        }
        let added = match push {
            None => self.send(req),
            Some((nodes, dy)) => {
                let shift = json!({"cmd": "node.move", "nodes": nodes, "delta": [0.0, dy]});
                self.add_making_room(&format!("Add {label}"), shift, req)
            }
        };
        if let Some(r) = added
            && let Ok(id) = serde_json::from_value::<Id>(r["id"].clone())
        {
            self.selection = vec![id];
        }
    }

    // ---- Roto and Invert Alpha (ADR 0067) -------------------------------

    /// Tells the viewer's Roto tool what is selected and what it holds.
    fn sync_roto(&mut self) {
        let frame = self.frame;
        let now = self.selected().and_then(|id| {
            let node = self.session.comp().node(id).filter(|n| n.ty.is("protostar.roto"))?;
            Some((id, node.params.get("shapes")?, frame))
        });
        self.viewer.roto.sync(now);
    }

    /// Whether `ask` goes away from a shape that is begun, which would lose
    /// it.
    fn would_leave(&self, ask: &Ask) -> bool {
        let roto = &self.viewer.roto;
        let Some(node) = roto.node().filter(|_| roto.unfinished()) else { return false };
        match ask {
            Ask::Select(ids) | Ask::SelectWithKeys(ids) => ids.last() != Some(&node),
            Ask::Frame(f) => *f != self.frame,
            Ask::Level(_) | Ask::Add(_) | Ask::NewRead | Ask::Recipe { .. } => true,
            Ask::Roto { node: n, act } => *n == node && matches!(act, Act::Edit | Act::Pick(_)),
            _ => false,
        }
    }

    /// Asks what becomes of a shape that is begun, then goes on to `next`.
    fn unfinished(&mut self, next: Next, ctx: &egui::Context) {
        let Some(node) = self.viewer.roto.node().filter(|_| self.viewer.roto.unfinished()) else {
            self.prompt = None;
            return;
        };
        let n = self.viewer.roto.draft.len();
        let mut answer = None;
        let modal = egui::Modal::new(egui::Id::unique("unfinished shape")).show(ctx, |ui| {
            ui.set_max_width(380.0);
            ui.heading("Finish this shape first?");
            let name = self.session.comp().node(node).map_or("", |n| n.name.as_str());
            let points = format!("{n} point{}", if n == 1 { "" } else { "s" });
            ui.label(format!("You have placed {points} of a new shape on {name}."));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let why = "Place at least three points.";
                let finish = ui.add_enabled(n >= crate::roto::FEWEST, theme::main_button("Finish shape"));
                if finish.on_disabled_hover_text(why).clicked() {
                    answer = Some(Act::Finish);
                }
                if ui.button("Keep drawing").clicked() {
                    answer = Some(Act::Add);
                }
                if ui.button("Discard it").clicked() {
                    answer = Some(Act::Cancel);
                }
            });
        });
        let answer = answer.or(modal.should_close().then_some(Act::Add));
        let Some(answer) = answer else { return };
        self.prompt = None;
        if answer != Act::Add {
            self.roto_act(node, &answer);
            // Refused: it is still there to correct, and nothing else happens.
            if !self.viewer.roto.unfinished() {
                self.sync_roto();
                match next {
                    Next::Ask(a) => self.answer(vec![a], ctx),
                    Next::Act(a) => self.act(a, ctx),
                    Next::Run(r) => self.run(r, ctx),
                }
            }
        }
    }

    /// Does something with a Roto's shapes, for the viewer and Properties
    /// alike. What is refused is said where the artist draws, and changes
    /// nothing.
    fn roto_act(&mut self, node: Id, act: &Act) {
        let Some(n) = self.session.comp().node(node) else { return };
        let Some(value) = n.params.get("shapes") else { return };
        let done = match act {
            Act::Edit | Act::Cancel => {
                self.viewer.roto.stop_drawing();
                return;
            }
            Act::Pick(i) => {
                self.viewer.roto.pick(node, *i);
                self.touched(node, "shapes".into());
                return;
            }
            Act::Add => {
                self.playing = None;
                self.viewer.cancel_preparation();
                if self.viewer.roto.node() == Some(node) {
                    self.viewer.roto.begin();
                    self.touched(node, "shapes".into());
                    // It is drawn in the viewer, so that has to be there.
                    if self.focus == Focus::WorkArea {
                        self.focus = Focus::None;
                    }
                    if !self.layout.shows(Pane::Viewer) {
                        self.show_pane(Pane::Viewer);
                    }
                }
                return;
            }
            Act::Finish => {
                let closing = self.viewer.roto.closing(node, value, self.frame);
                closing.map(|(request, name, which)| Some((request, format!("Draw {name}"), Some(which))))
            }
            _ => crate::roto::change(node, value, self.frame, act).map(|c| c.map(|(r, label)| (r, label, None))),
        };
        let refused = match done {
            Ok(None) => return,
            Ok(Some((request, label, which))) => match self.together(&label, vec![request]) {
                Ok(()) => {
                    if let Some(which) = which {
                        self.viewer.roto.closed(which);
                    }
                    self.touched(node, "shapes".into());
                    return;
                }
                Err(r) => r.line(),
            },
            Err(why) => why,
        };
        if self.viewer.roto.node() == Some(node) && self.viewer.roto.strip.is_some() {
            self.viewer.roto.say(refused);
        } else {
            self.toasts.push(Toast { text: refused, hint: None, colour: token::WARN, recovered: 0 });
        }
    }

    /// Adds an Invert Alpha after `from`, and the selection and the viewer
    /// stay: a new branch, or into the one wire from there to `into`. Other
    /// wires from `from` stay as they are.
    fn invert_alpha(&mut self, from: Source, into: Option<(Id, String)>) {
        let comp = self.session.comp();
        let (Some(node), Some(level), Some(m)) =
            (comp.node(from.node), comp.level_of(from.node), self.registry.latest(INVERT_ALPHA))
        else {
            return;
        };
        if let Some((id, input)) = &into {
            let there = comp.node(*id).and_then(|n| n.inputs.get(input)).and_then(Option::as_ref);
            if comp.level_of(*id) != Some(level) || there != Some(&from) {
                let name = node.name.clone();
                self.hint(
                    &format!("{}.{input} no longer takes {name}'s matte.", comp.label(*id)),
                    "Nothing was changed.",
                );
                return;
            }
        }
        let ty = m.type_ref();
        let pictures = self.layout.thumbnails;
        let new = Node::new("InvertAlpha1", ty.clone());
        let mut pos = graph::below(node, &new, pictures);
        let mut req = json!({"cmd": "node.add", "type": ty.to_string(),
            "inputs": {"in": {"node": from.node, "port": from.port}}});
        let Ok(g) = comp.graph_at(level) else { return };
        let mut push = None;
        if let Some((id, input)) = &into {
            req["feeds"] = json!([{"node": id, "input": input}]);
            let need = g.nodes.get(id).map_or(0.0, |n| pos[1] + graph::tall(&new, pictures) + 40.0 - n.pos[1]).ceil();
            if need > 0.0 {
                push = Some(json!({"cmd": "node.move", "nodes": graph::downstream(g, &[*id]), "delta": [0.0, need]}));
            }
        }
        if push.is_none() {
            pos = graph::free_spot(g, pos);
        }
        req["pos"] = json!(pos);
        if let Level::In(g) = level {
            req["graph"] = json!(g);
        }
        let requests = push.into_iter().chain([req]).collect();
        if let Err(r) = self.together("Add Invert Alpha", requests) {
            self.toasts.push(Toast { text: r.text, hint: r.hint, colour: token::ERROR, recovered: 0 });
        }
    }

    /// Moves nodes down and adds one in the room made, as one undo step.
    fn add_making_room(&mut self, label: &str, shift: Json, add: Json) -> Option<Json> {
        let done = self.try_send(json!({"cmd": "txn.begin", "label": label})).and_then(|_| {
            let r = self.request(shift).and_then(|_| self.request(add));
            let end = if r.is_ok() { "txn.commit" } else { "txn.abort" };
            self.request(json!({"cmd": end}))?;
            r
        });
        match done {
            Ok(r) => Some(r),
            Err(r) => {
                self.toasts.push(Toast { text: r.text, hint: r.hint, colour: token::ERROR, recovered: 0 });
                None
            }
        }
    }
}

/// A picked file as a Read takes it: a numbered frame, `name.1001.exr`,
/// stands for its sequence, `name.####.exr`. A version, `_v002`, is not a
/// frame number.
#[must_use]
pub fn as_sequence(path: &Path) -> String {
    let s = path.to_string_lossy().replace('\\', "/");
    // A movie's number is the clip's, not a frame's.
    if movie::is_movie(path) {
        return s;
    }
    let Some((stem, ext)) = s.rsplit_once('.') else { return s };
    let digits = stem.len() - stem.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    let head = &stem[..stem.len() - digits];
    if digits >= 3 && head.ends_with(['.', '_']) && !ext.contains('/') {
        format!("{head}{}.{ext}", "#".repeat(digits))
    } else {
        s
    }
}

/// How History names a sender (ui-design.md, History).
pub(crate) fn sender_name(sender: &str) -> String {
    match sender {
        "ui" => "Artist".into(),
        "mcp:assistant" => "Assistant".into(),
        "cli" | "python" => "Script".into(),
        s => s.strip_prefix("mcp:").unwrap_or(s).to_owned(),
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.frame_ui(ui);
    }

    fn on_exit(&mut self) {
        if self.studio.is_some() {
            self.save_draft();
        }
    }
}

/// The comp to offer at start: the latest left unsaved since the last time
/// the app started, so each is offered once.
fn left_behind(folder: &std::path::Path, kept: &[Kept]) -> Option<Kept> {
    let mark = folder.join("offered");
    let before = std::fs::metadata(&mark).and_then(|m| m.modified()).ok();
    let latest = kept.first().filter(|k| before.is_none_or(|b| k.changed > b)).cloned();
    if latest.is_some() {
        let _ = std::fs::write(&mark, "");
    }
    latest
}

/// How long ago `t` was, in words.
fn ago(t: std::time::SystemTime) -> String {
    let m = t.elapsed().map_or(0, |d| d.as_secs() / 60);
    let some = |n: u64, what: &str| format!("{n} {what}{} ago", if n == 1 { "" } else { "s" });
    match m {
        0 => "just now".to_owned(),
        1..60 => some(m, "minute"),
        60..1440 => some(m / 60, "hour"),
        _ => some(m / 1440, "day"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_numbered_frame_is_its_sequence() {
        let s = |p: &str| as_sequence(Path::new(p));
        assert_eq!(s("D:/shots/plate.1001.exr"), "D:/shots/plate.####.exr");
        assert_eq!(s("D:/shots/plate_0001.exr"), "D:/shots/plate_####.exr");
        assert_eq!(s("D:/shots/bg_v002.exr"), "D:/shots/bg_v002.exr");
        assert_eq!(s("D:/shots/bg.exr"), "D:/shots/bg.exr");
        assert_eq!(s("D:/shots/clip_0001.MP4"), "D:/shots/clip_0001.MP4");
    }
}
