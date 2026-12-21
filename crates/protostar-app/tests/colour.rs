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
