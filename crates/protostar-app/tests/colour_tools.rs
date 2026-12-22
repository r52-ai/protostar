// SPDX-License-Identifier: MIT OR Apache-2.0
//! Verify actual Viewer input picking and asynchronous scope displays.
mod common;
use common::{app, node_id, settle, shoot, steps, type_into};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use protostar_app::{App, Options, layout::Pane};
use protostar_graph::curve;
use serde_json::json;

type Win = egui_kittest::Harness<'static, App>;

fn editor(name: &str, colour: [f64; 4], size: [f32; 2]) -> Option<Win> {
    let mut h = app(Options { layout: Some(common::temp(name).join("layout.json")), ..Options::default() }, size)?;
    h.state_mut().use_layout("Flow");
    for request in [
        json!({"cmd":"comp.set_settings","format":{"width":320,"height":180,"aspect":1.0}}),
        json!({"cmd":"node.add","type":"protostar.constant@1","name":"Plate","params":{"colour":colour}}),
        json!({"cmd":"node.add","type":"protostar.hue-correct@1","name":"Correct","pos":[0,160],"inputs":{"in":{"node":"Plate"}}}),
        json!({"cmd":"viewer.set_slot","slot":"1","node":"Correct"}),
    ] {
        h.state_mut().try_send(request).unwrap();
    }
    let id = node_id(&h, "Correct");
    h.state_mut().selection = vec![id];
    h.state_mut().show_pane(Pane::Properties);
    settle(&mut h);
    steps(&mut h, 3);
    Some(h)
}

fn click(h: &mut Win, name: &str) {
    h.get_by_label(name).click();
    steps(h, 3);
}

fn status(h: &mut Win, text: &str) {
    let start = std::time::Instant::now();
    while h.query_by_label_contains(text).is_none() {
        if start.elapsed().as_secs() > 8 {
            shoot(h, "scope-timeout");
            panic!("scope missing {text}");
        }
        std::thread::sleep(std::time::Duration::from_millis(8));
        h.step();
    }
    steps(h, 3);
}

fn pick(h: &mut Win) {
    click(h, "Sample hue");
    settle(h);
    assert_eq!(h.state().viewer.peek.as_ref().unwrap().part, "in");
    let pos = h.state().viewer.image_rect.unwrap().center();
    h.event(egui::Event::PointerMoved(pos));
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        steps(h, 3);
    }
    settle(h);
    assert!(h.state().viewer.peek.is_none());
}

#[test]
fn choose_green_then_reduce_it_and_undo() {
    let Some(mut h) = editor("hue", [0.1, 0.7, 0.1, 0.8], [1920., 1200.]) else { return };
    let id = node_id(&h, "Correct");
    let slots = h.state().session().comp().viewer.slots.clone();
    h.get_by_label("Hue curve");
    pick(&mut h);
    assert_eq!(slots, h.state().session().comp().viewer.slots);
    let points = |h: &Win| {
        curve::points(&h.state().session().comp().node(id).unwrap().params["saturation"].at(1001.).unwrap()).unwrap()
    };
    let pts = points(&h);
    assert_eq!(pts.len(), 6, "a pick alone must not edit the curve");
    type_into(&mut h, "Hue Scale", "0");
    settle(&mut h);
    let corrected = points(&h);
    assert!(corrected.contains(&[120., 0.]));
    assert!(corrected.contains(&[90., 1.]) && corrected.contains(&[150., 1.]));
    let q = h.state_mut().try_send(json!({"cmd":"frame.sample","node":id,"frame":1001,"points":[[120,100]]})).unwrap();
    let sample = &q["layers"]["rgba"]["points"][0]["value"];
    assert_eq!(sample[0], sample[1]);
    assert_eq!(sample[1], sample[2]);
    assert!((sample[3].as_f64().unwrap() - 0.8).abs() < 0.001);
    shoot(&mut h, "hue-picked");
    h.state_mut().try_send(json!({"cmd":"undo"})).unwrap();
    settle(&mut h);
    assert_eq!(points(&h), pts);
    click(&mut h, "Hue shift");
    type_into(&mut h, "Hue Shift °", "25");
    click(&mut h, "Luminance");
    type_into(&mut h, "Hue Stops", "0.5");
    type_into(&mut h, "Hue Stops", "6");
    let n = h.state().session().comp().node(id).unwrap();
    let first = |p: &str| curve::points(&n.params[p].at(1001.).unwrap()).unwrap()[0][1];
    assert_eq!(first("luminance"), 0.5);
    assert_eq!(first("hue"), 25.);
}

#[test]
fn picking_a_graded_hue_is_non_destructive_until_dragged() {
    let Some(mut h) = editor("hue-existing", [0.2, 0.8, 0.5, 1.], [1750., 1120.]) else { return };
    h.state_mut()
        .try_send(
            json!({"cmd":"param.set","node":"Correct","param":"saturation","value":[[0,1],[120,0.5],[180,1],[300,1]]}),
        )
        .unwrap();
    settle(&mut h);
    let before = h.state().session().comp().document();
    let count = h.state().session().log().0.len();
    pick(&mut h);
    assert_eq!(h.state().session().comp().document(), before);
    let r = h.get_by_label("Hue curve").rect();
    let p = egui::pos2(r.left() + 31. + (r.width() - 44.) * 150. / 360., r.bottom() - 26. - (r.height() - 38.) * 0.375);
    common::drag(&mut h, p, p - egui::vec2(0., 23.));
    settle(&mut h);
    assert_eq!(h.state().session().log().0.len(), count + 1);
    assert_ne!(h.state().session().comp().document(), before);
    h.state_mut().try_send(json!({"cmd":"undo"})).unwrap();
    assert_eq!(h.state().session().comp().document(), before);
}

#[test]
fn neutral_pick_never_guesses_red() {
    let Some(mut h) = editor("hue-grey", [0.4, 0.4, 0.4, 1.], [1600., 1000.]) else { return };
    let before = h.state().session().comp().document();
    pick(&mut h);
    h.get_by_label_contains("Almost grey");
    assert_eq!(h.state().session().comp().document(), before);
}

#[test]
fn scopes_follow_the_lut_and_can_be_closed_without_edits() {
    let Some(mut h) = editor("scope-test", [0.5, 0.5, 0.5, 1.], [1800., 1100.]) else { return };
    let cube = common::temp("scope-cube").join("red.cube");
    std::fs::write(&cube, format!("LUT_3D_SIZE 2\n{}", "1 0 0\n".repeat(8))).unwrap();
    h.state_mut().try_send(json!({"cmd":"comp.set_settings","colour":{"config":"builtin:aces-cg","working":"ACEScg","display_lut":{"path":common::slash(&cube)}}})).unwrap();
    settle(&mut h);
    let before = h.state().session().comp().document();
    click(&mut h, "Scopes");
    status(&mut h, "Above 1   0.0%");
    click(&mut h, "HDR");
    shoot(&mut h, "working-scopes");
    h.get_all_by_label("Display").max_by(|a, b| a.rect().left().total_cmp(&b.rect().left())).unwrap().click();
    steps(&mut h, 3);
    status(&mut h, "At 1   100.0%");
    h.get_by_label_contains("At 0   100.0%");
    for name in ["Waveform", "RGB parade", "Histogram", "Vectorscope", "All scopes"] {
        h.get_by_role_and_label(Role::ComboBox, "Scope layout").click();
        steps(&mut h, 3);
        click(&mut h, name);
    }
    shoot(&mut h, "display-scopes");
    click(&mut h, "View transform");
    click(&mut h, "Bypass LUT");
    settle(&mut h);
    status(&mut h, "At 1   0.0%");
    click(&mut h, "Scopes");
    assert!(h.query_by_label("Scope layout").is_none());
    assert_eq!(h.state().session().comp().document(), before);
}

#[test]
fn working_samples_include_hdr_and_negative_values() {
    let Some(mut h) = editor("scope-hdr", [-0.25, 0.5, 2., 0.75], [1440., 960.]) else { return };
    click(&mut h, "Scopes");
    status(&mut h, "Above 1   100.0%");
    h.get_by_label_contains("Below 0   100.0%");
    h.state_mut()
        .try_send(json!({"cmd":"param.set","node":"Plate","param":"colour","value":[0.5,0.5,0.5,1.]}))
        .unwrap();
    settle(&mut h);
    status(&mut h, "Above 1   0.0%");
    h.get_by_label_contains("Below 0   0.0%");
}

#[test]
#[ignore = "Set PROTOSTAR_COLOUR_REVIEW to a private shot with HueCorrect in slot 1"]
fn colour_review_on_a_shot() {
    let comp = std::path::PathBuf::from(std::env::var_os("PROTOSTAR_COLOUR_REVIEW").unwrap());
    let mut h = app(Options { comp: Some(comp), journal: false, ..Options::default() }, [1920., 1200.]).expect("GPU");
    h.state_mut().use_layout("Flow");
    let id = h.state().session().comp().viewer.slots["1"];
    h.state_mut().selection = vec![id];
    h.state_mut().show_pane(Pane::Properties);
    h.state_mut().graph.frame(Vec::new());
    let f = h.state().session().comp().settings.frames;
    h.state_mut().frame = f.first.midpoint(f.last) as f64;
    settle(&mut h);
    steps(&mut h, 5);
    h.get_by_label("Hue curve");
    click(&mut h, "Scopes");
    settle(&mut h);
    status(&mut h, "Above 1");
    steps(&mut h, 12);
    shoot(&mut h, "uat-working");
    h.get_all_by_label("Display").max_by(|a, b| a.rect().left().total_cmp(&b.rect().left())).unwrap().click();
    steps(&mut h, 3);
    status(&mut h, "At 1");
    shoot(&mut h, "uat-display");
    assert!(h.state().viewer.error.is_none());
}
