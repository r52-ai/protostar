// SPDX-License-Identifier: MIT OR Apache-2.0
use super::*;
use crate::testing::Bench;
use protostar_engine::Proxy;
use protostar_graph::{Id, IdKind, Key, ParamValue, Plain, paint::Pose};

fn base() -> (Bench, Id, Id) {
    let mut b = Bench::new();
    b.comp.settings.format.width = 576;
    b.comp.settings.format.height = 128;
    let plate = b.add("protostar.ramp@1", None);
    b.set(plate, "end", Plain::floats([576., 0.])).unwrap();
    let id = b.add("protostar.clone-paint@1", Some(plate));
    (b, plate, id)
}
fn stroke() -> Stroke {
    Stroke {
        name: "Repair".into(),
        enabled: true,
        frame: 1001,
        range: None,
        source: [44.5, 60.5],
        clean: false,
        hold: None,
        radius: 12.,
        opacity: 1.,
        softness: 0.,
        points: vec![[400.5, 60.5, 1.]],
    }
}
fn set(b: &mut Bench, id: Id, data: Paint) {
    b.set(id, "paint", serde_json::from_value(serde_json::to_value(data).unwrap()).unwrap()).unwrap();
}
fn read(b: &Bench, id: Id, f: i64, x: i32, y: i32, proxy: Proxy) -> [f32; 4] {
    let r = Rect::new(x, y, x + 1, y + 1);
    let mut req = b.request(id, f as f64, Some(r));
    req.proxy = proxy;
    b.engine.render(&req).unwrap().pixels("rgba", r)[0]
}
fn px(b: &Bench, id: Id, f: i64, x: i32) -> f32 {
    read(b, id, f, x, 60, Proxy::Full)[0]
}
fn close(a: f32, b: f32) {
    assert!((a - b).abs() < 1e-5, "{a} versus {b}");
}

#[test]
fn stamp_across_tiles_proxies_and_stroke_order() {
    let (mut b, plate, id) = base();
    let mut s = stroke();
    s.points.extend([[440.5, 60.5, 1.], [400.5, 60.5, 1.]]);
    s.opacity = 0.5;
    let mut data = Paint { strokes: vec![s.clone()], ..Default::default() };
    set(&mut b, id, data.clone());
    // Overlapping segments in one stroke apply the opacity only once.
    close(px(&b, id, 1001, 420), (px(&b, plate, 1001, 64) + px(&b, plate, 1001, 420)) * 0.5);
    close(px(&b, id, 1001, 305), px(&b, plate, 1001, 305));
    s.opacity = 1.;
    s.source = [104.5, 60.5];
    data.strokes.push(s);
    set(&mut b, id, data.clone());
    for scale in [Proxy::Full, Proxy::Half, Proxy::Quarter] {
        let k = scale.factor();
        close(read(&b, id, 1001, 420 / k, 60 / k, scale)[0], read(&b, plate, 1001, 124 / k, 60 / k, scale)[0]);
    }
    data.strokes[1].enabled = false;
    data.strokes[0].range = Some([1002, 1003]);
    set(&mut b, id, data);
    for f in [1001, 1004, 1002, 1003, 1001] {
        let value = px(&b, id, f, 420);
        if (1002..=1003).contains(&f) { assert!(value < 0.5) } else { close(value, px(&b, plate, f, 420)) }
    }
}

#[test]
fn each_stroke_can_hold_a_different_frame_or_a_named_clean_input() {
    let (mut b, clean, _) = base();
    let plate = b.add("protostar.constant@1", None);
    let keys = [(1001., 0.1), (1002., 2.2), (1003., 0.7)]
        .map(|(f, r)| Key::new(b.comp.new_id(IdKind::Key), f, Plain::floats([r, 0., 0., 1.])));
    b.comp.set_param(&b.registry, plate, "colour", ParamValue::Keys(keys.to_vec())).unwrap();
    let id = b.add("protostar.clone-paint@1", Some(plate));
    let mut data = Paint::default();
    for (i, f) in [1001, 1002, 1003].into_iter().enumerate() {
        let mut s = stroke();
        s.hold = Some(f);
        s.points[0][0] += i as f64 * 40.;
        s.clean = i == 2;
        data.strokes.push(s);
    }
    set(&mut b, id, data);
    assert!(b.render(id, None).is_err());
    b.connect(id, "clean", clean);
    for f in [1003, 1001, 1002] {
        close(px(&b, id, f, 400), 0.1);
        close(px(&b, id, f, 440), 2.2);
        close(px(&b, id, f, 480), px(&b, clean, 1003, 44));
        close(px(&b, id, f, 200), px(&b, plate, f, 200));
    }
}

#[test]
fn tracked_source_and_footprint_follow_motion_only_inside_span() {
    let (mut b, plate, id) = base();
    let mut data = Paint { strokes: vec![stroke()], ..Default::default() };
    for (frame, dx) in [(1001, 0.), (1002, 40.), (1003, 80.)] {
        data.motion.push(Pose { frame, corners: [[dx, 0.], [480. + dx, 0.], [480. + dx, 120.], [dx, 120.]] });
    }
    set(&mut b, id, data.clone());
    close(px(&b, id, 1002, 440), px(&b, plate, 1002, 84));
    close(px(&b, id, 1002, 400), px(&b, plate, 1002, 400));
    close(px(&b, id, 1004, 480), px(&b, plate, 1004, 480));
    data.strokes[0].hold = Some(1001);
    set(&mut b, id, data.clone());
    close(px(&b, id, 1003, 480), px(&b, plate, 1001, 44));
    data.motion[2].corners = [[0., 0.], [480., 0.], [400., 120.], [30., 120.]];
    set(&mut b, id, data.clone());
    let h = Projection::between(data.motion[0].corners, data.motion[2].corners).unwrap();
    let [x, y] = h.project([400.5, 60.5]).unwrap();
    let v = read(&b, id, 1003, x.floor() as i32, y.floor() as i32, Proxy::Full)[0];
    assert!((v - px(&b, plate, 1001, 44)).abs() < 0.003);
}

#[test]
fn softness_pressure_and_mask_protect_pixels() {
    let (mut b, plate, id) = base();
    let mut data = Paint { strokes: vec![stroke()], ..Default::default() };
    data.strokes[0].points[0][2] = 0.5;
    data.strokes[0].softness = 0.5;
    set(&mut b, id, data.clone());
    let mid = px(&b, id, 1001, 405);
    assert!(mid > px(&b, id, 1001, 400) && mid < px(&b, plate, 1001, 405));
    close(px(&b, id, 1001, 408), px(&b, plate, 1001, 408));
    let matte = b.add("protostar.constant@1", None);
    b.connect(id, "mask", matte);
    b.set(id, "mask_invert", Plain::Bool(true)).unwrap();
    close(px(&b, id, 1001, 400), px(&b, plate, 1001, 400));
    b.set(id, "mask_invert", Plain::Bool(false)).unwrap();
    data.strokes[0].source = [-20., 5.];
    set(&mut b, id, data);
    close(px(&b, id, 1001, 400), px(&b, plate, 1001, 400));
}

#[test]
fn invalid_strokes_do_not_enter_the_graph() {
    let (mut b, _, id) = base();
    for mut s in [stroke(), stroke(), stroke()].into_iter().enumerate() {
        match s.0 {
            0 => s.1.points.clear(),
            1 => s.1.range = Some([5, 3]),
            _ => s.1.points[0][2] = 1.5,
        }
        let p = Paint { strokes: vec![s.1], ..Default::default() };
        let v = serde_json::from_value(serde_json::to_value(p).unwrap()).unwrap();
        assert!(b.set(id, "paint", v).is_err());
    }
}
