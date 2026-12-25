// SPDX-License-Identifier: MIT OR Apache-2.0
//! Native pointer gestures on the visible composite and on the title alone.
mod common;

use common::{app, drag, node_id, settle, shoot, slash, steps};
use egui::{Modifiers, vec2};
use egui_kittest::Harness;
use protostar_app::{App, Options};
use protostar_engine::{Engine, Proxy, Rect, Request};
use protostar_graph::Id;
use serde_json::{Value as Json, json};

type Win = Harness<'static, App>;

fn send(h: &mut Win, r: Json) {
    h.state_mut().send(r.clone()).unwrap_or_else(|| panic!("{r} was refused"));
}

fn value(h: &Win, id: Id, name: &str) -> Vec<f64> {
    let a = h.state();
    a.session().comp().node(id).unwrap().params[name].at(a.frame).unwrap().numbers().unwrap()
}

fn close(actual: &[f64], expected: &[f64]) {
    assert_eq!(actual.len(), expected.len());
    assert!(actual.iter().zip(expected).all(|(a, b)| (a - b).abs() < 0.1), "{actual:?} vs {expected:?}");
}

// Locate the corners independently from the rendered data window.
fn window(h: &Win, id: Id) -> Rect {
    let mut engine = Engine::new();
    engine.register("protostar.text@1", std::sync::Arc::new(protostar_nodes::text::Text));
    let session = h.state().session();
    let comp = session.comp();
    let colour = protostar_color::Colour::load(&comp.settings.colour.config).unwrap();
    engine
        .info(&Request {
            comp,
            registry: session.registry(),
            colour: &colour,
            frame: h.state().frame,
            node: id,
            output: "out",
            region: None,
            layers: None,
            stop: None,
            proxy: Proxy::Full,
        })
        .unwrap()
        .data_window
}

/// The sign exercise with its match move already wired. Slot two stays on Text.
fn sign(h: &mut Win) -> (Id, Id) {
    h.state_mut().open_example("track-a-sign");
    let (title, plate, mask) = (node_id(h, "Title"), node_id(h, "Follow"), node_id(h, "Mask"));
    send(h, json!({"cmd":"node.remove","nodes":[mask]}));
    // Keep the generated sign in a group so the exercise opens on just
    // the two branches a compositor needs to see.
    let graph = &h.state().session().comp().graph;
    let notes: Vec<_> = graph.backdrops.keys().copied().collect();
    let build: Vec<_> = graph.nodes.keys().copied().filter(|&n| n != title && n != plate).collect();
    for note in notes {
        send(h, json!({"cmd":"backdrop.remove","backdrop":note}));
    }
    send(h, json!({"cmd":"group.create","name":"MovingSign","nodes":build}));
    let sign = node_id(h, "MovingSign");
    for (node, x, y) in [(sign, 300., 0.), (plate, 300., 174.), (title, 0., 174.)] {
        let [a, b] = h.state().session().comp().node(node).unwrap().pos;
        send(h, json!({"cmd":"node.move","nodes":[node],"delta":[x-a,y-b]}));
    }
    send(
        h,
        json!({"cmd":"node.add","type":"protostar.transform@1","name":"MatchMove","pos":[0,348],
                   "inputs":{"in":{"node":title,"port":"out"}}}),
    );
    let motion = node_id(h, "MatchMove");
    for (frame, xy) in [(1001, [0, 0]), (1021, [160, -80]), (1041, [320, 0])] {
        send(h, json!({"cmd":"key.set","node":motion,"param":"translate","frame":frame,"value":xy}));
    }
    send(h, json!({"cmd":"backdrop.add","label":"Place Title","rect":[-35,124,242,355],"colour":"#715035"}));
    send(h, json!({"cmd":"backdrop.add","label":"Plate","rect":[265,-50,242,355],"colour":"#35536b"}));
    send(
        h,
        json!({"cmd":"node.add","type":"protostar.merge@1","name":"Composite","pos":[300,348],
                   "inputs":{"a":{"node":motion,"port":"out"},"b":{"node":plate,"port":"out"}}}),
    );
    let merge = node_id(h, "Composite");
    send(h, json!({"cmd":"viewer.set_slot","slot":"1","node":merge}));
    h.state_mut().selection = vec![title];
    h.state_mut().toasts.clear();
    h.key_press_modifiers(Modifiers::SHIFT, egui::Key::F);
    steps(h, 3);
    settle(h);
    assert!(h.state().viewer.error.is_none(), "{:?}", h.state().viewer.error);
    (title, motion)
}

#[test]
fn move_and_resize_while_viewing_a_match_move() {
    let Some(mut h) = app(Options::default(), [1800., 1100.]) else { return };
    let (id, motion) = sign(&mut h);
    if let Some(dir) = std::env::var_os("PROTOSTAR_APP_SHOTS") {
        let path = std::path::Path::new(&dir).join("Text-Placement.comp");
        send(&mut h, json!({"cmd":"session.save_as","path":slash(&path)}));
        settle(&mut h);
    }
    shoot(&mut h, "text-placement");
    let history = h.state().session().log().0.len();
    let view = h.state().viewer.view_at.unwrap();
    drag(&mut h, view.to_screen([480., 348.]), view.to_screen([550., 394.]));
    close(&value(&h, id, "position"), &[-90., 34.]);
    close(&value(&h, id, "size"), &[78.]);
    assert_eq!(h.state().session().log().0.len(), history + 1);
    send(&mut h, json!({"cmd":"undo"}));
    close(&value(&h, id, "position"), &[-160., -12.]);

    h.state_mut().frame = 1021.;
    h.state_mut().viewer.proxy = Proxy::Half;
    h.state_mut().viewer.zoom = Some(view.vp.zoom * 1.2);
    settle(&mut h);
    let view = h.state().viewer.view_at.unwrap();
    let r = window(&h, id);
    let corner = view.to_screen([f64::from(r.x1) + 160., f64::from(r.y1) - 80.]) + vec2(5., 5.);
    let next = view.to_screen([
        f64::from(r.x1) + 160. + f64::from(r.width()) * 0.2,
        f64::from(r.y1) - 80. + f64::from(r.height()) * 0.2,
    ]) + vec2(5., 5.);
    drag(&mut h, corner, next);
    settle(&mut h);
    close(&value(&h, id, "size"), &[93.6]);
    let larger = window(&h, id);
    assert!((larger.x0 - r.x0).abs() <= 1 && (larger.y0 - r.y0).abs() <= 1, "{r:?} vs {larger:?}");
    close(&value(&h, motion, "translate"), &[160., -80.]);
    shoot(&mut h, "text-resized");
    send(&mut h, json!({"cmd":"undo"}));
    close(&value(&h, id, "position"), &[-160., -12.]);
    close(&value(&h, id, "size"), &[78.]);
    send(&mut h, json!({"cmd":"redo"}));
    close(&value(&h, id, "size"), &[93.6]);
}

#[test]
fn moving_a_multiline_title_edits_the_current_key_and_preserves_expressions() {
    let Some(mut h) = app(Options::default(), [1650., 1020.]) else { return };
    h.state_mut().open_example("track-a-sign");
    let id = node_id(&h, "Title");
    h.state_mut().selection = vec![id];
    h.state_mut().viewer.shown = 2;
    for (name, value) in [
        ("text", json!("A line\nA second line")),
        ("align", json!("left")),
        ("layout", json!("lower")),
        ("guides", json!(true)),
        ("position", json!([0, 0])),
    ] {
        send(&mut h, json!({"cmd":"param.set","node":id,"param":name,"value":value}));
    }
    send(&mut h, json!({"cmd":"param.set_expr","node":id,"param":"size","expr":"54 + 6"}));
    for frame in [1001, 1041] {
        send(&mut h, json!({"cmd":"key.set","node":id,"param":"position","frame":frame,"value":[0,0]}));
    }
    h.state_mut().frame = 1021.;
    settle(&mut h);
    let r = window(&h, id);
    let v = h.state().viewer.view_at.unwrap();
    let x = f64::from(r.x0 + r.x1) * 0.5;
    let y = f64::from(r.y0 + r.y1) * 0.5;
    shoot(&mut h, "text-lower");
    drag(&mut h, v.to_screen([x, y]), v.to_screen([x + 48., y - 24.]));
    close(&value(&h, id, "position"), &[48., -24.]);
    let n = h.state().session().comp().node(id).unwrap();
    assert!(n.params["size"].has_expr());
    let keys = n.params["position"].keys();
    assert_eq!(keys.iter().map(|k| k.frame).collect::<Vec<_>>(), vec![1001., 1021., 1041.]);
    for frame in [1001., 1041.] {
        close(&n.params["position"].at(frame).unwrap().numbers().unwrap(), &[0., 0.]);
    }
    send(&mut h, json!({"cmd":"undo"}));
    assert_eq!(h.state().session().comp().node(id).unwrap().params["position"].keys().len(), 2);
    // The unrelated plate in slot 1 should pan, not edit the selected title.
    h.state_mut().viewer.shown = 1;
    settle(&mut h);
    drag(&mut h, v.to_screen([x, y]), v.to_screen([x + 38., y + 15.]));
    close(&value(&h, id, "position"), &[0., 0.]);
    assert!(h.state().viewer.centre.is_some());
}

#[test]
fn shift_constrains_screen_motion_through_a_rotated_scaled_insert() {
    let Some(mut h) = app(Options::default(), [1720., 1040.]) else { return };
    let (id, motion) = sign(&mut h);
    send(&mut h, json!({"cmd":"param.set","node":motion,"param":"rotate","value":90}));
    send(&mut h, json!({"cmd":"param.set","node":motion,"param":"scale","value":[0.5,0.5]}));
    settle(&mut h);
    let v = h.state().viewer.view_at.unwrap();
    // From (480,348) to (634,440) after scaling and turning about (640,360).
    let from = v.to_screen([634., 440.]);
    let to = v.to_screen([676., 454.]);
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    h.event(egui::Event::ModifiersChanged(Modifiers::SHIFT));
    h.hover_at(to);
    h.step();
    h.drop_at(to);
    h.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    steps(&mut h, 2);
    close(&value(&h, id, "position"), &[-160., 72.]);
    send(&mut h, json!({"cmd":"undo"}));
    close(&value(&h, id, "position"), &[-160., -12.]);
    send(&mut h, json!({"cmd":"node.set_disabled","nodes":[id],"disabled":true}));
    settle(&mut h);
    drag(&mut h, from, to);
    close(&value(&h, id, "position"), &[-160., -12.]);
    assert!(h.state().viewer.centre.is_some());
}
