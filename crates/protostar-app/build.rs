// SPDX-License-Identifier: MIT OR Apache-2.0
//! Puts the lessons' pictures into the app, so Learn mode shows them
//! wherever it is installed.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    found.sort();
    found
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lessons");
    println!("cargo::rerun-if-changed={}", root.display());
    let mut out = String::from(
        "/// The lessons' pictures: lesson, file and bytes.\npub static PICTURES: &[(&str, &str, &[u8])] = &[\n",
    );
    for lesson in files(&root).into_iter().filter(|d| d.join("lesson.md").is_file()) {
        let id = lesson.file_name().unwrap_or_default().to_string_lossy().into_owned();
        for f in files(&lesson) {
            if !matches!(f.extension().and_then(|e| e.to_str()), Some("jpg" | "png")) {
                continue;
            }
            let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let path = f.to_string_lossy().replace('\\', "/");
            let _ = writeln!(out, "    ({id:?}, {name:?}, include_bytes!({path:?})),");
        }
    }
    out.push_str("];\n");
    let to = Path::new(&std::env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("pictures.rs");
    std::fs::write(to, out).expect("OUT_DIR can be written");
}
