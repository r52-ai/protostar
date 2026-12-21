// SPDX-License-Identifier: MIT OR Apache-2.0
//! The lesson library (lesson-library.md, ADR 0063): the built-in lessons
//! and the ones installed on this machine, as one list. A lesson's bytes are
//! kept under their digest and never changed; an index beside them says
//! which edition each lesson is at. Progress, saved attempts and drafts have
//! files of their own, so no trouble with one loses another.

pub mod capture;
pub mod draft;
pub mod guide;
pub mod package;
pub mod proof;
pub mod sha256;
mod strict;

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use protostar_graph::file::{bak_path, write_safely};
use protostar_graph::{Comp, ErrorCode, ModelError, Registry, Result};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};

use crate::lessons::{Lesson, Plan};
pub use draft::Draft;
pub use package::{Package, Trouble, Version, is_lesson_id};
pub use proof::Proof;

/// The version of the files the library keeps.
const KEPT: u32 = 1;
/// How many editions of one lesson are kept to go back to.
const EDITIONS: usize = 10;
/// How many saved comps are remembered as attempts at a lesson.
const ATTEMPTS: usize = 500;
/// What progress with a built-in lesson is kept under.
const BUILT_IN: &str = "built-in";

fn err(code: ErrorCode, message: impl Into<String>) -> ModelError {
    ModelError::new(code, message)
}

fn now() -> u64 {
    SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// A lesson as a session holds it: one exact edition, whatever becomes of
/// the library meanwhile.
#[derive(Clone, Debug)]
pub enum Edition {
    BuiltIn(&'static Lesson),
    Installed(Arc<Package>),
}

impl Edition {
    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            Self::BuiltIn(l) => l.id,
            Self::Installed(p) => &p.id,
        }
    }

    /// What to read, as markdown.
    #[must_use]
    pub fn markdown(&self) -> &str {
        match self {
            Self::BuiltIn(l) => l.markdown,
            Self::Installed(p) => &p.markdown,
        }
    }

    /// The package, when it was installed or is a draft.
    #[must_use]
    pub fn package(&self) -> Option<&Arc<Package>> {
        match self {
            Self::BuiltIn(_) => None,
            Self::Installed(p) => Some(p),
        }
    }

    /// # Errors
    /// When a built-in lesson doesn't read, which a test keeps from shipping.
    pub fn plan(&self) -> Result<Plan> {
        match self {
            Self::BuiltIn(l) => l.plan(),
            Self::Installed(p) => Ok(p.plan.clone()),
        }
    }

    /// Builds its comp in `comp`, which is new.
    ///
    /// # Errors
    /// As `graph.build`.
    pub fn build(&self, reg: &Registry, comp: &mut Comp) -> Result<Plan> {
        match self {
            Self::BuiltIn(l) => l.build(reg, comp),
            Self::Installed(p) => p.build(reg, comp).map(|()| p.plan.clone()),
        }
    }

    /// What progress with this edition is kept under.
    #[must_use]
    pub fn key(&self) -> &str {
        match self {
            Self::BuiltIn(_) => BUILT_IN,
            Self::Installed(p) => &p.digest,
        }
    }

    /// Its version, for an installed one.
    #[must_use]
    pub fn version(&self) -> Option<Version> {
        self.package().map(|p| p.version)
    }

    /// What `lesson.open` says of it.
    pub(crate) fn opened(&self, p: &Plan) -> Json {
        let mut out = json!({
            "id": self.id(), "label": p.comp.label, "summary": p.comp.summary, "frame": p.comp.frame,
            "task": p.task, "hints": p.hints,
        });
        if let Some(p) = self.package() {
            out["origin"] = json!("installed");
            out["version"] = json!(p.version.to_string());
            out["digest"] = json!(p.digest);
        }
        out
    }
}

/// Where an edition came from. Nothing here is taken from the file's word.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origin {
    /// `file`, or `own` when a draft of it is on this machine.
    pub kind: String,
    /// The file's name, without its folder.
    #[serde(default)]
    pub name: String,
    /// Who a catalogue vouches made it. No file can say so, and ProtoStar
    /// has no catalogue yet: a place kept for one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
}

/// An edition the library keeps.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    pub version: String,
    pub digest: String,
    /// When it was installed, in seconds since 1970.
    pub installed: u64,
    pub origin: Origin,
    /// The ProtoStar that proved it.
    #[serde(default)]
    pub proved: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Shelf {
    /// The digest of the edition that opens.
    active: String,
    editions: Vec<Held>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Index {
    format: u32,
    generation: u64,
    lessons: BTreeMap<String, Shelf>,
}

/// An installed lesson: the edition that opens, and all that are kept.
#[derive(Clone, Debug)]
pub struct Installed {
    pub package: Arc<Package>,
    pub editions: Vec<Held>,
}

impl Installed {
    /// The edition that opens, as it was installed.
    #[must_use]
    pub fn held(&self) -> Option<&Held> {
        self.editions.iter().find(|e| e.digest == self.package.digest)
    }

    /// Its row in `lesson.list`.
    pub(crate) fn row(&self) -> Json {
        let p = &self.package;
        json!({
            "id": p.id, "label": p.title(), "summary": p.plan.comp.summary, "minutes": p.plan.minutes,
            "after": p.plan.after, "origin": "installed", "version": p.version.to_string(), "digest": p.digest,
            "author": p.author, "license": p.license,
            "editions": self.editions.iter().map(|e| &e.version).collect::<Vec<_>>(),
        })
    }
}

/// A lesson in the index that can't be used as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Broken {
    pub id: String,
    pub version: String,
    pub why: String,
}

/// The library at one moment. It doesn't change: a change makes another.
#[derive(Clone, Debug, Default)]
pub struct Catalogue {
    pub generation: u64,
    /// By title, then id.
    pub installed: Vec<Installed>,
    pub broken: Vec<Broken>,
    /// Why the index itself couldn't be used, when it couldn't.
    pub trouble: Option<String>,
}

impl Catalogue {
    #[must_use]
    pub fn find(&self, id: &str) -> Option<&Installed> {
        self.installed.iter().find(|i| i.package.id == id)
    }
}

/// How far a learner is with one edition.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub page: usize,
    #[serde(default)]
    pub hints: usize,
    /// Its checks have passed.
    #[serde(default)]
    pub done: bool,
    /// When it last changed, in seconds since 1970.
    #[serde(default)]
    pub at: u64,
}

/// What is known of a learner: by lesson, then by edition's digest, or
/// `built-in`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    #[serde(default)]
    format: u32,
    #[serde(default)]
    pub lessons: BTreeMap<String, BTreeMap<String, Record>>,
}

impl Progress {
    #[must_use]
    pub fn of(&self, id: &str, key: &str) -> Option<&Record> {
        self.lessons.get(id)?.get(key)
    }

    /// The latest edition that was completed, other than `key`'s.
    #[must_use]
    pub fn done_before(&self, id: &str, key: &str) -> Option<&Record> {
        let others = self.lessons.get(id)?.iter().filter(|(k, r)| *k != key && r.done);
        others.map(|(_, r)| r).max_by_key(|r| r.at)
    }
}

/// A saved comp that is someone's try at a lesson.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attempt {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
    pub at: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Attempts {
    format: u32,
    comps: BTreeMap<String, Attempt>,
}

/// How an installation changed the library.
#[derive(Clone, Debug)]
pub struct Change {
    pub id: String,
    pub version: String,
    pub digest: String,
    /// `installed`, `updated`, `went back`, `repaired`, `removed` or
    /// `unchanged`.
    pub how: &'static str,
    pub generation: u64,
}

impl Change {
    #[must_use]
    pub fn json(&self) -> Json {
        json!({
            "id": self.id, "version": self.version, "digest": self.digest, "change": self.how,
            "generation": self.generation,
        })
    }
}

/// What tells one state of a file from another without reading it.
type Stamp = Option<(SystemTime, u64)>;

#[derive(Debug, Default)]
struct Shared {
    /// The index as it was last read, and what it held.
    read: Mutex<Option<(Stamp, Arc<Catalogue>)>>,
    /// The digests this process has proved, and what their proofs found.
    proved: Mutex<BTreeMap<String, Json>>,
}

/// The library of one machine's user, or an empty one. Clones are the same
/// library.
#[derive(Clone, Debug, Default)]
pub struct LessonLibrary {
    folder: Option<PathBuf>,
    shared: Arc<Shared>,
}

/// Held while the library's files are changed, by any ProtoStar.
struct Writing {
    _file: File,
}

impl LessonLibrary {
    /// The library in `folder`, which is made when something is first kept.
    #[must_use]
    pub fn new(folder: Option<PathBuf>) -> Self {
        Self { folder, shared: Arc::default() }
    }

    #[must_use]
    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    fn home(&self) -> Result<&Path> {
        self.folder.as_deref().ok_or_else(|| {
            err(ErrorCode::IoError, "This session keeps no lesson library.")
                .hint("Start it with a folder for one: --lesson-path DIR, or lessons= in Python.")
        })
    }

    fn index_path(folder: &Path) -> PathBuf {
        folder.join("index.json")
    }

    fn content_path(folder: &Path, digest: &str) -> PathBuf {
        folder.join("editions").join(format!("{digest}.pslesson"))
    }

    fn writing(folder: &Path) -> Result<Writing> {
        let io = |e: std::io::Error| err(ErrorCode::IoError, format!("Can't use the lesson library: {e}."));
        std::fs::create_dir_all(folder).map_err(io)?;
        let path = folder.join("library.lock");
        let file = OpenOptions::new().create(true).truncate(false).write(true).open(path).map_err(io)?;
        let begun = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Writing { _file: file }),
                Err(TryLockError::WouldBlock) if begun.elapsed() < Duration::from_secs(3) => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(TryLockError::WouldBlock) => {
                    return Err(err(ErrorCode::IoError, "Another ProtoStar is changing the lesson library.")
                        .hint("Nothing was changed. Try again in a moment."));
                }
                Err(TryLockError::Error(e)) => return Err(io(e)),
            }
        }
    }

    // ---- The installed lessons ------------------------------------------

    /// The library as it stands. Another ProtoStar's change shows at the
    /// next call.
    #[must_use]
    pub fn catalogue(&self) -> Arc<Catalogue> {
        let Some(folder) = &self.folder else { return Arc::default() };
        let stamp = stamp(&Self::index_path(folder));
        let mut read = self.shared.read.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((s, c)) = &*read
            && *s == stamp
        {
            return Arc::clone(c);
        }
        // Editions already read and checked needn't be again.
        let old = read.take().map(|(_, c)| c).unwrap_or_default();
        let made = Arc::new(load(folder, &old));
        *read = Some((stamp, Arc::clone(&made)));
        made
    }

    /// Reads the library again, checking every edition's bytes.
    pub fn refresh(&self) -> Arc<Catalogue> {
        *self.shared.read.lock().unwrap_or_else(PoisonError::into_inner) = None;
        self.catalogue()
    }

    /// An installed lesson: the edition that opens, or the one whose
    /// version or digest is `edition`.
    ///
    /// # Errors
    /// When it isn't installed, or that edition isn't kept or can't be read.
    pub fn find(&self, id: &str, edition: Option<&str>) -> Result<Arc<Package>> {
        let all = self.catalogue();
        let Some(i) = all.find(id) else {
            return Err(match all.broken.iter().find(|b| b.id == id) {
                Some(b) => err(ErrorCode::IoError, format!("The lesson {id} can't be opened: {}", b.why))
                    .hint("Import its file again to repair it, or remove it."),
                None => err(ErrorCode::UnknownId, format!("There is no lesson called {id}."))
                    .hint("lesson.list lists them."),
            });
        };
        let Some(e) = edition else { return Ok(Arc::clone(&i.package)) };
        if i.package.version.to_string() == e || i.package.digest == e {
            return Ok(Arc::clone(&i.package));
        }
        let held = i.editions.iter().find(|h| h.version == e || h.digest == e).ok_or_else(|| {
            let kept = i.editions.iter().map(|h| h.version.as_str()).collect::<Vec<_>>().join(", ");
            err(ErrorCode::UnknownId, format!("The edition {e} of {} isn't here.", i.package.title()))
                .hint(format!("Kept here: {kept}. Import the file of the one you want."))
        })?;
        read_edition(self.home()?, id, held).map(Arc::new).map_err(|why| {
            err(ErrorCode::IoError, format!("The edition {} can't be used: {why}", held.version))
                .hint("Import its file again to repair it.")
        })
    }

    /// Notes that `digest` was proved, with what the proof found.
    pub(crate) fn proved(&self, digest: &str, proof: &Json) {
        self.shared.proved.lock().unwrap_or_else(PoisonError::into_inner).insert(digest.to_owned(), proof.clone());
    }

    pub(crate) fn proof_of(&self, digest: &str) -> Option<Json> {
        self.shared.proved.lock().unwrap_or_else(PoisonError::into_inner).get(digest).cloned()
    }

    /// Installs a lesson that was read and proved, and makes it the one that
    /// opens. `replaces` is the version the caller saw there.
    ///
    /// # Errors
    /// When another edition is there than the caller saw, its version is
    /// taken by other contents, or the library can't be written.
    pub fn install(&self, p: &Package, replaces: Option<&str>, mut origin: Origin) -> Result<Change> {
        let folder = self.home()?;
        let _writing = Self::writing(folder)?;
        let mut index = index_to_change(folder)?;
        let version = p.version.to_string();
        let shelf = index.lessons.entry(p.id.clone()).or_default();
        let active = shelf.editions.iter().find(|e| e.digest == shelf.active).cloned();
        if let Some(there) = shelf.editions.iter().find(|e| e.version == version && e.digest != p.digest) {
            let why = format!("{} {version} is here already, with other contents.", p.title());
            return Err(err(ErrorCode::NameTaken, why).hint(format!(
                "Ask its author for a new edition, after {}. Two files can't be the same edition.",
                there.version
            )));
        }
        if let Some(who) = active.as_ref().and_then(|a| a.origin.publisher.as_ref())
            && origin.publisher.as_ref() != Some(who)
        {
            let why = format!("The {} here comes from {who}, and this file can't show that it does.", p.title());
            return Err(err(ErrorCode::NotAllowed, why).hint("Remove that one first, if you want this one."));
        }
        let same = active.as_ref().is_some_and(|a| a.digest == p.digest);
        if !same && active.as_ref().map(|a| a.version.as_str()) != replaces {
            let why = match &active {
                Some(a) => format!("{} {} is installed.", p.title(), a.version),
                None => format!("{} isn't installed any more.", p.title()),
            };
            let hint = match &active {
                Some(a) => format!("To put {version} in its place, say that it replaces {}.", a.version),
                None => "Review it again.".to_owned(),
            };
            return Err(err(ErrorCode::StaleRev, why).hint(hint));
        }
        // The bytes first: an index never names what isn't there.
        let content = Self::content_path(folder, &p.digest);
        let whole = std::fs::read(&content).is_ok_and(|b| sha256::hex(&b) == p.digest);
        if !whole {
            write_safely(&content, &p.bytes, false)?;
        }
        let how = match &active {
            Some(_) if same && whole => "unchanged",
            Some(_) if same => "repaired",
            None => "installed",
            Some(a) if a.version.parse::<Version>().is_ok_and(|v| v > p.version) => "went back",
            Some(_) => "updated",
        };
        if how == "unchanged" {
            return Ok(self.changed(p, how, index.generation));
        }
        if self.draft_path(&p.id).is_some_and(|d| d.is_file()) {
            origin.kind = "own".into();
        }
        if !shelf.editions.iter().any(|e| e.digest == p.digest) {
            shelf.editions.push(Held {
                version: version.clone(),
                digest: p.digest.clone(),
                installed: now(),
                origin,
                proved: env!("CARGO_PKG_VERSION").into(),
            });
        }
        shelf.active.clone_from(&p.digest);
        let mut dropped = Vec::new();
        while shelf.editions.len() > EDITIONS {
            let Some(oldest) = shelf.editions.iter().position(|e| e.digest != shelf.active) else { break };
            dropped.push(shelf.editions.remove(oldest).digest);
        }
        let generation = self.write_index(folder, index)?;
        sweep(folder, &dropped);
        Ok(self.changed(p, how, generation))
    }

    fn changed(&self, p: &Package, how: &'static str, generation: u64) -> Change {
        let (id, version, digest) = (p.id.clone(), p.version.to_string(), p.digest.clone());
        Change { id, version, digest, how, generation }
    }

    /// Makes a kept edition the one that opens.
    ///
    /// # Errors
    /// When it isn't kept or can't be read, or another is active than the
    /// caller saw.
    pub fn activate(&self, id: &str, edition: &str, replaces: &str) -> Result<Change> {
        let p = self.find(id, Some(edition))?;
        let folder = self.home()?;
        let _writing = Self::writing(folder)?;
        let mut index = index_to_change(folder)?;
        let generation = index.generation;
        let shelf = index.lessons.get_mut(id).ok_or_else(|| gone(id))?;
        if shelf.active == p.digest {
            return Ok(self.changed(&p, "unchanged", generation));
        }
        seen(shelf, replaces)?;
        if !shelf.editions.iter().any(|e| e.digest == p.digest) {
            return Err(gone(id));
        }
        let now = shelf.editions.iter().find(|e| e.digest == shelf.active).map(|e| e.version.clone());
        let back = now.and_then(|v| v.parse::<Version>().ok()).is_some_and(|v| v > p.version);
        shelf.active.clone_from(&p.digest);
        let generation = self.write_index(folder, index)?;
        Ok(self.changed(&p, if back { "went back" } else { "updated" }, generation))
    }

    /// Takes a lesson out, with every edition. Saved comps and progress stay.
    ///
    /// # Errors
    /// When it isn't there, or another edition is than the caller saw.
    pub fn remove(&self, id: &str, replaces: Option<&str>) -> Result<Change> {
        let folder = self.home()?;
        let _writing = Self::writing(folder)?;
        let mut index = index_to_change(folder)?;
        let shelf = index.lessons.get(id).ok_or_else(|| gone(id))?;
        if let Some(v) = replaces {
            seen(shelf, v)?;
        }
        let held = shelf.editions.iter().find(|e| e.digest == shelf.active).or(shelf.editions.last());
        let (version, digest) = held.map(|h| (h.version.clone(), h.digest.clone())).unwrap_or_default();
        let dropped: Vec<String> = shelf.editions.iter().map(|e| e.digest.clone()).collect();
        index.lessons.remove(id);
        let generation = self.write_index(folder, index)?;
        sweep(folder, &dropped);
        Ok(Change { id: id.to_owned(), version, digest, how: "removed", generation })
    }

    fn write_index(&self, folder: &Path, mut index: Index) -> Result<u64> {
        index.format = KEPT;
        index.generation += 1;
        let path = Self::index_path(folder);
        write_kept(&path, &index)?;
        Ok(index.generation)
    }

    // ---- Progress and attempts ------------------------------------------

    /// What is known of the learner.
    #[must_use]
    pub fn progress(&self) -> Progress {
        self.folder.as_ref().map(|f| read_kept(&f.join("progress.json"))).unwrap_or_default()
    }

    /// Notes how far the learner is. A lesson once done stays so for that
    /// edition.
    ///
    /// # Errors
    /// When it can't be written.
    pub fn note(&self, lesson: &Edition, page: Option<usize>, hints: Option<usize>, done: bool) -> Result<Record> {
        let folder = self.home()?;
        let _writing = Self::writing(folder)?;
        let path = folder.join("progress.json");
        let mut all: Progress = read_kept(&path);
        all.format = KEPT;
        let r = all.lessons.entry(lesson.id().to_owned()).or_default().entry(lesson.key().to_owned()).or_default();
        let before = r.clone();
        r.version = lesson.version().map(|v| v.to_string()).unwrap_or_default();
        r.page = page.unwrap_or(r.page);
        r.hints = hints.unwrap_or(r.hints);
        r.done |= done;
        if *r != before {
            r.at = now();
            let out = r.clone();
            write_kept(&path, &all)?;
            return Ok(out);
        }
        Ok(before)
    }

    /// Forgets all progress with a lesson: whether there was any.
    ///
    /// # Errors
    /// When it can't be written.
    pub fn forget(&self, id: &str) -> Result<bool> {
        let folder = self.home()?;
        let _writing = Self::writing(folder)?;
        let path = folder.join("progress.json");
        let mut all: Progress = read_kept(&path);
        let had = all.lessons.remove(id).is_some();
        if had {
            write_kept(&path, &all)?;
        }
        Ok(had)
    }

    /// Remembers that the comp at `path` is a try at a lesson.
    ///
    /// # Errors
    /// When it can't be written.
    pub fn attempted(&self, path: &Path, lesson: &Edition) -> Result<()> {
        let Some(folder) = &self.folder else { return Ok(()) };
        let _writing = Self::writing(folder)?;
        let file = folder.join("attempts.json");
        let mut all: Attempts = read_kept(&file);
        all.format = KEPT;
        let attempt = Attempt {
            id: lesson.id().to_owned(),
            version: lesson.version().map(|v| v.to_string()),
            digest: lesson.package().map(|p| p.digest.clone()),
            at: now(),
        };
        all.comps.insert(comp_key(path), attempt);
        while all.comps.len() > ATTEMPTS {
            let Some(oldest) = all.comps.iter().min_by_key(|(_, a)| a.at).map(|(k, _)| k.clone()) else { break };
            all.comps.remove(&oldest);
        }
        write_kept(&file, &all)
    }

    /// The lesson the comp at `path` is a try at.
    #[must_use]
    pub fn attempt(&self, path: &Path) -> Option<Attempt> {
        let all: Attempts = read_kept(&self.folder.as_ref()?.join("attempts.json"));
        all.comps.get(&comp_key(path)).cloned()
    }
}

fn gone(id: &str) -> ModelError {
    err(ErrorCode::UnknownId, format!("The lesson {id} isn't installed.")).hint("lesson.list lists them.")
}

/// Refuses a change made on an older look at the library.
fn seen(shelf: &Shelf, version: &str) -> Result<()> {
    match shelf.editions.iter().find(|e| e.digest == shelf.active) {
        Some(a) if a.version == version => Ok(()),
        Some(a) => Err(err(ErrorCode::StaleRev, format!("The edition installed is {}, not {version}.", a.version))
            .hint("Look at the library again, then do it.")),
        // A shelf without its active edition is broken: let it be mended.
        None => Ok(()),
    }
}

/// One name for a comp's file, however it was opened.
fn comp_key(path: &Path) -> String {
    let full = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let s = full.to_string_lossy().replace('\\', "/");
    if cfg!(windows) { s.to_lowercase() } else { s }
}

fn stamp(path: &Path) -> Stamp {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// Deletes editions nothing names any more. A session that has one open has
/// it in memory.
fn sweep(folder: &Path, digests: &[String]) {
    for d in digests {
        let _ = std::fs::remove_file(LessonLibrary::content_path(folder, d));
    }
}

fn write_kept<T: Serialize>(path: &Path, what: &T) -> Result<()> {
    let mut text = serde_json::to_string_pretty(what)
        .map_err(|e| err(ErrorCode::IoError, format!("Can't write {}: {e}.", path.display())))?;
    text.push('\n');
    // A file that doesn't read isn't worth keeping over the last that did.
    let reads = std::fs::read(path).is_ok_and(|b| serde_json::from_slice::<Json>(&b).is_ok());
    if !reads && path.is_file() {
        let _ = std::fs::rename(path, path.with_extension("json.broken"));
    }
    write_safely(path, text.as_bytes(), reads)
}

/// A file the library keeps, or the one before it when that doesn't read.
fn read_kept<T: DeserializeOwned + Default>(path: &Path) -> T {
    let read = |p: &Path| serde_json::from_slice(&std::fs::read(p).ok()?).ok();
    read(path).or_else(|| read(&bak_path(path))).unwrap_or_default()
}

/// The index, and why it isn't the latest, if it isn't.
fn read_index(folder: &Path) -> (Index, Option<String>) {
    let path = LessonLibrary::index_path(folder);
    let Ok(bytes) = std::fs::read(&path) else { return (Index::default(), None) };
    let index = serde_json::from_slice::<Index>(&bytes).ok();
    let format = serde_json::from_slice::<Json>(&bytes).ok().and_then(|v| v["format"].as_u64());
    if format.is_some_and(|f| f > u64::from(KEPT)) {
        let why = "Your lesson library was last used by a newer ProtoStar, so its lessons can't be shown here.";
        return (Index { format: u32::MAX, ..Index::default() }, Some(why.into()));
    }
    if let Some(i) = index {
        return (i, None);
    }
    let before = std::fs::read(bak_path(&path)).ok().and_then(|b| serde_json::from_slice::<Index>(&b).ok());
    match before {
        Some(i) => (i, Some("The lesson library's index was damaged. This is how it was one change before.".into())),
        None => (
            Index::default(),
            Some("The lesson library's index is damaged. Import your lesson files again to rebuild it.".into()),
        ),
    }
}

/// The index for a change: refused where writing it would lose a newer
/// ProtoStar's.
fn index_to_change(folder: &Path) -> Result<Index> {
    match read_index(folder) {
        (Index { format: u32::MAX, .. }, why) => {
            Err(err(ErrorCode::IoError, why.unwrap_or_default()).hint("Update ProtoStar to change it."))
        }
        (i, _) => Ok(i),
    }
}

/// Reads a kept edition again, trusting nothing about the file.
fn read_edition(folder: &Path, id: &str, held: &Held) -> std::result::Result<Package, String> {
    let path = LessonLibrary::content_path(folder, &held.digest);
    let long = std::fs::metadata(&path).map_err(|_| "its file is missing.".to_owned())?.len();
    if long > package::MAX_BYTES as u64 {
        return Err("its file has changed.".into());
    }
    let bytes = std::fs::read(&path).map_err(|_| "its file can't be read.".to_owned())?;
    if sha256::hex(&bytes) != held.digest {
        return Err("its file has changed.".into());
    }
    let p = Package::read(&bytes)
        .map_err(|t| t.first().map_or_else(|| "it doesn't read.".to_owned(), |t| t.text.clone()))?;
    if p.id != id || p.version.to_string() != held.version {
        return Err("its file is another lesson's.".into());
    }
    Ok(p)
}

/// Everything the index names, with what `old` had read already.
fn load(folder: &Path, old: &Catalogue) -> Catalogue {
    let (index, trouble) = read_index(folder);
    let mut out = Catalogue { generation: index.generation, trouble, ..Catalogue::default() };
    let is_digest = |d: &str| d.len() == 64 && d.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    for (id, shelf) in index.lessons {
        // A digest names a file: nothing but one may.
        if !is_lesson_id(&id) || !shelf.editions.iter().all(|e| is_digest(&e.digest)) {
            let why = "its entry in the library is damaged.".into();
            out.broken.push(Broken { id, version: String::new(), why });
            continue;
        }
        let Some(held) = shelf.editions.iter().find(|e| e.digest == shelf.active) else {
            let why = "the library doesn't say which edition to open.".into();
            out.broken.push(Broken { id, version: String::new(), why });
            continue;
        };
        let known = old.installed.iter().find(|i| i.package.digest == held.digest && i.package.id == id);
        match known.map_or_else(|| read_edition(folder, &id, held).map(Arc::new), |i| Ok(Arc::clone(&i.package))) {
            Ok(package) => out.installed.push(Installed { package, editions: shelf.editions }),
            Err(why) => out.broken.push(Broken { id, version: held.version.clone(), why }),
        }
    }
    out.installed.sort_by_cached_key(|i| (i.package.title().to_lowercase(), i.package.id.clone()));
    out
}

/// The library this user's ProtoStar keeps: beside its other files, or where
/// `PROTOSTAR_LESSON_PATH` says.
#[must_use]
pub fn default_folder() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("PROTOSTAR_LESSON_PATH").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("ProtoStar").join("lessons"))
}
