// SPDX-License-Identifier: MIT OR Apache-2.0
//! A session: one open comp, its revision, the undo log, transactions,
//! change sets and the journal (command-api.md). Every surface sends
//! requests here as JSON and gets the envelope back.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use json_patch::Patch;
use protostar_engine::Engine;
use protostar_gpu::GpuExecutor;
use protostar_graph::file::{journal_path, next_version};
use protostar_graph::{Comp, ErrorCode, Id, ModelError, Registry, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json, json};

use crate::analysis::Ask;
use crate::apply::apply;
use crate::keep::{Keep, Kept, kept};
use crate::learning::Learning;
use crate::library::{Edition, LessonLibrary};
use crate::query::query;
use crate::recipes::{Library, Plan};
use crate::render::Renderer;
use crate::request::{Kind, RecipeApply, Request, entry};

/// One entry of the undo log.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LogEntry {
    /// `u_0001`, kept when the entry is undone and redone.
    pub undo: String,
    /// The Edit menu's words: "Add Grade1".
    pub label: String,
    /// `ui`, `mcp:<client>`, `cli` or `python`.
    pub sender: String,
    /// The revision the entry produced.
    pub rev: u64,
    /// When, in seconds since 1970; none in a seeded session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<u64>,
    /// The requests inside it: one, or a transaction's or change set's.
    pub commands: Vec<Json>,
    pub diff: Patch,
    pub inverse: Patch,
}

#[derive(Debug)]
struct Txn {
    label: Option<String>,
    sender: String,
    before: Json,
    commands: Vec<Json>,
}

#[derive(Debug)]
struct Changeset {
    label: String,
    owner: String,
    base: Json,
    staged: Comp,
    rev: u64,
    commands: Vec<Json>,
}

/// An open change set, for the app to draw and list.
#[derive(Clone, Copy, Debug)]
pub struct ChangesetView<'a> {
    pub id: &'a str,
    pub label: &'a str,
    /// Who began it, as the log names senders.
    pub owner: &'a str,
    /// The comp's document as it was when the change set began.
    pub base: &'a Json,
    pub staged: &'a Comp,
    /// The staged copy's revision.
    pub rev: u64,
    /// How many commands it holds.
    pub commands: usize,
}

/// One line of a journal.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum JournalLine {
    Journal { journal: u32, base: String },
    Entry { entry: Box<LogEntry> },
    Undo { undo: String },
    Redo { redo: String },
}

/// An open comp and everything that changes it.
#[derive(Debug)]
pub struct Session {
    reg: Registry,
    comp: Comp,
    path: Option<PathBuf>,
    rev: u64,
    saved: Json,
    log: Vec<LogEntry>,
    redo: Vec<LogEntry>,
    next_undo: u32,
    txn: Option<Txn>,
    changesets: BTreeMap<String, Changeset>,
    next_changeset: u32,
    /// The change set the app's viewer shows beside the comp.
    preview: Option<String>,
    seed: Option<u64>,
    /// The artist's "Just do it": MCP commands apply directly.
    pub just_do_it: bool,
    /// Append the log to `<comp>.journal` while the comp has a path.
    pub journal: bool,
    /// Renders and the frame queries: the engine, colour and render jobs.
    render: Renderer,
    /// The recipes this session can apply.
    recipes: Library,
    /// Folders of recipes beyond the built-in and user ones.
    recipe_paths: Vec<PathBuf>,
    /// The artist's answer for MCP clients' calls that write outside the
    /// comp: `Some(true)` allows them, otherwise they are refused.
    pub allow_writes: Option<bool>,
    /// A copy of the comp while it has no path (ADR 0057).
    keep: Keep,
    /// The lesson library, and the lesson that is open at its edition (ADR
    /// 0063).
    lessons: Learning,
    /// Clients besides the app's own controls may use the lesson library:
    /// the artist said so when they started this session.
    pub allow_lessons: bool,
}

fn err(code: ErrorCode, message: impl Into<String>) -> ModelError {
    ModelError::new(code, message)
}

/// The error envelope.
pub fn error_json(e: &ModelError) -> Json {
    let mut error = json!({ "code": e.code.as_str(), "message": e.message });
    if let Some(p) = &e.path {
        error["path"] = json!(p);
    }
    if let Some(h) = &e.hint {
        error["hint"] = json!(h);
    }
    json!({ "ok": false, "error": error })
}

/// FNV-1a, 64 bits: the journal's check that it belongs to the file.
fn fnv64(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

fn patch_doc(doc: &mut Json, patch: &Patch) -> Result<()> {
    json_patch::patch(doc, patch).map_err(|e| err(ErrorCode::InvalidValue, format!("A diff didn't apply: {e}.")))
}

/// The paths a patch touches.
fn paths(patch: &Patch) -> Vec<String> {
    patch.0.iter().map(|op| op.path().to_string()).collect()
}

/// Whether one path is the other or holds it, by whole segments.
fn overlaps(a: &str, b: &str) -> bool {
    let holds = |outer: &str, inner: &str| {
        inner == outer || (inner.starts_with(outer) && inner.as_bytes().get(outer.len()) == Some(&b'/'))
    };
    holds(a, b) || holds(b, a)
}

/// Seconds since 1970.
fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Every id-shaped token in `v`.
fn ids_in(v: &Json, out: &mut Vec<Id>) {
    match v {
        Json::String(s) => scan_ids(s, out),
        Json::Array(items) => items.iter().for_each(|i| ids_in(i, out)),
        Json::Object(m) => {
            for (k, item) in m {
                scan_ids(k, out);
                ids_in(item, out);
            }
        }
        _ => {}
    }
}

fn scan_ids(s: &str, out: &mut Vec<Id>) {
    let b = s.as_bytes();
    let mut i = 0;
    while i + 8 <= b.len() {
        let start_ok = i == 0 || !b[i - 1].is_ascii_alphanumeric();
        let end_ok = b.get(i + 8).is_none_or(|c| !c.is_ascii_alphanumeric());
        // All eight bytes ASCII, so the slice is on character boundaries.
        if start_ok
            && end_ok
            && b[i + 1] == b'_'
            && b[i..i + 8].is_ascii()
            && let Ok(id) = serde_json::from_value::<Id>(Json::String(s[i..i + 8].to_string()))
        {
            if !out.contains(&id) {
                out.push(id);
            }
            i += 8;
            continue;
        }
        i += 1;
    }
}

fn name_of(comp: &Comp, id: Id) -> Option<String> {
    if let Some(n) = comp.node(id) {
        return Some(n.name.clone());
    }
    let mut found = None;
    let mut visit = |g: &protostar_graph::Graph| {
        if let Some(b) = g.backdrops.get(&id) {
            found = Some(b.label.clone());
        }
    };
    visit(&comp.graph);
    for (_, g) in comp.graph.groups() {
        visit(g);
    }
    found
}

/// The nearest folder at or above `dir` holding a `.proj` file.
fn project_of(dir: &Path) -> Option<PathBuf> {
    dir.ancestors()
        .find(|d| {
            std::fs::read_dir(d).ok().is_some_and(|mut entries| {
                entries.any(|e| e.ok().is_some_and(|e| e.path().extension().is_some_and(|x| x == "proj")))
            })
        })
        .map(Path::to_path_buf)
}

/// A comp as a query reads it, apart from its session: see
/// [`Session::reader`].
#[derive(Debug)]
pub struct Reader {
    reg: Registry,
    comp: Comp,
    rev: u64,
    render: Renderer,
    recipes: Library,
    lessons: Learning,
}

impl Reader {
    /// Ends a lesson's test this reader is making, from another thread.
    #[must_use]
    pub fn stop(&self) -> protostar_engine::Stop {
        self.lessons.stop.clone()
    }

    /// Answers a query that reads the comp or its frames, with the envelope
    /// [`Session::handle`] would give.
    #[must_use]
    pub fn handle(&self, mut request: Json) -> Json {
        if let Some(o) = request.as_object_mut() {
            o.remove("changeset");
            o.remove("base_rev");
        }
        let name = request["cmd"].as_str().unwrap_or_default().to_owned();
        let answer = serde_json::from_value::<Request>(request)
            .map_err(|x| err(ErrorCode::InvalidValue, format!("{name}: {x}.")).hint(format!("protostar help {name}")))
            .and_then(|req| read(&self.comp, &self.reg, &self.recipes, &self.render, &self.lessons, &req));
        match answer {
            Ok(result) => json!({ "ok": true, "rev": self.rev, "result": result }),
            Err(e) => error_json(&e),
        }
    }
}

/// Answers a query about `comp` that needs nothing else of a session.
fn read(
    comp: &Comp,
    reg: &Registry,
    recipes: &Library,
    render: &Renderer,
    lessons: &Learning,
    req: &Request,
) -> Result<Json> {
    if let Some(answer) = lessons.query(comp, reg, render, req) {
        return answer;
    }
    match req {
        Request::ChecksRun(a) => checks(comp, reg, recipes, render, a),
        Request::FrameSample(_) | Request::FrameStats(_) | Request::FrameThumbnail(_) | Request::FrameSheet(_) => {
            render.query(comp, reg, req)
        }

        Request::FootageInfo(a) => render.footage_info(comp, &a.path),
        _ => query(comp, reg, req),
    }
}

/// `checks.run` on a group a recipe laid out.
fn checks(
    comp: &Comp,
    reg: &Registry,
    recipes: &Library,
    render: &Renderer,
    a: &crate::request::ChecksRun,
) -> Result<Json> {
    let g = comp.node(a.group).ok_or_else(|| err(ErrorCode::UnknownNode, format!("There is no node {}.", a.group)))?;
    let r = g.recipe.as_ref().ok_or_else(|| {
        err(ErrorCode::InvalidValue, format!("{} wasn't laid out by a recipe, so it has no checks.", g.name))
    })?;
    let (recipe, _) = recipes.get(&r.id)?;
    let range = comp.settings.frames;
    let frames = a.frames.clone().unwrap_or_else(|| crate::analysis::frames(range.first, range.last, 5));
    let footage = |at: &crate::checks::At| render.footage(comp, reg, (at.node, &at.port));
    crate::checks::run(comp, reg, recipe, a.group, &frames, &footage, &mut |at, f| {
        render.image(comp, reg, at.node, &at.port, f)
    })
}

impl Session {
    /// A new, empty comp with no path.
    pub fn new(reg: Registry) -> Self {
        Self::with_comp(reg, Comp::new(), None, None)
    }

    /// As [`Session::new`], with ids from `seed`, for tests.
    pub fn with_seed(reg: Registry, seed: u64) -> Self {
        Self::with_comp(reg, Comp::with_seed(seed), None, Some(seed))
    }

    fn with_comp(reg: Registry, comp: Comp, path: Option<PathBuf>, seed: Option<u64>) -> Self {
        let saved = comp.document();
        Self {
            reg,
            comp,
            path,
            rev: 0,
            saved,
            log: Vec::new(),
            redo: Vec::new(),
            next_undo: 1,
            txn: None,
            changesets: BTreeMap::new(),
            next_changeset: 1,
            preview: None,
            seed,
            just_do_it: false,
            journal: true,
            render: Renderer::default(),
            recipes: Library::default(),
            recipe_paths: Vec::new(),
            allow_writes: None,
            keep: Keep::default(),
            lessons: Learning::default(),
            allow_lessons: false,
        }
        .with_recipes()
    }

    /// Loads the recipe library against the session's node types.
    fn with_recipes(mut self) -> Self {
        self.recipes = Library::load(&self.reg, &self.recipe_paths);
        self
    }

    /// Keeps a copy of any comp that has no path in `folder`, as autosave.
    pub fn keep_unsaved_in(&mut self, folder: Option<PathBuf>) {
        self.keep = Keep::new(folder);
    }

    /// The lessons installed in `folder`, with progress and drafts, are this
    /// session's; `None` has the built-in ones alone.
    pub fn keep_lessons_in(&mut self, folder: Option<PathBuf>) {
        self.lessons.library = LessonLibrary::new(folder);
    }

    /// Uses the same library as another session.
    pub fn keep_lessons_of(&mut self, other: &Session) {
        self.lessons.library = other.lessons.library.clone();
    }

    /// This session's lesson library.
    #[must_use]
    pub fn lesson_library(&self) -> &LessonLibrary {
        &self.lessons.library
    }

    /// The lesson that is open, at the edition it was opened at.
    #[must_use]
    pub fn open_lesson(&self) -> Option<&Edition> {
        self.lessons.open.as_ref()
    }

    /// The comps that were never saved, the latest first, without this one.
    #[must_use]
    pub fn never_saved(&self) -> Vec<Kept> {
        let all = self.keep.folder.as_deref().map(kept).unwrap_or_default();
        all.into_iter().filter(|k| self.keep.file() != Some(k.path.as_path())).collect()
    }

    /// Writes the copy of an unnamed comp after a change; a warning if it
    /// couldn't.
    fn keep_copy(&mut self) -> Option<String> {
        if self.path.is_some() || self.keep.folder.is_none() {
            return None;
        }
        if self.unsaved() {
            return self.keep.write(&self.comp.to_text());
        }
        self.keep.done();
        None
    }

    /// Starts over with `comp`, keeping what belongs to the session and not
    /// to the comp.
    fn start(&mut self, comp: Comp, path: Option<PathBuf>) {
        let reg = std::mem::replace(&mut self.reg, Registry::empty());
        let render = std::mem::take(&mut self.render);
        let paths = std::mem::take(&mut self.recipe_paths);
        let folder = self.keep.folder.take();
        let (allow, jdi, journal) = (self.allow_writes, self.just_do_it, self.journal);
        let (library, allow_lessons) = (self.lessons.library.clone(), self.allow_lessons);
        *self = Self::with_comp(reg, comp, path, self.seed);
        self.render = render;
        self.set_recipe_paths(paths);
        (self.allow_writes, self.just_do_it, self.journal) = (allow, jdi, journal);
        (self.lessons.library, self.allow_lessons) = (library, allow_lessons);
        self.keep_unsaved_in(folder);
    }

    fn blank(&self) -> Comp {
        self.seed.map_or_else(Comp::new, Comp::with_seed)
    }

    /// Sets where renders and frame queries run: the GPU when there is one
    /// by default.
    pub fn set_device(&mut self, device: crate::render::Device) {
        self.render.set_device(device);
    }

    /// Renders and frame queries run on `engine` and `gpu`, the app's own
    /// (ADR 0045), so there is one device and one set of caches.
    pub fn share_renderer(&mut self, engine: Arc<Engine>, gpu: Option<Arc<GpuExecutor>>) {
        self.render.share(engine, gpu);
    }

    /// What a query would read now: the comp, or a change set's staged copy,
    /// with the recipes and the renderer. It answers queries on any thread
    /// while the session goes on changing.
    ///
    /// # Errors
    /// When there is no open change set of that id.
    pub fn reader(&self, changeset: Option<&str>) -> Result<Reader> {
        let (comp, rev) = match changeset {
            Some(id) => {
                let cs = self.changeset(id)?;
                (cs.staged.clone(), cs.rev)
            }
            None => (self.comp.clone(), self.rev),
        };
        Ok(Reader {
            reg: self.reg.clone(),
            comp,
            rev,
            render: self.render.reader(),
            recipes: self.recipes.clone(),
            lessons: self.lessons.reader(),
        })
    }

    /// Whether a transaction is open: a drag in progress, in the app.
    #[must_use]
    pub fn in_transaction(&self) -> bool {
        self.txn.is_some()
    }

    /// The knob values a recipe's first pass measures from the footage on
    /// its slots, or none when `first_pass` isn't asked for.
    fn first_pass(&self, comp: &Comp, a: &RecipeApply) -> Result<BTreeMap<String, protostar_graph::Plain>> {
        if !a.first_pass.unwrap_or(false) {
            return Ok(BTreeMap::new());
        }
        let (recipe, _) = self.recipes.get(&a.recipe)?;
        let range = comp.settings.frames;
        let mut memo = crate::analysis::Memo::default();
        let mut images: BTreeMap<(String, usize), Vec<crate::render::Image>> = BTreeMap::new();
        crate::recipes::first_pass(recipe, &mut |f, slot, ask| {
            let asked = (f.to_string(), slot.to_string(), ask.clone());
            if let Some(v) = memo.0.get(&asked) {
                return Ok(v.clone());
            }
            let src = a.slots.get(slot).ok_or_else(|| format!("the {slot} slot has nothing connected to measure"))?;
            let n = match ask {
                Ask::Frames(n) => *n,
                Ask::Word(w) => {
                    let at = (src.node(), src.port());
                    let v = if f == "layers" {
                        let names = self.render.layers(comp, &self.reg, at).map_err(|e| e.message)?;
                        crate::analysis::layer_named(&names, w)
                    } else {
                        let footage = self.render.footage(comp, &self.reg, at).map_err(|e| e.message)?;
                        crate::analysis::frame_range(footage, [range.first, range.last], w)
                    };
                    memo.0.insert(asked, v.clone());
                    return Ok(v);
                }
            };
            if let std::collections::btree_map::Entry::Vacant(e) = images.entry((slot.to_string(), n)) {
                let mut ims = Vec::new();
                for frame in crate::analysis::frames(range.first, range.last, n) {
                    ims.push(self.render.image(comp, &self.reg, src.node(), src.port(), frame).map_err(|e| e.message)?);
                }
                e.insert(ims);
            }
            let v = crate::analysis::run(f, &images[&(slot.to_string(), n)])?;
            memo.0.insert(asked, v.clone());
            Ok(v)
        })
    }

    /// `guide.get`: a node type's lesson or a recipe's guide.
    fn guide(&self, a: &crate::request::GuideGet) -> Result<Json> {
        if a.of.eq_ignore_ascii_case("compositing") {
            return Ok(json!({ "of": "compositing", "kind": "playbook", "markdown": crate::friendly::PLAYBOOK }));
        }
        if crate::lessons::find(&a.of).is_ok() || crate::library::is_lesson_id(&a.of) {
            return self.lessons.guide(&a.of);
        }
        if let Ok(e) = crate::examples::find(&a.of) {
            return Ok(json!({ "of": e.id, "kind": "example", "markdown": e.guide }));
        }
        if let Ok((recipe, _)) = self.recipes.get(&a.of) {
            let text = recipe
                .guide_section(a.section.as_deref())
                .or_else(|| a.section.is_none().then(|| recipe.guide.clone()).flatten())
                .ok_or_else(|| match &a.section {
                    Some(s) => err(ErrorCode::InvalidValue, format!("{}'s guide has no section {s}.", recipe.id))
                        .hint("Its stages, before and handoff."),
                    None => err(ErrorCode::InvalidValue, format!("{} has no guide.", recipe.id)),
                })?;
            let text = if a.section.is_none() { recipe.guide.clone().unwrap_or(text) } else { text };
            return Ok(json!({ "of": recipe.id, "kind": "recipe", "section": a.section, "markdown": text }));
        }
        let id = a.of.split('@').next().unwrap_or(&a.of);
        let found = crate::friendly::find_type(&self.reg, &a.of).and_then(|t| self.reg.get(&t));
        let m = self.reg.latest(id).or(found).ok_or_else(|| {
            err(ErrorCode::UnknownType, format!("There is no node type, recipe, lesson or example called {}.", a.of))
                .hint("node.types, recipe.list, lesson.list and example.list list them.")
        })?;
        let lesson = protostar_nodes::BUILTINS
            .iter()
            .find(|b| protostar_graph::Manifest::parse(b.manifest).is_ok_and(|x| x.id == m.id))
            .map(|b| b.lesson)
            .ok_or_else(|| err(ErrorCode::InvalidValue, format!("{} has no lesson in this build.", m.id)))?;
        Ok(json!({ "of": m.id, "kind": "node", "version": m.version, "markdown": lesson }))
    }

    /// The open change sets, in order.
    pub fn changesets(&self) -> impl Iterator<Item = ChangesetView<'_>> {
        self.changesets.iter().map(|(id, c)| ChangesetView {
            id,
            label: &c.label,
            owner: &c.owner,
            base: &c.base,
            staged: &c.staged,
            rev: c.rev,
            commands: c.commands.len(),
        })
    }

    /// The change set `changeset.preview` asked to see, while it is open.
    pub fn previewed(&self) -> Option<ChangesetView<'_>> {
        let id = self.preview.as_deref()?;
        self.changesets().find(|c| c.id == id)
    }

    /// The undo log, oldest first, and the redo stack, the next to redo last.
    pub fn log(&self) -> (&[LogEntry], &[LogEntry]) {
        (&self.log, &self.redo)
    }

    /// Adds folders of recipes, as `--recipe-path` does, and loads them.
    pub fn set_recipe_paths(&mut self, dirs: Vec<PathBuf>) {
        self.recipe_paths = dirs;
        self.recipes = Library::load(&self.reg, &self.recipe_paths);
    }

    /// The recipes this session sees.
    pub fn recipes(&self) -> &Library {
        &self.recipes
    }

    /// Waits for every render job to finish, as a one-off CLI call does
    /// before it exits.
    pub fn wait_jobs(&mut self) {
        self.render.wait_all();
    }

    pub fn comp(&self) -> &Comp {
        &self.comp
    }

    pub fn registry(&self) -> &Registry {
        &self.reg
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// Whether the comp differs from its last save.
    pub fn unsaved(&self) -> bool {
        self.comp.document() != self.saved
    }

    /// Opens the comp at `path`, replaying its journal if it has one that
    /// belongs to this file. Returns the warnings.
    pub fn open(reg: Registry, path: &Path) -> Result<(Self, Vec<String>)> {
        let mut s = Self::new(reg);
        let warnings = s.open_path(path)?;
        Ok((s, warnings))
    }

    fn open_path(&mut self, path: &Path) -> Result<Vec<String>> {
        let bytes =
            std::fs::read(path).map_err(|e| err(ErrorCode::IoError, format!("Can't read {}: {e}.", path.display())))?;
        let text = String::from_utf8_lossy(&bytes);
        let mut comp = match self.seed {
            Some(seed) => Comp::from_text_seeded(&text, seed),
            None => Comp::from_text(&text),
        }
        .map_err(|mut e| {
            e.message = format!("{}: {}", path.display(), e.message);
            e
        })?;
        let saved = comp.document();
        let mut warnings = Vec::new();
        let (log, redo) = match replay(&journal_path(path), &fnv64(&bytes), &mut comp) {
            Ok(Some(lr)) => lr,
            Ok(None) => (Vec::new(), Vec::new()),
            Err(w) => {
                warnings.push(w);
                (Vec::new(), Vec::new())
            }
        };
        if !log.is_empty() || !redo.is_empty() {
            warnings.push(format!(
                "Recovered {} edit{} from {} that were not saved.",
                log.len(),
                if log.len() == 1 { "" } else { "s" },
                journal_path(path).display()
            ));
        }
        let next_undo = log
            .iter()
            .chain(&redo)
            .filter_map(|e| e.undo.strip_prefix("u_").and_then(|n| n.parse::<u32>().ok()))
            .max()
            .unwrap_or(0)
            + 1;
        let rev = log.last().map_or(0, |e| e.rev);
        if self.keep.has(path) {
            // It has no name yet: it stays unsaved until the artist gives it one.
            self.start(comp, None);
            self.saved = Json::Null;
            self.keep.take_over(path);
            return Ok(vec!["This comp was never saved. Save it to keep it.".to_owned()]);
        }
        self.start(comp, Some(path.to_path_buf()));
        self.saved = saved;
        self.log = log;
        self.redo = redo;
        self.next_undo = next_undo;
        self.rev = rev;
        Ok(warnings)
    }

    /// Handles one request from `sender` and returns its envelope.
    pub fn handle(&mut self, request: Json, sender: &str) -> Json {
        match self.handle_inner(request, sender) {
            Ok(v) => v,
            Err(e) => error_json(&e),
        }
    }

    fn handle_inner(&mut self, mut request: Json, sender: &str) -> Result<Json> {
        let Some(obj) = request.as_object_mut() else {
            return Err(err(ErrorCode::InvalidValue, "A request is a JSON object with a cmd field."));
        };
        let base_rev = match obj.remove("base_rev") {
            None | Some(Json::Null) => None,
            Some(v) => Some(v.as_u64().ok_or_else(|| err(ErrorCode::InvalidValue, "base_rev is a whole number."))?),
        };
        let changeset = match obj.remove("changeset") {
            None | Some(Json::Null) => None,
            Some(Json::String(s)) => Some(s),
            Some(_) => return Err(err(ErrorCode::InvalidValue, "changeset is a change set id, such as cs_0001.")),
        };
        let name = obj.get("cmd").and_then(Json::as_str).unwrap_or_default().to_string();
        let Some(e) = entry(&name) else {
            return Err(err(
                ErrorCode::InvalidValue,
                if name.is_empty() {
                    "A request needs a cmd, such as node.add.".to_string()
                } else {
                    format!("There is no request called {name}.")
                },
            )
            .hint("protostar help lists them all."));
        };
        // A change set is named for a change set call, not as the target.
        if let (Kind::Call, Some(cs)) = (e.kind, &changeset)
            && matches!(name.as_str(), "changeset.accept" | "changeset.reject" | "changeset.preview")
        {
            obj.insert("changeset".into(), json!(cs));
        }
        {
            let comp = match &changeset {
                Some(id) => self.changesets.get(id).map_or(&self.comp, |c| &c.staged),
                None if sender.starts_with("mcp:") && !self.just_do_it && e.kind == Kind::Command => {
                    self.changesets.values().find(|c| c.owner == sender).map_or(&self.comp, |c| &c.staged)
                }
                None => &self.comp,
            };
            crate::friendly::normalise(obj, &name, comp, &self.reg)?;
        }
        let req: Request = serde_json::from_value(request.clone()).map_err(|x| {
            err(ErrorCode::InvalidValue, format!("{name}: {x}.")).hint(format!("protostar help {name}"))
        })?;
        self.library_may(&req, sender)?;
        match req.kind() {
            Kind::Command => self.command(req, request, sender, base_rev, changeset),
            Kind::Query => {
                let (comp, rev) = match &changeset {
                    Some(id) => {
                        let cs = self.changeset(id)?;
                        (&cs.staged, cs.rev)
                    }
                    None => (&self.comp, self.rev),
                };
                let result = match req {
                    Request::LogList(_) => self.log_json(),
                    Request::RecipeList(_) => self.recipes.list_json(),
                    Request::ExampleList(_) => crate::examples::list(),
                    Request::GuideGet(a) => self.guide(&a)?,
                    _ => {
                        let out = read(comp, &self.reg, &self.recipes, &self.render, &self.lessons.reader(), &req)?;
                        if let Request::LessonCheck(a) = &req
                            && sender == "ui"
                        {
                            self.lessons.checked(&a.id, &out);
                        }
                        out
                    }
                };
                Ok(json!({ "ok": true, "rev": rev, "result": result }))
            }
            Kind::Call => {
                self.check_rev(base_rev)?;
                let result = self.call(req, sender)?;
                Ok(json!({ "ok": true, "rev": self.rev, "result": result }))
            }
        }
    }

    fn check_rev(&self, base_rev: Option<u64>) -> Result<()> {
        match base_rev {
            Some(b) if b != self.rev => Err(err(
                ErrorCode::StaleRev,
                format!("The comp is at revision {}, past the {b} this was sent against.", self.rev),
            )
            .hint("Read the comp again, then re-send the command.")),
            _ => Ok(()),
        }
    }

    fn changeset(&self, id: &str) -> Result<&Changeset> {
        self.changesets.get(id).ok_or_else(|| err(ErrorCode::UnknownId, format!("There is no open change set {id}.")))
    }

    fn command(
        &mut self,
        req: Request,
        raw: Json,
        sender: &str,
        base_rev: Option<u64>,
        changeset: Option<String>,
    ) -> Result<Json> {
        // MCP clients edit a change set unless the artist said "Just do it".
        let changeset = match changeset {
            Some(cs) => Some(cs),
            None if sender.starts_with("mcp:") && !self.just_do_it => Some(self.changeset_for(sender)),
            None => None,
        };
        // A recipe's first pass measures the footage before anything changes.
        let first = match &req {
            Request::RecipeApply(a) => {
                let comp = match &changeset {
                    Some(id) => &self.changeset(id)?.staged,
                    None => &self.comp,
                };
                Some(self.first_pass(comp, a)?)
            }
            _ => None,
        };
        if let Some(id) = changeset {
            let reg = &self.reg;
            let cs = self
                .changesets
                .get_mut(&id)
                .ok_or_else(|| err(ErrorCode::UnknownId, format!("There is no open change set {id}.")))?;
            if let Some(b) = base_rev
                && b != cs.rev
            {
                return Err(err(
                    ErrorCode::StaleRev,
                    format!("Change set {id} is at revision {}, past the {b} this was sent against.", cs.rev),
                ));
            }
            let before = cs.staged.document();
            let mut work = cs.staged.clone();
            let applied = apply_with(&mut work, reg, &self.recipes, &req, first.as_ref())?;
            let after = work.document();
            let diff = json_patch::diff(&before, &after);
            if !diff.0.is_empty() {
                cs.staged = work;
                cs.rev += 1;
                cs.commands.push(raw);
            }
            let rev = cs.rev;
            let names = self.names(&diff, applied.result.as_ref(), &before);
            let mut out = json!({
                "ok": true, "rev": rev, "changeset": id, "undo": null,
                "diff": diff, "names": names, "warnings": applied.warnings,
            });
            if let Some(r) = applied.result {
                out["result"] = r;
            }
            return Ok(out);
        }

        self.check_rev(base_rev)?;
        let before = self.comp.document();
        let mut work = self.comp.clone();
        let applied = apply_with(&mut work, &self.reg, &self.recipes, &req, first.as_ref())?;
        let after = work.document();
        let diff = json_patch::diff(&before, &after);
        let names = self.names_with(&work, &diff, applied.result.as_ref(), &before);
        let mut undo = Json::Null;
        let mut warnings = applied.warnings;
        if !diff.0.is_empty() {
            let label = label(&req, &self.comp, &work);
            self.comp = work;
            self.rev += 1;
            match &mut self.txn {
                Some(t) => t.commands.push(raw),
                None => {
                    let inverse = json_patch::diff(&after, &before);
                    let entry = self.push_entry(label, sender, vec![raw], diff.clone(), inverse);
                    undo = json!(entry);
                    if let Some(w) = self.journal_entry() {
                        warnings.push(w);
                    }
                }
            }
        }
        let mut out = json!({
            "ok": true, "rev": self.rev, "undo": undo, "diff": diff, "names": names, "warnings": warnings,
        });
        if let Some(r) = applied.result {
            out["result"] = r;
        }
        Ok(out)
    }

    /// The change set of MCP client `sender`, begun if it has none.
    fn changeset_for(&mut self, sender: &str) -> String {
        if let Some((id, _)) = self.changesets.iter().find(|(_, c)| c.owner == sender) {
            return id.clone();
        }
        let client = sender.strip_prefix("mcp:").unwrap_or(sender).to_string();
        self.begin_changeset(client, sender)
    }

    fn begin_changeset(&mut self, label: String, owner: &str) -> String {
        let n = self.next_changeset;
        self.next_changeset += 1;
        let id = format!("cs_{n:04}");
        let mut staged = self.comp.clone();
        // The staged copy's new ids must not meet the comp's.
        staged.reseed_ids(self.seed.map(|s| s.wrapping_add(u64::from(n) * 7919)));
        self.changesets.insert(
            id.clone(),
            Changeset {
                label,
                owner: owner.to_string(),
                base: self.comp.document(),
                staged,
                rev: 0,
                commands: Vec::new(),
            },
        );
        id
    }

    fn push_entry(&mut self, label: String, sender: &str, commands: Vec<Json>, diff: Patch, inverse: Patch) -> String {
        let undo = format!("u_{:04}", self.next_undo);
        self.next_undo += 1;
        self.redo.clear();
        self.log.push(LogEntry {
            undo: undo.clone(),
            label,
            sender: sender.to_string(),
            rev: self.rev,
            time: self.seed.is_none().then(now),
            commands,
            diff,
            inverse,
        });
        undo
    }

    fn names(&self, diff: &Patch, result: Option<&Json>, before: &Json) -> Json {
        self.names_with(&self.comp, diff, result, before)
    }

    /// Names for every id in the diff and the result: from the comp after
    /// the command, or before it for what the command removed.
    fn names_with(&self, after: &Comp, diff: &Patch, result: Option<&Json>, before: &Json) -> Json {
        let mut ids = Vec::new();
        for op in &diff.0 {
            scan_ids(op.path().as_str(), &mut ids);
            if let Ok(v) = serde_json::to_value(op) {
                ids_in(&v, &mut ids);
            }
        }
        if let Some(r) = result {
            ids_in(r, &mut ids);
        }
        let old = Comp::from_text(&before.to_string()).ok();
        let mut out = Map::new();
        for id in ids {
            if let Some(n) = name_of(after, id).or_else(|| old.as_ref().and_then(|c| name_of(c, id))) {
                out.insert(id.to_string(), json!(n));
            }
        }
        Json::Object(out)
    }

    fn log_json(&self) -> Json {
        let row = |e: &LogEntry| json!({ "undo": e.undo, "label": e.label, "sender": e.sender, "rev": e.rev, "time": e.time });
        json!({
            "entries": self.log.iter().map(row).collect::<Vec<_>>(),
            "redo": self.redo.iter().rev().map(row).collect::<Vec<_>>(),
        })
    }

    fn call(&mut self, req: Request, sender: &str) -> Result<Json> {
        self.mcp_may(&req, sender)?;
        if let Some(answer) = self.lessons.call(&self.comp, &self.reg, &req) {
            return answer;
        }
        match req {
            Request::SessionOpen(a) => {
                let warnings = self.open_path(Path::new(&a.path))?;
                let mut info = self.info();
                info["warnings"] = json!(warnings);
                if let Some(a) = self.lessons.library.attempt(Path::new(&a.path)) {
                    let here = self.lessons.find(&a.id, a.digest.as_deref()).is_ok();
                    info["attempt"] = json!({ "id": a.id, "version": a.version, "digest": a.digest, "here": here });
                }
                Ok(info)
            }
            Request::SessionNew(a) => {
                self.start(self.blank(), a.path.map(PathBuf::from));
                Ok(self.info())
            }
            Request::ExampleOpen(a) => {
                let example = crate::examples::find(&a.id)?;
                let mut comp = self.blank();
                let c = example.build(&self.reg, &mut comp)?;
                self.start(comp, None);
                let mut info = self.info();
                info["example"] = json!({ "id": example.id, "label": c.label, "summary": c.summary, "frame": c.frame });
                Ok(info)
            }
            Request::LessonOpen(a) => {
                let lesson = self.lessons.find(&a.id, a.version.as_deref())?;
                self.open_edition(lesson)
            }
            Request::LessonDraftOpen(a) => {
                if a.learn {
                    let p = a.draft.package().map_err(|t| crate::library::package::refusal("The lesson", &t))?;
                    let out = self.open_edition(Edition::Installed(Arc::new(p)))?;
                    self.lessons.trial = true;
                    return Ok(out);
                }
                let mut comp = self.blank();
                let frame = crate::learning::build_draft(&a.draft, a.answer, &self.reg, &mut comp)?;
                self.start(comp, None);
                let mut info = self.info();
                info["frame"] = json!(frame);
                Ok(info)
            }
            Request::SessionSave(_) => {
                let path = self.path.clone().ok_or_else(|| {
                    err(ErrorCode::InvalidValue, "This comp has no path yet.").hint("Use session.save_as with a path.")
                })?;
                self.save_to(&path)
            }
            Request::SessionSaveAs(a) => self.save_to(Path::new(&a.path)),
            Request::SessionSaveVersion(_) => {
                let path = self.path.clone().ok_or_else(|| {
                    err(ErrorCode::InvalidValue, "This comp has no path to version yet.")
                        .hint("Use session.save_as with a path.")
                })?;
                self.save_to(&next_version(&path))
            }
            Request::SessionInfo(_) => Ok(self.info()),
            Request::TxnBegin(a) => {
                if self.txn.is_some() {
                    return Err(err(ErrorCode::InvalidValue, "A transaction is already open.")
                        .hint("Commit or abort it first: transactions don't nest."));
                }
                self.txn = Some(Txn {
                    label: a.label,
                    sender: sender.to_string(),
                    before: self.comp.document(),
                    commands: Vec::new(),
                });
                Ok(json!({}))
            }
            Request::TxnCommit(_) => {
                let t = self.txn.take().ok_or_else(no_txn)?;
                let after = self.comp.document();
                let diff = json_patch::diff(&t.before, &after);
                if diff.0.is_empty() {
                    return Ok(json!({ "undo": null, "diff": [] }));
                }
                let inverse = json_patch::diff(&after, &t.before);
                let label = t.label.unwrap_or_else(|| match t.commands.len() {
                    1 => "Change".to_string(),
                    n => format!("{n} changes"),
                });
                let undo = self.push_entry(label, &t.sender, t.commands, diff.clone(), inverse);
                let warnings: Vec<String> = self.journal_entry().into_iter().collect();
                Ok(json!({ "undo": undo, "diff": diff, "warnings": warnings }))
            }
            Request::TxnAbort(_) => {
                let t = self.txn.take().ok_or_else(no_txn)?;
                let after = self.comp.document();
                let diff = json_patch::diff(&after, &t.before);
                if !diff.0.is_empty() {
                    self.comp.set_document(t.before)?;
                    self.rev += 1;
                }
                Ok(json!({ "diff": diff }))
            }
            Request::Undo(_) => {
                self.no_open_txn("undo")?;
                let mut e = self.log.pop().ok_or_else(|| err(ErrorCode::InvalidValue, "There is nothing to undo."))?;
                let mut doc = self.comp.document();
                if let Err(x) = patch_doc(&mut doc, &e.inverse).and_then(|()| self.comp.set_document(doc)) {
                    self.log.push(e);
                    return Err(x);
                }
                self.rev += 1;
                e.rev = self.rev;
                let out = json!({ "undo": e.undo, "label": e.label, "diff": e.inverse });
                let line = JournalLine::Undo { undo: e.undo.clone() };
                self.redo.push(e);
                Ok(self.with_journal(out, &line))
            }
            Request::Redo(_) => {
                self.no_open_txn("redo")?;
                let mut e = self.redo.pop().ok_or_else(|| err(ErrorCode::InvalidValue, "There is nothing to redo."))?;
                let mut doc = self.comp.document();
                if let Err(x) = patch_doc(&mut doc, &e.diff).and_then(|()| self.comp.set_document(doc)) {
                    self.redo.push(e);
                    return Err(x);
                }
                self.rev += 1;
                e.rev = self.rev;
                let out = json!({ "undo": e.undo, "label": e.label, "diff": e.diff });
                let line = JournalLine::Redo { redo: e.undo.clone() };
                self.log.push(e);
                Ok(self.with_journal(out, &line))
            }
            Request::ChangesetBegin(a) => Ok(json!({ "changeset": self.begin_changeset(a.label, sender) })),
            Request::ChangesetPreview(a) => {
                let on = a.on.unwrap_or(true);
                self.changeset(&a.changeset)?;
                if on {
                    self.preview = Some(a.changeset.clone());
                } else if self.preview.as_ref() == Some(&a.changeset) {
                    self.preview = None;
                }
                Ok(json!({ "changeset": a.changeset, "on": on }))
            }
            Request::ChangesetReject(a) => {
                self.changesets.remove(&a.changeset).ok_or_else(|| {
                    err(ErrorCode::UnknownId, format!("There is no open change set {}.", a.changeset))
                })?;
                Ok(json!({}))
            }
            Request::ChangesetAccept(a) => self.accept(&a.changeset),
            Request::RecipeSave(a) => {
                let out = crate::recipes::save(&self.comp, &self.reg, a.group, &a.id, &a.label, Path::new(&a.folder))?;
                self.set_recipe_paths(self.recipe_paths.clone());
                Ok(out)
            }
            Request::ViewerUpdate(_) => Ok(json!({ "note": "No viewer in this session; the comp is current." })),
            Request::RenderFrame(_) | Request::RenderRange(_) | Request::RenderStatus(_) | Request::RenderCancel(_) => {
                self.render.call(&self.comp, &self.reg, req)
            }
            other => Err(err(ErrorCode::InvalidValue, format!("{} is not a call.", other.name()))),
        }
    }

    /// Refuses an MCP client's call that the artist has to answer: one that
    /// writes outside the comp, unless writes are allowed; accepting a change
    /// set, undo and redo, which change the comp without the artist. "Just do
    /// it" allows them all.
    fn mcp_may(&self, req: &Request, sender: &str) -> Result<()> {
        if !sender.starts_with("mcp:") || self.just_do_it {
            return Ok(());
        }
        if req.writes_outside() && self.allow_writes != Some(true) {
            return Err(err(
                ErrorCode::NotAllowed,
                format!("{} writes outside the comp, and the artist hasn't allowed it.", req.name()),
            )
            .hint("Ask the artist; a headless session allows it when started with protostar mcp --allow-writes."));
        }
        if matches!(req, Request::ChangesetAccept(_) | Request::Undo(_) | Request::Redo(_)) {
            return Err(err(ErrorCode::NotAllowed, format!("{} changes the comp, and the artist decides that.", req.name()))
                .hint("Your commands wait in your change set until the artist accepts it; a headless session applies them at once when started with protostar mcp --just-do-it."));
        }
        Ok(())
    }

    /// Opens an edition's comp, and holds the edition until another comp is
    /// open.
    fn open_edition(&mut self, lesson: Edition) -> Result<Json> {
        let mut comp = self.blank();
        let p = lesson.build(&self.reg, &mut comp)?;
        self.start(comp, None);
        let mut info = self.info();
        info["lesson"] = lesson.opened(&p);
        self.lessons.open = Some(lesson);
        Ok(info)
    }

    /// Refuses to touch the learner's library, progress and drafts for
    /// anyone but them. "Just do it" is about the comp: it doesn't allow
    /// this.
    ///
    /// # Errors
    /// When `sender` may not make `req` here.
    pub fn library_may(&self, req: &Request, sender: &str) -> Result<()> {
        if sender == "ui" || self.allow_lessons || !req.needs_library() {
            return Ok(());
        }
        let why = format!("{} is for the person whose lesson library it is.", req.name());
        Err(err(ErrorCode::NotAllowed, why).hint(
            "They do it in the app, in Learn, Library. A session of its own allows it when started with --allow-lessons, or allow_lessons=True in Python.",
        ))
    }

    fn no_open_txn(&self, what: &str) -> Result<()> {
        if self.txn.is_some() {
            return Err(err(ErrorCode::InvalidValue, format!("Can't {what} while a transaction is open."))
                .hint("Commit or abort it first."));
        }
        Ok(())
    }

    fn accept(&mut self, id: &str) -> Result<Json> {
        self.no_open_txn("accept a change set")?;
        let cs = self.changeset(id)?;
        let staged_doc = cs.staged.document();
        let staged = json_patch::diff(&cs.base, &staged_doc);
        let current = self.comp.document();
        let artist = json_patch::diff(&cs.base, &current);
        let (sp, ap) = (paths(&staged), paths(&artist));
        let mut clashes: Vec<String> =
            sp.iter().filter(|s| ap.iter().any(|a| overlaps(s, a))).cloned().collect::<Vec<_>>();
        clashes.dedup();
        if !clashes.is_empty() {
            return Err(err(
                ErrorCode::ChangesetConflict,
                format!("Accepting {id} would overwrite changes made since it began, at {}.", clashes.join(", ")),
            )
            .hint("Reject it and send its commands again against the comp as it is now."));
        }
        let mut doc = current.clone();
        let mut comp = self.comp.clone();
        patch_doc(&mut doc, &staged)
            .and_then(|()| comp.set_document(doc.clone()))
            .map_err(|e| err(ErrorCode::ChangesetConflict, format!("{id} no longer fits the comp: {}", e.message)))?;
        let problems = comp.check_connections(&self.reg);
        if let Some(p) = problems.first() {
            return Err(err(ErrorCode::ChangesetConflict, format!("{id} no longer fits the comp: {}", p.message)));
        }
        let cs = self.changesets.remove(id).expect("checked above");
        self.comp = comp;
        if staged.0.is_empty() {
            return Ok(json!({ "undo": null, "diff": [] }));
        }
        self.rev += 1;
        let diff = json_patch::diff(&current, &doc);
        let inverse = json_patch::diff(&doc, &current);
        let undo = self.push_entry(cs.label, &cs.owner, cs.commands, diff.clone(), inverse);
        let warnings: Vec<String> = self.journal_entry().into_iter().collect();
        Ok(json!({ "undo": undo, "diff": diff, "warnings": warnings }))
    }

    fn save_to(&mut self, path: &Path) -> Result<Json> {
        let text = self.comp.to_text();
        protostar_graph::file::write_safely(path, text.as_bytes(), true)?;
        if let Some(old) = &self.path {
            let _ = std::fs::remove_file(journal_path(old));
        }
        let _ = std::fs::remove_file(journal_path(path));
        self.keep.done();
        self.path = Some(path.to_path_buf());
        self.saved = self.comp.document();
        // The log stays for undo; the journal starts again from this save.
        let mut info = self.info();
        if let Some(l) = self.lessons.open.as_ref().filter(|_| !self.lessons.trial)
            && let Err(e) = self.lessons.library.attempted(path, l)
        {
            info["warnings"] = json!([format!("Couldn't remember which lesson this comp is for: {}", e.message)]);
        }
        Ok(info)
    }

    /// `session.info`.
    pub fn info(&self) -> Json {
        let dir = self.path.as_deref().and_then(Path::parent);
        json!({
            "path": self.path,
            "rev": self.rev,
            "unsaved": self.unsaved(),
            "undo": self.log.len(),
            "redo": self.redo.len(),
            "transaction": self.txn.as_ref().map(|t| json!({ "label": t.label, "commands": t.commands.len() })),
            "changesets": self.changesets.iter().map(|(id, c)| json!({
                "changeset": id, "label": c.label, "sender": c.owner, "rev": c.rev, "commands": c.commands.len(),
            })).collect::<Vec<_>>(),
            "shot": dir.and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned()),
            "project": dir.and_then(project_of),
        })
    }

    fn with_journal(&mut self, mut out: Json, line: &JournalLine) -> Json {
        if let Some(w) = self.append(line).or_else(|| self.keep_copy()) {
            out["warnings"] = json!([w]);
        }
        out
    }

    fn journal_entry(&mut self) -> Option<String> {
        let e = self.log.last()?;
        self.append(&JournalLine::Entry { entry: Box::new(e.clone()) }).or_else(|| self.keep_copy())
    }

    /// Appends a line to the journal; a warning if it couldn't.
    fn append(&self, line: &JournalLine) -> Option<String> {
        if !self.journal {
            return None;
        }
        let path = self.path.as_deref()?;
        if !path.is_file() {
            return None;
        }
        let jp = journal_path(path);
        let write = || -> std::io::Result<()> {
            let fresh = !jp.is_file();
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&jp)?;
            if fresh {
                let base = fnv64(&std::fs::read(path)?);
                writeln!(f, "{}", serde_json::to_string(&JournalLine::Journal { journal: 1, base })?)?;
            }
            writeln!(f, "{}", serde_json::to_string(line)?)?;
            f.sync_data()
        };
        write().err().map(|e| format!("Couldn't write the journal {}: {e}.", jp.display()))
    }
}

fn no_txn() -> ModelError {
    err(ErrorCode::NoTransaction, "There is no open transaction.").hint("Begin one with txn.begin.")
}

/// Replays the journal at `jp` onto `comp`: the log and redo stack it
/// leaves, `None` without a journal, or a warning when it can't be used.
type Replayed = (Vec<LogEntry>, Vec<LogEntry>);
fn replay(jp: &Path, base: &str, comp: &mut Comp) -> std::result::Result<Option<Replayed>, String> {
    let Ok(text) = std::fs::read_to_string(jp) else { return Ok(None) };
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let skip = |why: &str| format!("Ignored the journal {}: {why}.", jp.display());
    match lines.next().map(serde_json::from_str::<JournalLine>) {
        Some(Ok(JournalLine::Journal { journal: 1, base: b })) if b == base => {}
        Some(Ok(JournalLine::Journal { journal: 1, .. })) => {
            return Err(skip("it belongs to another save of this comp"));
        }
        _ => return Err(skip("it isn't a journal this ProtoStar reads")),
    }
    let start = comp.clone();
    let mut log: Vec<LogEntry> = Vec::new();
    let mut redo: Vec<LogEntry> = Vec::new();
    let mut doc = comp.document();
    for (n, line) in lines.enumerate() {
        let step = |doc: &mut Json, p: &Patch| json_patch::patch(doc, p).map_err(|e| e.to_string());
        let r = match serde_json::from_str::<JournalLine>(line) {
            Ok(JournalLine::Entry { entry }) => {
                redo.clear();
                let r = step(&mut doc, &entry.diff);
                log.push(*entry);
                r
            }
            Ok(JournalLine::Undo { undo }) => match log.pop() {
                Some(e) if e.undo == undo => {
                    let r = step(&mut doc, &e.inverse);
                    redo.push(e);
                    r
                }
                _ => Err(format!("undo {undo} isn't the latest entry")),
            },
            Ok(JournalLine::Redo { redo: id }) => match redo.pop() {
                Some(e) if e.undo == id => {
                    let r = step(&mut doc, &e.diff);
                    log.push(e);
                    r
                }
                _ => Err(format!("redo {id} isn't the latest undone entry")),
            },
            Ok(JournalLine::Journal { .. }) => Err("a second header".to_string()),
            Err(e) => Err(e.to_string()),
        };
        if let Err(e) = r {
            *comp = start;
            return Err(skip(&format!("line {} doesn't apply ({e})", n + 2)));
        }
    }
    if let Err(e) = comp.set_document(doc) {
        *comp = start;
        return Err(skip(&e.message));
    }
    Ok(Some((log, redo)))
}

/// The Edit menu's words for a command.
fn label(req: &Request, before: &Comp, after: &Comp) -> String {
    let name = |c: &Comp, id: Id| c.node(id).map_or_else(|| id.to_string(), |n| n.name.clone());
    let list = |c: &Comp, ids: &[Id]| match ids {
        [one] => name(c, *one),
        _ => format!("{} nodes", ids.len()),
    };
    match req {
        Request::NodeAdd(a) => {
            let added = after.graph_at(protostar_graph::Level::Root).ok().and_then(|_| {
                a.name.clone().or_else(|| {
                    // The node the command added is the one not there before.
                    all_nodes(after).into_iter().find(|id| before.node(*id).is_none()).map(|id| name(after, id))
                })
            });
            format!("Add {}", added.unwrap_or_else(|| a.ty.to_string()))
        }
        Request::GraphBuild(a) => format!("Build {} node{}", a.nodes.len(), if a.nodes.len() == 1 { "" } else { "s" }),
        Request::NodeRemove(a) => format!("Remove {}", list(before, &a.nodes)),
        Request::NodeRename(a) => format!("Rename {} to {}", name(before, a.node), a.name),
        Request::NodeConnect(a) => {
            format!("Connect {} to {}.{}", name(before, a.source), name(before, a.node), a.input)
        }
        Request::NodeDisconnect(a) => format!("Disconnect {}.{}", name(before, a.node), a.input),
        Request::NodeSwapInputs(a) => format!("Swap the inputs of {}", list(before, &a.nodes)),
        Request::NodeMove(a) => format!("Move {}", list(before, &a.nodes)),
        Request::NodeSetDisabled(a) => {
            format!("{} {}", if a.disabled { "Disable" } else { "Enable" }, list(before, &a.nodes))
        }
        Request::NodeDuplicate(a) => format!("Duplicate {}", list(before, &a.nodes)),
        Request::GroupCreate(a) => format!("Group {}", list(before, &a.nodes)),
        Request::GroupUngroup(a) => format!("Ungroup {}", name(before, a.group)),
        Request::ParamSet(a) => format!("Set {}.{}", name(before, a.node), a.param),
        Request::ParamAnimate(a) => format!("Animate {}.{}", name(before, a.node), a.param),
        Request::KeySet(a) => format!("Set key on {}.{}", name(before, a.node), a.param),
        Request::RecipeApply(a) => format!("Apply recipe {}", a.recipe),
        other => {
            let n = other.name();
            let verb = n.rsplit('.').next().unwrap_or(n).replace('_', " ");
            let noun = n.split('.').next().unwrap_or("");
            let mut s = format!("{verb} {noun}");
            if let Some(c) = s.get_mut(0..1) {
                c.make_ascii_uppercase();
            }
            s
        }
    }
}

/// Applies a command; `recipe.apply` from the library, with its first-pass
/// values already measured.
fn apply_with(
    comp: &mut Comp,
    reg: &Registry,
    recipes: &Library,
    req: &Request,
    first: Option<&BTreeMap<String, protostar_graph::Plain>>,
) -> Result<crate::apply::Applied> {
    match req {
        Request::RecipeApply(a) => {
            let (recipe, _) = recipes.get(&a.recipe)?;
            let plan = Plan { recipe, args: a, first_pass: first.cloned().unwrap_or_default() };
            crate::recipes::apply(comp, reg, &plan)
        }
        _ => apply(comp, reg, req),
    }
}

fn all_nodes(comp: &Comp) -> Vec<Id> {
    let mut out: Vec<Id> = comp.graph.nodes.keys().copied().collect();
    for (_, g) in comp.graph.groups() {
        out.extend(g.nodes.keys().copied());
    }
    out
}
