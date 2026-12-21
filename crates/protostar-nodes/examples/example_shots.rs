// SPDX-License-Identifier: MIT OR Apache-2.0
//! Writes shots 2 and 3's generated example media (ADR 0050) into their
//! recipes' `examples/`: the car's render (`cg/car_ex.####.exr`, frames 1
//! to 10) and the road (`plate/road_ex.####.exr`, 1001 to 1010) for
//! CG over plate, and the night street (`plate/night_ex.####.exr`) for the
//! finishing look. The files are git-ignored; run this before the recipes'
//! tests:
//!
//! ```text
//! cargo run -p protostar-nodes --example example_shots --release
//! ```
//!
//! A folder given as the first argument is written instead.

use std::path::{Path, PathBuf};

use protostar_io::exr::Window;
use protostar_io::write::{ExrOptions, LayerData, compression_named, write_exr};
use protostar_nodes::cg::{self, CAR_FRAMES, CRYPTO, PLATE_FRAMES};
use protostar_nodes::plate::{HEIGHT, WIDTH};

type Pass<'a> = (&'a str, &'a str, &'a [[f32; 4]], bool);

fn write(path: &Path, passes: &[Pass<'_>], text: Vec<(String, String)>) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("folder");
    let channels: Vec<Vec<String>> = passes.iter().map(|p| p.1.chars().map(String::from).collect()).collect();
    let layers: Vec<LayerData<'_>> = passes
        .iter()
        .zip(&channels)
        .map(|(&(name, _, px, half), channels)| LayerData { name, channels, px, half })
        .collect();
    let mut opts = ExrOptions { compression: compression_named("zip").expect("zip"), text, fps: None };
    opts.text.push(("oiio:ColorSpace".into(), "ACEScg".into()));
    let w = Window { x_min: 0, y_min: 0, x_max: WIDTH as i32 - 1, y_max: HEIGHT as i32 - 1 };
    write_exr(path, WIDTH as u32, HEIGHT as u32, w, &layers, &opts)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
}

fn main() {
    let out = std::env::args()
        .nth(1)
        .map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../recipes"), PathBuf::from);
    let (cg_folder, look_folder) = (out.join("cg-over-plate/examples"), out.join("finishing-look/examples"));
    let levels = [0, 1].map(|l| format!("{CRYPTO}{l:02}"));
    for f in CAR_FRAMES[0]..=CAR_FRAMES[1] {
        let c = cg::car(f);
        let passes = [
            ("rgba", "rgba", &c.rgba[..], true),
            ("light_key", "rgb", &c.key, true),
            ("light_fill", "rgb", &c.fill, true),
            ("light_rim", "rgb", &c.rim, true),
            ("depth", "z", &c.depth, false),
            ("shadow", "r", &c.shadow, true),
            (&levels[0], "rgba", &c.crypto[0], false),
            (&levels[1], "rgba", &c.crypto[1], false),
        ];
        write(&cg_folder.join(format!("cg/car_ex.{f:04}.exr")), &passes, cg::crypto_header());
    }
    for f in PLATE_FRAMES[0]..=PLATE_FRAMES[1] {
        let one = |folder: &Path, name: &str, px: &[[f32; 4]]| {
            write(&folder.join(format!("plate/{name}.{f:04}.exr")), &[("rgba", "rgba", px, true)], Vec::new());
        };
        one(&cg_folder, "road_ex", &cg::road(f));
        one(&look_folder, "night_ex", &cg::night(f));
    }
    println!("Wrote the example shots to {}", out.display());
}
