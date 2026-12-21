// SPDX-License-Identifier: MIT OR Apache-2.0
//! Writes shot 1's generated example media (ADR 0027) into the green-screen
//! recipe's `examples/`: `plate/sh_ex.####.exr` for frames 1001 to 1024
//! and `background/bg_ex.exr`, half float, ACEScg. The files are
//! git-ignored; run this before the recipe's CI:
//!
//! ```text
//! cargo run -p protostar-nodes --example example_plate --release
//! ```
//!
//! A folder given as the first argument is written instead.

use std::path::{Path, PathBuf};

use protostar_io::exr::Window;
use protostar_io::write::{ExrOptions, LayerData, compression_named, write_exr};
use protostar_nodes::plate::{self, HEIGHT, WIDTH};

fn write(path: &Path, px: &[[f32; 4]]) {
    let channels: Vec<String> = ["r", "g", "b", "a"].map(String::from).to_vec();
    let layer = LayerData { name: "rgba", channels: &channels, px, half: true };
    let opts = ExrOptions {
        compression: compression_named("zip").expect("zip"),
        text: vec![("oiio:ColorSpace".into(), "ACEScg".into())],
        fps: None,
    };
    let w = Window { x_min: 0, y_min: 0, x_max: WIDTH as i32 - 1, y_max: HEIGHT as i32 - 1 };
    write_exr(path, WIDTH as u32, HEIGHT as u32, w, &[layer], &opts)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
}

fn main() {
    let out = std::env::args().nth(1).map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../recipes/green-screen-key/examples"),
        PathBuf::from,
    );
    std::fs::create_dir_all(out.join("plate")).expect("plate folder");
    std::fs::create_dir_all(out.join("background")).expect("background folder");
    for f in plate::FIRST..=plate::LAST {
        write(&out.join(format!("plate/sh_ex.{f:04}.exr")), &plate::frame(f).plate);
    }
    write(&out.join("background/bg_ex.exr"), &plate::background());
    println!("Wrote {} plate frames and the background to {}", plate::LAST - plate::FIRST + 1, out.display());
}
