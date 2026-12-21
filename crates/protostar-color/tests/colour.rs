// SPDX-License-Identifier: MIT OR Apache-2.0
//! protostar-color against PyOpenColorIO (ADR 0014's check, kept as a
//! test), and the choices Read and the viewer rely on.

use protostar_color::{BUILTIN_ACES_CG, Colour, SpaceSource};
use serde_json::Value;

fn aces() -> Colour {
    Colour::load("builtin:aces-cg").expect("the built-in ACES CG config loads")
}

fn text(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
}

/// The reference from `tools/ocio_reference.py`: inputs, then one output
/// block per case.
fn reference() -> (Value, Vec<f32>, usize) {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/");
    let meta: Value =
        serde_json::from_str(&std::fs::read_to_string(format!("{dir}ocio_reference.json")).unwrap()).unwrap();
    let raw = std::fs::read(format!("{dir}ocio_reference.bin")).unwrap();
    let word = |i: usize| u32::from_le_bytes(raw[i * 4..i * 4 + 4].try_into().unwrap());
    let (pixels, cases) = (word(0) as usize, word(1) as usize);
    assert_eq!(cases, meta["cases"].as_array().unwrap().len());
    let floats: Vec<f32> = raw[8..].as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
    assert_eq!(floats.len(), (cases + 1) * pixels * 4);
    (meta, floats, pixels)
}

#[test]
fn matches_pyopencolorio() {
    let (meta, floats, pixels) = reference();
    assert_eq!(meta["config"], BUILTIN_ACES_CG);
    let colour = aces();
    let block = pixels * 4;
    let inputs = &floats[..block];
    let mut worst = Vec::new();
    for (i, case) in meta["cases"].as_array().unwrap().iter().enumerate() {
        let args: Vec<&str> = case
            .as_object()
            .unwrap()
            .values()
            .next()
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        let transform = match (case.get("view"), &args[..]) {
            (Some(_), [from, display, view]) => colour.view(from, display, view),
            (None, [from, to]) => colour.convert(from, to),
            _ => panic!("bad case {case}"),
        }
        .unwrap();
        let mut ours = inputs.to_vec();
        transform.apply_rgba_slice(&mut ours);
        let theirs = &floats[(i + 1) * block..(i + 2) * block];
        let mut max = 0f32;
        for (o, t) in ours.iter().zip(theirs) {
            if t.is_finite() {
                max = max.max((o - t).abs() / t.abs().max(1.0));
            } else {
                assert_eq!(o.is_nan(), t.is_nan(), "{case}: {o} where OCIO gives {t}");
            }
        }
        worst.push(format!("{case}: {max:.1e}"));
        assert!(max <= 1e-6, "{case}: differs from PyOpenColorIO by {max:.2e} (relative)");
    }
    eprintln!("{}", worst.join("\n"));
}

#[test]
fn karma_tags_choose_the_input_space() {
    let colour = aces();
    let karma = colour.input_space("beauty.1200.exr", &text(&[("oiio:ColorSpace", "lin_rec709")]));
    assert_eq!(karma.space, "Linear Rec.709 (sRGB)");
    assert!(matches!(karma.source, SpaceSource::Tag { ref attribute, .. } if attribute == "oiio:ColorSpace"));
    let mountain = colour.input_space("mountain.1257.exr", &text(&[("oiio:ColorSpace", "lin_ap1")]));
    assert_eq!(mountain.space, "ACEScg");
    // OpenEXR's interop ID wins over OpenImageIO's tag.
    let both =
        colour.input_space("x.exr", &text(&[("oiio:ColorSpace", "lin_rec709"), ("colorInteropID", "lin_ap0_scene")]));
    assert_eq!(both.space, "ACES2065-1");
}

#[test]
fn file_rules_cover_untagged_files() {
    let colour = aces();
    let unknown = text(&[("oiio:ColorSpace", "no such space"), ("source_colorspace", "")]);
    let exr = colour.input_space("plate.1001.exr", &unknown);
    assert_eq!(exr.space, "ACES2065-1");
    assert_eq!(exr.source, SpaceSource::FileRule("EXR".into()));
    let png = colour.input_space("frame.png", &[]);
    assert_eq!(png.space, "sRGB - Display");
    assert_eq!(png.source, SpaceSource::FileRule("Default".into()));
}

#[test]
fn names_aliases_and_roles() {
    let colour = aces();
    assert_eq!(colour.resolve("lin_srgb"), Some("Linear Rec.709 (sRGB)"));
    assert_eq!(colour.resolve("scene_linear"), Some("ACEScg"));
    assert_eq!(colour.role("compositing_log"), Some("ACEScct"));
    assert_eq!(colour.resolve("not a space"), None);
    assert!(colour.spaces().iter().any(|s| s.name == "Raw" && s.is_data));
    assert_eq!(colour.default_display(), "sRGB - Display");
    assert_eq!(colour.default_view("sRGB - Display"), "Un-tone-mapped");
    assert!(colour.views("sRGB - Display").contains(&"ACES 2.0 - SDR 100 nits (Rec.709)".to_owned()));
    assert!(colour.displays().contains(&"Rec.1886 Rec.709 - Display".to_owned()));
    assert!(colour.views("sRGB - Display").contains(&"Un-tone-mapped".to_owned()));
    let err = colour.convert("ACEScg", "nowhere").unwrap_err();
    assert!(err.0.contains("nowhere"), "{err}");
    assert!(colour.view("ACEScg", "sRGB - Display", "no view").is_err());
    assert!(Colour::load("builtin:no-such-config").is_err());
}

#[test]
fn transforms_are_shared_and_identity_is_a_no_op() {
    let colour = aces();
    let a = colour.convert("lin_ap1", "ACEScg").unwrap();
    assert!(a.is_no_op());
    let b = colour.convert("ACEScg", "ACEScg").unwrap();
    assert!(std::sync::Arc::ptr_eq(&a, &b), "aliases share one cached transform");
    assert!(!colour.convert("lin_rec709", "ACEScg").unwrap().is_no_op());
}

#[test]
fn inverse_view_round_trips() {
    let colour = aces();
    let (display, view) = ("sRGB - Display", "ACES 2.0 - SDR 100 nits (Rec.709)");
    let forward = colour.view("ACEScg", display, view).unwrap();
    let back = colour.inverse_view("ACEScg", display, view).unwrap();
    for grey in [0.01f32, 0.18, 1.0] {
        let mut px = [grey, grey, grey, 1.0];
        forward.apply_rgba(&mut px);
        back.apply_rgba(&mut px);
        assert!((px[0] - grey).abs() <= 1e-3 * grey.max(0.1), "{grey} came back as {}", px[0]);
    }
}

#[test]
fn views_come_as_wgsl_with_their_resources() {
    let colour = aces();
    let view = colour.view("ACEScg", "sRGB - Display", "ACES 2.0 - SDR 100 nits (Rec.709)").unwrap();
    let wgsl = view.wgsl("protostar_view", 2).unwrap();
    assert!(wgsl.text.contains("fn protostar_view("), "{}", wgsl.text);
    assert_eq!(wgsl.group, 2);
    assert!(!wgsl.luts.is_empty(), "the ACES 2.0 view uses LUTs");
    for lut in &wgsl.luts {
        assert!(lut.binding >= 1);
        let texel = if lut.rgba { 16 } else { 4 };
        assert_eq!(lut.bytes.len(), (lut.size[0] * lut.size[1] * lut.size[2]) as usize * texel);
    }
    // Two transforms in one module don't clash.
    let read = colour.convert("lin_rec709", "ACEScg").unwrap().wgsl("protostar_read", 3).unwrap();
    assert!(read.text.contains("fn protostar_read("));
    assert!(read.luts.is_empty());
}

#[test]
fn colour_is_shared_between_threads() {
    fn shared<T: Send + Sync>() {}
    shared::<Colour>();
    shared::<protostar_color::Transform>();
}

/// What ColourSpace stores a log image at relies on: the encodings the
/// built-in config gives, by name or alias.
#[test]
fn encodings_name_log_spaces() {
    let c = aces();
    assert_eq!(c.encoding("ACEScct"), "log");
    assert_eq!(c.encoding("ACEScg"), "scene-linear");
    assert_eq!(c.encoding("lin_rec709"), "scene-linear");
    assert_eq!(c.encoding("no such space"), "");
}
