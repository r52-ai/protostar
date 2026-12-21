// SPDX-License-Identifier: MIT OR Apache-2.0
//! Comps that were never saved (ADR 0057). While a comp has no path, each
//! change writes the whole of it to a file in a folder of the app's own, so
//! a crash, a closed window or a new comp loses nothing.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Where an unnamed comp is kept.
#[derive(Debug, Default)]
pub struct Keep {
    /// The folder; `None` keeps nothing.
    pub folder: Option<PathBuf>,
    file: Option<PathBuf>,
}

/// A comp that was never saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub path: PathBuf,
    pub changed: SystemTime,
}

impl Keep {
    #[must_use]
    pub fn new(folder: Option<PathBuf>) -> Self {
        Self { folder, file: None }
    }

    /// Writes `text`, replacing what was kept of this comp. A warning when
    /// it can't.
    pub fn write(&mut self, text: &str) -> Option<String> {
        let folder = self.folder.as_deref()?;
        let path = self.file.get_or_insert_with(|| fresh(folder)).clone();
        let write = || -> std::result::Result<(), String> {
            std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
            protostar_graph::file::write_safely(&path, text.as_bytes(), false).map_err(|e| e.message)
        };
        write().err().map(|e| format!("Couldn't keep a copy of this unsaved comp: {e}"))
    }

    /// The comp was saved, or is empty again: its copy goes.
    pub fn done(&mut self) {
        if let Some(p) = self.file.take() {
            let _ = std::fs::remove_file(p);
        }
    }

    /// The copy of the comp that is open.
    #[must_use]
    pub fn file(&self) -> Option<&Path> {
        self.file.as_deref()
    }

    /// Whether `path` is one of the kept comps.
    #[must_use]
    pub fn has(&self, path: &Path) -> bool {
        self.folder.as_deref().is_some_and(|f| path.parent() == Some(f))
    }

    /// Goes on with a kept comp, under a name of its own: another ProtoStar
    /// may still be writing the first.
    pub fn take_over(&mut self, path: &Path) {
        let Some(folder) = self.folder.as_deref() else { return };
        let to = fresh(folder);
        self.file = Some(if std::fs::rename(path, &to).is_ok() { to } else { path.to_path_buf() });
    }
}

fn fresh(folder: &Path) -> PathBuf {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let name = |n: u32| folder.join(format!("unsaved-{now}-{}-{n}.comp", std::process::id()));
    (0..).map(name).find(|p| !p.exists()).expect("there is always another number")
}

/// The comps kept in `folder`, the latest first.
#[must_use]
pub fn kept(folder: &Path) -> Vec<Kept> {
    let mut out: Vec<Kept> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "comp"))
        .filter_map(|e| Some(Kept { path: e.path(), changed: e.metadata().ok()?.modified().ok()? }))
        .collect();
    out.sort_by_key(|k| std::cmp::Reverse(k.changed));
    out
}
