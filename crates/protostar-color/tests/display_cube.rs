// SPDX-License-Identifier: MIT OR Apache-2.0
//! The same display LUT supplies CPU pixels and a GPU view pass.

use protostar_color::Colour;
use std::path::Path;
use std::sync::Arc;

const CUBE: &str = "LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";

fn fixture(name: &str, text: &str) -> (Colour, String) {
    let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}.cube"));
    std::fs::write(&file, text).unwrap();
    (Colour::load("builtin:aces-cg").unwrap(), file.to_string_lossy().into_owned())
}

#[test]
fn display_cube_converts_input_once_and_preserves_alpha() {
    let (c, path) = fixture("identity", CUBE);
    for tetra in [false, true] {
        let t = c.display_cube("ACEScg", "ACEScg", &path, tetra).unwrap();
        for mut px in [[0.13, 0.72, 0.45, 0.37], [0.0; 4], [1.; 4]] {
            let before = px;
            t.apply_rgba(&mut px);
            for i in 0..4 {
                assert!((px[i] - before[i]).abs() < 1e-5, "{px:?}");
            }
        }
        let mut probe = [0.2, 0.27, 0.4, 0.5];
        let mut expected = probe;
        c.convert("ACEScg", "lin_rec709").unwrap().apply_rgba(&mut expected);
        c.display_cube("ACEScg", "Linear Rec.709 (sRGB)", &path, tetra).unwrap().apply_rgba(&mut probe);
        for i in 0..4 {
            assert!((probe[i] - expected[i]).abs() < 1e-5, "{probe:?} {expected:?}");
        }
    }
}

#[test]
fn display_cube_interpolation_is_real_and_gpu_ready() {
    // Red is high only at the white corner. The centre is 1/8 with
    // trilinear interpolation and 1/2 along the tetrahedron diagonal.
    let (c, path) = fixture("diagonal", "LUT_3D_SIZE 2\n0 0 0\n0 0 0\n0 0 0\n0 0 0\n0 0 0\n0 0 0\n0 0 0\n1 0 0\n");
    for (tetra, want) in [(false, 0.125), (true, 0.5)] {
        let t = c.display_cube("ACEScg", "ACEScg", &path, tetra).unwrap();
        let mut p = [0.5, 0.5, 0.5, 0.75];
        t.apply_rgba(&mut p);
        assert!((p[0] - want).abs() < 1e-5, "{p:?}");
        assert_eq!(&p[1..], &[0., 0., 0.75]);
        assert!(!t.wgsl("ocio_view", 1).unwrap().luts.is_empty());
    }
}

#[test]
fn display_cube_refresh_and_invalid_files_never_reuse_old_results() {
    let (c, path) = fixture("reload", "LUT_1D_SIZE 2\n1 0 0\n1 0 0\n");
    let get = || c.display_cube("ACEScg", "ACEScg", &path, false);
    let red = get().unwrap();
    std::fs::write(&path, "LUT_1D_SIZE 2\n0 1 0\n0 1 0\n").unwrap();
    assert!(Arc::ptr_eq(&get().unwrap(), &red), "one job keeps one snapshot");
    c.forget_cube();
    let mut px = [-0.1, 2.0, 0.5, 0.1];
    get().unwrap().apply_rgba(&mut px);
    assert_eq!(px, [0., 1., 0., 0.1]);
    assert!(c.display_cube("ACEScg", "ACEScg", &path, true).is_err());
    assert!(c.display_cube("ACEScg", "unknown space", &path, false).is_err());
    for text in ["LUT_3D_SIZE 2\n1 1 1\n", "LUT_1D_SIZE 2\nNaN 0 0\n1 1 1\n", ""] {
        std::fs::write(&path, text).unwrap();
        c.forget_cube();
        assert!(get().is_err(), "{text}");
    }
    std::fs::remove_file(&path).unwrap();
    assert!(get().unwrap_err().to_string().contains("reload.cube"));
}
