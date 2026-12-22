// SPDX-License-Identifier: MIT OR Apache-2.0
//! Working in ACEScg (ADR 0053): the view is on the viewer's bar and kept
//! for this machine, colour spaces are picked from the config's, a Read says
//! which one it found, and a picture with no alpha is solid.

mod common;

use common::{app, click_card, node_id, settle, shoot, slash, steps, temp, until};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use protostar_app::layout::{Layout, Pane};
use protostar_app::{App, Options};
use protostar_io::exr::Window;
use protostar_io::write::{ExrOptions, LayerData, compression_named, write_exr};
use serde_json::json;

type Win = egui_kittest::Harness<'static, App>;

const ACES: &str = "ACES 2.0 - SDR 100 nits (Rec.709)";
const REC709: &str = "Linear Rec.709 (sRGB)";

/// A grey 320 × 180 EXR with no alpha, tagged linear Rec. 709.
fn grey(path: &std::path::Path) {
    let channels: Vec<String> = ["r", "g", "b"].map(String::from).to_vec();
    let px = vec![[0.5, 0.5, 0.5, 0.0]; 320 * 180];
    let layer = LayerData { name: "rgba", channels: &channels, px: &px, half: true };
    let opts = ExrOptions {
        compression: compression_named("zip").unwrap(),
        text: vec![("oiio:ColorSpace".into(), "lin_rec709".into())],
        fps: None,
    };
    write_exr(path, 320, 180, Window { x_min: 0, y_min: 0, x_max: 319, y_max: 179 }, &[layer], &opts).unwrap();
}

fn middle(h: &Win) -> [u8; 4] {
    let (w, height, px) = h.state().viewer.read_back(0).unwrap();
    px[(height / 2 * w + w / 2) as usize]
}

fn with_read(name: &str) -> Option<(Win, std::path::PathBuf)> {
    let dir = temp(name);
    grey(&dir.join("grey.exr"));
    let layout = dir.join("layout.json");
    let mut h = app(Options { layout: Some(layout.clone()), ..Options::default() }, [1600.0, 900.0])?;
    h.state_mut().send(json!({"cmd": "comp.set_settings", "format": {"width": 320, "height": 180, "aspect": 1.0}}));
    h.state_mut().send(json!({"cmd": "node.add", "type": "protostar.read@1", "name": "Grey",
        "params": {"path": slash(&dir.join("grey.exr"))}}));
    let id = node_id(&h, "Grey");
    h.state_mut().send(json!({"cmd": "viewer.set_slot", "slot": "1", "node": id}));
    settle(&mut h);
    h.state_mut().show_pane(Pane::Properties);
    click_card(&mut h, "Grey");
    steps(&mut h, 3);
    Some((h, layout))
}

#[test]
fn the_view_starts_un_tone_mapped_and_a_picked_one_is_kept() {
    let Some((mut h, layout)) = with_read("view") else { return };
    // 0.5 in linear light is 188 in sRGB, when nothing is tone mapped.
    let plain = middle(&h);
    assert!(plain[..3].iter().all(|v| v.abs_diff(188) <= 1), "{plain:?}");
    h.get_by_label("View transform").click();
    steps(&mut h, 3);
    shoot(&mut h, "view-menu");
    h.get_by_label(ACES).click();
    steps(&mut h, 3);
    assert!(middle(&h)[0] < 175, "ACES darkens it: {:?}", middle(&h));
    assert_eq!(Layout::load(&layout).view, ACES);
    drop(h);
    let Some(h) = app(Options { layout: Some(layout), ..Options::default() }, [1200.0, 800.0]) else { return };
    assert_eq!(h.state().viewer.view, ACES);
}

#[test]
fn a_reads_colour_space_is_picked_from_the_list() {
    let Some((mut h, _)) = with_read("spaces") else { return };
    let id = node_id(&h, "Grey");
    let set = |h: &Win| {
        let comp = h.state().session().comp();
        comp.node(id).unwrap().params.get("colour_space").and_then(|v| v.at(0.0)?.as_str().map(str::to_owned))
    };
    assert!(set(&h).unwrap_or_default().is_empty());
    shoot(&mut h, "space-auto");
    h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Colour space").click();
    steps(&mut h, 3);
    shoot(&mut h, "space-list");
    assert!(h.query_by_label(&format!("Auto: {REC709}")).is_some(), "it says what it found");
    for heading in ["Common", "Scene linear", "Video and display"] {
        // The shelf has a Common tab too: count what has the name.
        assert!(h.get_all_by_label(heading).next().is_some(), "{heading}");
    }
    h.get_by_label("ACES2065-1").click();
    steps(&mut h, 3);
    assert_eq!(set(&h).as_deref(), Some("ACES2065-1"));
    shoot(&mut h, "space-set");
}

/// Compare an existing OCIO display view against its native display cube.
/// No proprietary config or LUT is stored with this test.
#[test]
#[ignore = "set PROTOSTAR_REFERENCE_CONFIG, PROTOSTAR_REFERENCE_VIEW and PROTOSTAR_REFERENCE_CUBE"]
fn display_lut_matches_reference_view() {
    let value = |name| std::env::var(name).unwrap();
    let reference = protostar_color::Colour::load(&value("PROTOSTAR_REFERENCE_CONFIG")).unwrap();
    let view = reference.view("ACEScg", "sRGB - Display", &value("PROTOSTAR_REFERENCE_VIEW")).unwrap();
    let cube = value("PROTOSTAR_REFERENCE_CUBE");
    let native = protostar_color::Colour::load("builtin:aces-cg").unwrap();
    let lut = native.display_cube("ACEScg", "ACEScg", &cube, false).unwrap();
    let mut samples = vec![[0.42, 0.21, 0.11, 0.5], [-0.05, 0.003, 1.7, 0.0], [2.0, 0.12, 0.225, 1.0]];
    for i in 0..=256 {
        let v = i as f32 / 256.;
        samples.push([v, v, v, 1.]);
        samples.push([v, v * v, 1. - v, 0.3]);
    }
    let mut difference = 0.0_f32;
    for src in &samples {
        let (mut a, mut b) = (*src, *src);
        view.apply_rgba(&mut a);
        lut.apply_rgba(&mut b);
        assert_eq!(b[3], src[3]);
        for i in 0..3 {
            assert!(a[i].is_finite() && b[i].is_finite());
            difference = difference.max((a[i] - b[i]).abs());
        }
    }
    eprintln!("{} reference samples. Maximum RGB difference {difference}", samples.len());
    assert!(difference <= 1e-5);
    let (mut h, _) = with_read("lut-reference").expect("GPU needed for display comparison");
    h.state_mut().try_send(json!({"cmd":"comp.set_settings","colour":{"config":"builtin:aces-cg","working":"ACEScg","display_lut":{"path":cube}}})).unwrap();
    settle(&mut h);
    let got = middle(&h);
    let mut expected = [0.5, 0.5, 0.5, 1.0];
    view.apply_rgba(&mut expected);
    for i in 0..3 {
        assert!(got[i].abs_diff((expected[i] * 255.0).round() as u8) <= 2, "{got:?} {expected:?}");
    }
    eprintln!("GPU grey {got:?}, reference {expected:?}");
}

#[test]
fn comp_lut_input_interpolation_clear_and_undo() {
    let Some(mut h) = app(Options::default(), [1366.0, 768.0]) else { return };
    h.state_mut().show_pane(Pane::Properties);
    let example = temp("lut-settings").join("example.cube");
    std::fs::write(&example, format!("LUT_3D_SIZE 2\n{}", "0 0 0\n".repeat(8))).unwrap();
    h.state_mut().try_send(json!({"cmd":"comp.set_settings","colour":{"config":"builtin:aces-cg","working":"ACEScg","display_lut":{"path":slash(&example)}}})).unwrap();
    steps(&mut h, 3);
    h.get_by_role_and_label(Role::ComboBox, "LUT input").click();
    steps(&mut h, 3);
    h.get_by_label("ACEScct").click();
    steps(&mut h, 3);
    let lut = |h: &Win| h.state().session().comp().settings.colour.display_lut.clone();
    assert_eq!(lut(&h).unwrap().input, "ACEScct");
    h.get_by_role_and_label(Role::ComboBox, "LUT interpolation").click();
    steps(&mut h, 3);
    h.get_by_label("Tetrahedral").click();
    steps(&mut h, 3);
    let configured = lut(&h).unwrap();
    assert_eq!(configured.interpolation, protostar_graph::comp::LutInterpolation::Tetrahedral);
    shoot(&mut h, "comp-display-lut");
    h.get_by_role_and_label(Role::Button, "Clear").click();
    steps(&mut h, 3);
    assert!(lut(&h).is_none());
    h.state_mut().try_send(json!({"cmd":"undo"})).unwrap();
    assert_eq!(lut(&h).unwrap(), configured);
}

#[test]
fn display_lut_viewer_bypass_reload_and_undo() {
    let Some((mut h, layout)) = with_read("lut-viewer") else { return };
    let normal = middle(&h);
    let path = layout.with_file_name("display.cube");
    let cube = |rgb: &str| format!("LUT_3D_SIZE 2\n{}", format!("{rgb}\n").repeat(8));
    std::fs::write(&path, cube("1 0 0")).unwrap();
    h.state_mut().try_send(json!({"cmd":"comp.set_settings","colour":{"config":"builtin:aces-cg","working":"ACEScg","display_lut":{"path":slash(&path)}}})).unwrap();
    settle(&mut h);
    assert_eq!(&middle(&h)[..3], &[255, 0, 0]);
    let menu = |h: &mut Win, label: &str| {
        h.get_by_label("View transform").click();
        steps(h, 3);
        h.get_by_label(label).click();
        steps(h, 3);
    };
    menu(&mut h, "Bypass LUT");
    assert_eq!(middle(&h), normal);
    menu(&mut h, "Use display LUT");
    assert_eq!(&middle(&h)[..3], &[255, 0, 0]);
    std::fs::write(&path, cube("0 1 0")).unwrap();
    menu(&mut h, "Reload LUT");
    assert_eq!(&middle(&h)[..3], &[0, 255, 0]);
    std::fs::write(&path, format!("# revised\n{}", cube("0 0 1"))).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(800));
    steps(&mut h, 3);
    assert_eq!(&middle(&h)[..3], &[0, 0, 255]);
    std::fs::remove_file(&path).unwrap();
    menu(&mut h, "Reload LUT");
    h.get_by_label("View transform").click();
    steps(&mut h, 3);
    h.get_by_label_contains("File unavailable");
    h.get_by_label("Bypass LUT").click();
    steps(&mut h, 3);
    assert_eq!(middle(&h), normal);
    h.state_mut().try_send(json!({"cmd":"undo"})).unwrap();
    settle(&mut h);
    assert_eq!(middle(&h), normal);
    assert!(h.state().session().comp().settings.colour.display_lut.is_none());
}

#[test]
fn the_comp_names_its_config_and_working_space() {
    let Some(mut h) = app(Options::default(), [1600.0, 900.0]) else { return };
    h.state_mut().show_pane(Pane::Properties);
    steps(&mut h, 2);
    shoot(&mut h, "comp-colour");
    h.get_by_role_and_label(Role::ComboBox, "Working space").click();
    steps(&mut h, 2);
    h.get_by_label("Linear Rec.709 (sRGB)").click();
    steps(&mut h, 2);
    assert_eq!(h.state().session().comp().settings.colour.working, REC709);
    h.get_by_role_and_label(Role::ComboBox, "Colour config").click();
    steps(&mut h, 2);
    h.get_by_label("ACES 2.0 Studio").click();
    until(&mut h, "the studio config", |h| h.state().session().comp().settings.colour.config.contains("studio-config"));
}
