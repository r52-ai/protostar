// SPDX-License-Identifier: MIT OR Apache-2.0
//! Session-local Read dependencies. No filesystem walks on the UI thread.
//! Keep the previous scan during the next one so a change on disk can retire
//! a completed playback frame even when the graph revision did not move.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path};
use std::time::{Duration, Instant, SystemTime};

use protostar_engine::{Stop, Worker, expand};
use protostar_graph::{Comp, Graph, Id};
use protostar_io::{image::ImageFile, sequence::Sequence};
use serde_json::{Value as Json, json};

mod dialog;

const PERIOD: Duration = Duration::from_secs(5);

#[derive(Clone, PartialEq, Eq)]
struct Source {
    id: Id,
    name: String,
    path: String,
    full: String,
}

fn sources(comp: &Comp) -> Vec<Source> {
    fn visit(g: &Graph, prefix: &str, variables: &BTreeMap<String, String>, out: &mut Vec<Source>) {
        for (&id, node) in &g.nodes {
            if let Some(child) = &node.graph {
                visit(child, &format!("{prefix}{} / ", node.name), variables, out);
            } else if let Some(path) = crate::footage::path_of(node) {
                let name = format!("{prefix}{}", node.name);
                let full = expand(&path, variables);
                out.push(Source { id, name, path, full });
            }
        }
    }
    let mut out = Vec::new();
    visit(&comp.graph, "", &comp.settings.variables, &mut out);
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

#[derive(Debug, PartialEq, Eq)]
struct FileStamp {
    frame: i64,
    bytes: u64,
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
}

#[derive(Debug, PartialEq, Eq)]
struct Check {
    files: Vec<FileStamp>,
    summary: String,
    problem: Option<String>,
}

type Checks = BTreeMap<String, Check>;

/// A sequence listing is scoped to one worker job. Never let a monitor
/// result stand in for a new play request or the second pass of a relink.
struct Scan<'a> {
    path: &'a str,
    seq: Sequence,
    frames: BTreeMap<i64, Option<std::fs::Metadata>>,
}

impl<'a> Scan<'a> {
    fn new(path: &'a str) -> Self {
        Self { path, seq: Sequence::parse(Path::new(path)), frames: BTreeMap::new() }
    }

    fn list(dir: &Path, scans: &mut [Self], stop: &Stop) -> std::io::Result<()> {
        let mut entries = std::fs::read_dir(dir)?;
        while !stop.is_stopped() {
            let Some(entry) = entries.next() else { break };
            let entry = entry?;
            let name = entry.file_name();
            let text = name.to_string_lossy();
            for scan in scans.iter_mut() {
                let Some(frame) = scan.seq.frame_number(&text) else { continue };
                // A wider spelling can match but must never supply the stamp
                // for a different file. Keep the frame even when only the
                // wider name exists, so opening the expected path fails.
                let stamp = scan.frames.entry(frame).or_default();
                if scan.seq.path(frame).file_name() == Some(&name) {
                    // Windows already supplies these attributes in the listing.
                    // Follow links via the normal path lookup below instead.
                    *stamp = entry.metadata().ok().filter(|m| m.is_file());
                }
            }
        }
        Ok(())
    }
}

fn inspect_paths(paths: &BTreeSet<String>, relink: bool, stop: &Stop) -> Checks {
    let mut checks = Checks::new();
    let mut folders: BTreeMap<&Path, Vec<Scan<'_>>> = BTreeMap::new();
    for path in paths {
        if stop.is_stopped() {
            return Checks::new();
        }
        let mut scan = Scan::new(path);
        if scan.seq.is_single() || scan.seq.is_movie() {
            // Stills and movies each have one dependency. Don't list their
            // directory or open a movie decoder just to poll a file.
            scan.frames.insert(1, None);
            let result = Check::inspect(scan, relink, stop).unwrap_or_else(Check::failed);
            checks.insert(path.clone(), result);
        } else {
            let dir = Path::new(path).parent().unwrap_or(Path::new(""));
            folders.entry(dir).or_default().push(scan);
        }
    }
    for (dir, mut scans) in folders {
        if stop.is_stopped() {
            return Checks::new();
        }
        let listing = Scan::list(dir, &mut scans, stop);
        for scan in scans {
            if stop.is_stopped() {
                return Checks::new();
            }
            let path = scan.path.to_owned();
            // An interrupted listing cannot qualify a partial set of frames.
            let check = match &listing {
                Ok(()) => Check::inspect(scan, relink, stop).unwrap_or_else(Check::failed),
                Err(e) => Check::failed(format!("{}: {e}", dir.display())),
            };
            checks.insert(path, check);
        }
    }
    checks
}

impl Check {
    fn failed(reason: String) -> Self {
        Self { files: Vec::new(), summary: "Unavailable".into(), problem: Some(reason) }
    }

    fn inspect(scan: Scan<'_>, preview: bool, stop: &Stop) -> Result<Self, String> {
        let Scan { seq, frames, .. } = scan;
        let Some(&first) = frames.keys().next() else { return Err("No matching frames".into()) };
        let mut files = Vec::with_capacity(frames.len());
        let mut gaps = vec![];
        let mut previous = first;
        for (frame, listed) in frames {
            if stop.is_stopped() {
                return Err("Cancelled".into());
            }
            if previous.abs_diff(frame) > 1 && gaps.len() < 4 {
                let (a, b) = (previous + 1, frame - 1);
                gaps.push(if a == b { a.to_string() } else { format!("{a}–{b}") });
            }
            previous = frame;
            let meta = match listed {
                Some(meta) => meta,
                None => {
                    let path = seq.path(frame);
                    path.metadata().map_err(|e| format!("{} · {e}", path.display()))?
                }
            };
            if !meta.is_file() || meta.len() == 0 {
                return Err(format!("Empty or invalid file · {}", seq.path(frame).display()));
            }
            files.push(FileStamp {
                frame,
                bytes: meta.len(),
                modified: meta.modified().ok(),
                created: meta.created().ok(),
            });
        }
        let mut summary = if seq.is_movie() {
            "Movie".into()
        } else if seq.is_single() {
            "Still".into()
        } else {
            format!("{} frames · {first}–{previous}", files.len())
        };
        if preview && gaps.is_empty() {
            let file = ImageFile::open(&seq.path(first)).map_err(|e| e.to_string())?;
            let parts = file.parts().map_err(|e| e.to_string())?;
            let window = parts.first().ok_or("No image parts")?.display_window;
            if let ImageFile::Movie(m) = &file {
                summary = format!("Movie · {} frames", m.movie.info.frames);
            }
            summary.push_str(&format!(" · {} × {}", window.width(), window.height()));
        }
        let problem = (!gaps.is_empty()).then(|| {
            let count = u128::from(first.abs_diff(previous)) + 1 - files.len() as u128;
            let more = if gaps.len() == 4 { " (first four gaps)" } else { "" };
            format!("{count} missing · {}{more}", gaps.join(", "))
        });
        Ok(Self { files, summary, problem })
    }
}

#[derive(Default, Clone, PartialEq, Eq)]
struct Edit {
    // None replaces a folder, including subfolders. Some changes just one Read.
    one: Option<Id>,
    from: String,
    to: String,
}

impl Edit {
    fn targets(&self, reads: &[Source], variables: &BTreeMap<String, String>) -> Result<Vec<Source>, String> {
        let to = self.to.trim();
        if to.is_empty() {
            return Err("Choose a replacement first.".into());
        }
        let root = self.from.trim();
        if self.one.is_none() && root.is_empty() {
            return Err("Choose the original folder.".into());
        }
        let mut targets = Vec::new();
        for read in reads {
            let path = if let Some(id) = self.one {
                if read.id != id {
                    continue;
                }
                to.to_owned()
            } else {
                let Ok(suffix) = Path::new(&read.full).strip_prefix(root) else { continue };
                // Only replace a whole directory prefix, never part of another
                // folder name or a path that climbs out of the chosen tree.
                if suffix.as_os_str().is_empty() || suffix.components().any(|c| !matches!(c, Component::Normal(_))) {
                    return Err(format!("Choose a parent folder for {}.", read.name));
                }
                Path::new(to).join(suffix).to_string_lossy().into_owned()
            }
            .replace('\\', "/");
            let full = expand(&path, variables);
            if Path::new(&full) != Path::new(&read.full) {
                targets.push(Source { path, full, ..read.clone() });
            }
        }
        if targets.is_empty() {
            return Err("No Read paths would change. Check the original folder and replacement.".into());
        }
        Ok(targets)
    }
}

struct Preview {
    targets: Vec<Source>,
    checks: Checks,
}

impl Preview {
    fn valid(&self) -> bool {
        !self.targets.is_empty()
            && self.targets.iter().all(|r| self.checks.get(&r.full).is_some_and(|c| c.problem.is_none()))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Task {
    Monitor,
    Preflight,
    Preview,
    Apply,
}

pub(crate) struct Media {
    worker: Worker<Checks>,
    pending: Option<Task>,
    stamp: Option<(u64, u64)>,
    reads: Vec<Source>,
    checks: Checks,
    changed: BTreeSet<String>,
    next: Instant,
    active: (bool, bool),
    dismissed: bool,
    pub open: bool,
    edit: Option<Edit>,
    preview: Option<Preview>,
    pub error: Option<String>,
}

#[derive(Default)]
pub(crate) struct Update {
    pub invalidate: bool,
    pub relink: Vec<Json>,
}

impl Media {
    pub fn new(ctx: &egui::Context) -> Self {
        let ctx = ctx.clone();
        Self {
            worker: Worker::new(Duration::ZERO, move || ctx.request_repaint()),
            pending: None,
            stamp: None,
            reads: Vec::new(),
            checks: Checks::new(),
            changed: BTreeSet::new(),
            next: Instant::now(),
            active: (false, false),
            dismissed: false,
            open: false,
            edit: None,
            preview: None,
            error: None,
        }
    }

    fn cancel(&mut self) {
        self.worker.discard();
        self.pending = None;
        self.preview = None;
        self.error = None;
        self.next = Instant::now();
    }

    /// A warm range can start on the very next UI pass. Require an inventory
    /// begun after the play request, even if a periodic scan just finished.
    pub fn before_play(&mut self, comp: &Comp, stamp: (u64, u64)) -> bool {
        let invalidate = self.sync(comp, stamp);
        if !self.reads.is_empty() && self.edit.is_none() {
            self.worker.discard();
            self.start(Task::Preflight);
        }
        invalidate
    }

    pub fn checking_for_play(&self) -> bool {
        self.pending == Some(Task::Preflight)
    }

    fn start(&mut self, task: Task) {
        let relink = matches!(task, Task::Preview | Task::Apply);
        let list = if relink { &self.preview.as_ref().unwrap().targets } else { &self.reads };
        let paths: BTreeSet<_> = list.iter().map(|s| s.full.clone()).collect();
        self.pending = Some(task);
        self.worker.submit(move |stop| inspect_paths(&paths, relink, stop));
    }

    fn accept(&mut self, checks: Checks) -> bool {
        let mut invalidate = false;
        for (path, check) in &checks {
            if let Some(before) = self.checks.get(path) {
                if before != check {
                    self.changed.insert(path.clone());
                    self.dismissed = false;
                    invalidate = true;
                }
            } else if check.problem.is_some() {
                self.dismissed = false;
            }
        }
        self.changed.retain(|p| checks.contains_key(p));
        self.checks = checks;
        invalidate
    }

    /// Discard the outgoing comp's jobs and any relink whose Read inputs
    /// have since changed. Graph layout and frame changes need no disk I/O.
    pub fn sync(&mut self, comp: &Comp, stamp: (u64, u64)) -> bool {
        if self.stamp == Some(stamp) {
            return false;
        }
        let fresh = self.stamp.is_none_or(|s| s.0 != stamp.0);
        self.stamp = Some(stamp);
        let inputs = sources(comp);
        if !fresh && inputs == self.reads {
            return false;
        }
        self.cancel();
        self.dismissed = false;
        let old = std::mem::replace(&mut self.reads, inputs);
        if fresh {
            self.close();
            self.checks.clear();
            self.changed.clear();
            return false;
        }
        if self.edit.take().is_some() {
            self.error = Some("Read paths changed. Start a new preview.".into());
        }
        self.checks.retain(|p, _| self.reads.iter().any(|r| r.full == *p));
        self.changed.retain(|p| self.checks.contains_key(p));
        // Retire warm frames after relink, direct edits, variable changes and undo/redo.
        self.reads.iter().any(|r| old.iter().any(|o| o.id == r.id && o.full != r.full))
    }

    pub fn poll(&mut self, ctx: &egui::Context, comp: &Comp, stamp: (u64, u64), playing: bool) -> Update {
        let mut update = Update { invalidate: self.sync(comp, stamp), ..Update::default() };
        if let Some((_, checks)) = self.worker.take() {
            self.next = Instant::now() + PERIOD;
            match self.pending.take() {
                Some(Task::Monitor | Task::Preflight) => update.invalidate |= self.accept(checks),
                Some(Task::Preview) => self.preview.as_mut().unwrap().checks = checks,
                Some(Task::Apply) => {
                    let preview = self.preview.as_mut().unwrap();
                    let same = self
                        .edit
                        .as_ref()
                        .and_then(|e| e.targets(&self.reads, &comp.settings.variables).ok())
                        .is_some_and(|t| t == preview.targets)
                        && preview.checks == checks;
                    preview.checks = checks;
                    if same && preview.valid() {
                        update.relink = preview
                            .targets
                            .iter()
                            .map(|s| json!({"cmd":"param.set","node":s.id,"param":"path","value":s.path}))
                            .collect();
                    } else {
                        self.error = Some("Replacement changed. Review a new preview before applying.".into());
                        self.preview = None;
                    }
                }
                None => {}
            }
        }
        let active = (playing, ctx.input(|i| i.focused));
        if (playing && !self.active.0) || (active.1 && !self.active.1) {
            self.next = Instant::now();
        }
        self.active = active;
        if !self.reads.is_empty() && self.pending.is_none() && self.edit.is_none() {
            if Instant::now() >= self.next {
                self.start(Task::Monitor);
            } else {
                ctx.request_repaint_after(self.next.saturating_duration_since(Instant::now()));
            }
        }
        update
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_folder_keeps_separate_stamps_and_refreshes_middle_frames() {
        let dir = std::env::temp_dir().join(format!("protostar-shared-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = |name: &str| dir.join(name).to_str().unwrap().to_owned();
        let a = path("hero.####.exr");
        let b = path("fx.%04d.exr");
        let missing = path("missing/other.@@@@.exr");
        let paths = BTreeSet::from([a.clone(), b.clone(), missing.clone()]);
        let hero = path("hero.0001.exr");
        let fx = path("fx.0001.exr");
        let middle = path("hero.0002.exr");
        let last = path("hero.0003.exr");
        let extra = path("hero.00001.exr");
        for name in [&hero, &middle, &last, &fx] {
            std::fs::write(name, b"one").unwrap();
        }
        std::fs::write(&extra, b"padding alias").unwrap();
        let scan = || inspect_paths(&paths, false, &Stop::new());
        let initial = scan();
        assert_eq!(initial[&a].summary, "3 frames · 1–3");
        assert_eq!(initial[&a].files[0].bytes, 3);
        assert_eq!(initial[&b].files.len(), 1);
        assert!(initial[&missing].problem.is_some());
        assert_eq!(initial, scan());
        // A timestamp change alone on a non-leading frame must invalidate.
        let older = SystemTime::now() - Duration::from_secs(3600);
        std::fs::OpenOptions::new().write(true).open(&middle).unwrap().set_modified(older).unwrap();
        let updated = scan();
        assert_ne!(initial[&a], updated[&a]);
        assert_eq!(initial[&b], updated[&b]);
        std::fs::remove_file(&middle).unwrap();
        assert_eq!(scan()[&a].problem.as_deref(), Some("1 missing · 2"));
        std::fs::write(&fx, []).unwrap();
        std::fs::remove_file(&hero).unwrap();
        let broken = scan();
        assert!(broken[&a].problem.as_ref().unwrap().contains("hero.0001.exr"));
        assert!(broken[&b].problem.as_ref().unwrap().contains("Empty or invalid file"));
        for file in [last, extra, fx] {
            std::fs::remove_file(file).unwrap();
        }
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn stopped_inventory_never_publishes_an_incomplete_listing() {
        let stop = Stop::new();
        stop.stop();
        let paths = BTreeSet::from(["absent/still.png".into(), "absent/plate.####.exr".into()]);
        assert!(inspect_paths(&paths, true, &stop).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn sequence_links_follow_the_target_and_detect_missing_files() {
        let dir = std::env::temp_dir().join(format!("protostar-links-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let frame = dir.join("plate.-0001.exr");
        let target = dir.join("actual.exr");
        std::fs::write(&target, b"one").unwrap();
        std::os::unix::fs::symlink(&target, &frame).unwrap();
        let paths = BTreeSet::from([dir.join("plate.####.exr").to_str().unwrap().to_owned()]);
        let scan = || inspect_paths(&paths, false, &Stop::new()).into_values().next().unwrap();
        assert_eq!(scan().files[0].bytes, 3);
        std::fs::remove_file(target).unwrap();
        assert!(scan().problem.is_some());
        std::fs::remove_file(frame).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    /// Read-only repeatable measurement, including the cost of listing each
    /// directory. No rendering, decoder startup, journal or file writes.
    #[test]
    #[ignore = "set PROTOSTAR_PLAY_COMP to a stable comp with online media"]
    fn measure_inventory() {
        let path = std::env::var_os("PROTOSTAR_PLAY_COMP").unwrap();
        let comp = Comp::open(Path::new(&path)).unwrap();
        let paths: BTreeSet<_> = sources(&comp).into_iter().map(|r| r.full).collect();
        assert!(!paths.is_empty());
        let stop = Stop::new();
        let mut baseline = None;
        let mut elapsed = Vec::new();
        for _ in 0..11 {
            let start = Instant::now();
            let checks = inspect_paths(&paths, false, &stop);
            elapsed.push(start.elapsed());
            assert_eq!(checks.len(), paths.len());
            for (path, check) in &checks {
                assert!(check.problem.is_none(), "{path}: {:?}", check.problem);
            }
            if let Some(before) = &baseline {
                assert!(before == &checks, "media changed during measurement");
            } else {
                baseline = Some(checks);
            }
        }
        let files: usize = baseline.unwrap().values().map(|c| c.files.len()).sum();
        let first = elapsed[0];
        elapsed.sort_unstable();
        eprintln!(
            "{} paths, {files} files, first {first:?}, median {:?}, worst {:?}",
            paths.len(),
            elapsed[5],
            elapsed[10]
        );
    }

    fn source(id: &str, path: &str) -> Source {
        Source { id: id.parse().unwrap(), name: id.into(), path: path.into(), full: path.into() }
    }

    #[test]
    fn folder_replacement_matches_a_whole_prefix_and_preserves_frame_tokens() {
        let edit = Edit { one: None, from: "shot/v1".into(), to: "@NEW".into() };
        let vars = BTreeMap::from([("NEW".to_owned(), "shot/v2".to_owned())]);
        let reads = [
            source("n_000001", "shot/v1/hero/plate.%04d.exr"),
            source("n_000002", "shot/v10/hero/plate.%04d.exr"),
            source("n_000003", "other/shot/v1/hero/plate.%04d.exr"),
        ];
        let targets = edit.targets(&reads, &vars).unwrap();
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].path, "@NEW/hero/plate.%04d.exr");
        assert_eq!(targets[0].full, "shot/v2/hero/plate.%04d.exr");
        let escaped = [source("n_000004", "shot/v1/../different/plate.####.exr")];
        assert!(edit.targets(&escaped, &vars).is_err());
        assert!(edit.targets(&reads[1..], &vars).is_err());
    }

    #[test]
    fn zero_length_media_and_unsupported_replacements_are_refused() {
        let dir = std::env::temp_dir().join(format!("protostar-invalid-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bad.png");
        let paths = BTreeSet::from([path.to_str().unwrap().to_owned()]);
        let check = || inspect_paths(&paths, true, &Stop::new()).into_values().next().unwrap().problem;
        std::fs::write(&path, []).unwrap();
        assert!(check().is_some());
        std::fs::write(&path, b"not an image").unwrap();
        assert!(check().is_some());
    }
}
