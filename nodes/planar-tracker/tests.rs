// SPDX-License-Identifier: MIT OR Apache-2.0
use super::geometry::{Pair, consensus, distance};
use super::*;
use crate::testing::Bench;
use protostar_graph::{IdKind, Key, ParamValue, Plain};

const SEED: Quad = [[32., 26.], [284., 20.], [288., 173.], [24., 177.]];
const END: Quad = [[65., 8.], [306., 42.], [273., 194.], [40., 160.]];

#[test]
fn robust_fit_and_stabilize() {
    let m = Projection::between(SEED, END).unwrap();
    let mut pairs = vec![];
    for j in 0..6 {
        for i in 0..8 {
            let from = [50. + i as f64 * 30., 35. + j as f64 * 22.];
            let to = if (i + j) % 3 == 0 { [198., 72.] } else { m.project(from).unwrap() };
            pairs.push(Pair { from, to });
        }
    }
    let (q, n) = consensus(&pairs, SEED).unwrap();
    assert_eq!(n, 32);
    let inverse = Projection::between(q, SEED).unwrap();
    for i in 0..4 {
        assert!(distance(END[i], q[i]) < 1e-5);
        assert!(distance(inverse.project(END[i]).unwrap(), SEED[i]) < 1e-5);
    }
    let mut bad = q;
    bad.swap(1, 2);
    assert!(!valid(bad));
    assert!(Projection::between(bad, q).is_none());
    assert!(consensus(&pairs[..6], SEED).is_none());
}

#[test]
fn measures_pixels_in_both_directions() {
    let mut b = Bench::new();
    b.comp.settings.format.width = 320;
    b.comp.settings.format.height = 200;
    let src = b.add("protostar.noise@1", None);
    b.set(src, "size", Plain::Float(19.)).unwrap();
    let pin = b.add("protostar.corner-pin@1", Some(src));
    for (i, k) in ["top_left", "top_right", "bottom_right", "bottom_left"].iter().enumerate() {
        let keys = vec![
            Key::new(b.comp.new_id(IdKind::Key), 1001., Plain::floats(SEED[i])),
            Key::new(b.comp.new_id(IdKind::Key), 1011., Plain::floats(END[i])),
        ];
        b.comp.set_param(&b.registry, pin, k, ParamValue::Keys(keys)).unwrap();
    }
    let id = b.add("protostar.planar-tracker@1", Some(pin));
    let data = Tracks::from_node(b.comp.node(id).unwrap()).unwrap();
    let rect = Rect::new(0, 0, 320, 200);
    let pixels = |n| b.render(n, Some(rect)).unwrap().pixels("rgba", rect);
    assert_eq!(pixels(pin), pixels(id));
    for (a, z, seed, target) in [(1001, 1011, SEED, END), (1011, 1001, END, SEED)] {
        let mut t = data.clone();
        put(&mut t, a, seed, None).unwrap();
        b.set(id, "tracks", serde_json::from_value(serde_json::to_value(t).unwrap()).unwrap()).unwrap();
        let run = analyse(&b.engine, &b.request(id, a as f64, None), z, |_| {}).unwrap();
        assert_eq!(run.last, z, "{:?}", run.lost);
        assert_eq!(run.tracks.count(), 44);
        let actual = pose(&run.tracks, z).unwrap();
        for i in 0..4 {
            assert!(distance(actual[i], target[i]) < 1., "{actual:?} vs {target:?}");
        }
    }
}

#[test]
fn invalid_tracks_and_crossed_surfaces_are_rejected() {
    let mut t = Tracks { version: 1, reference: 1, points: vec![] };
    put(&mut t, 1001, SEED, None).unwrap();
    put(&mut t, 1002, END, Some(0.8)).unwrap();
    assert!(verify(&t).is_ok());
    for i in 0..5 {
        let mut bad = t.clone();
        match i {
            0 => {
                bad.points.pop();
            }
            1 => bad.points[0].keys[1].frame += 1,
            2 => bad.points[0].keys[1].score = None,
            3 => bad.points.swap(0, 1),
            _ => bad.reference = 999,
        }
        assert!(verify(&bad).is_err());
    }
}

#[test]
fn alpha_matte_loss_keeps_last_complete_pose_and_manual_recovery() {
    let mut b = Bench::new();
    b.comp.settings.format.width = 320;
    b.comp.settings.format.height = 200;
    let src = b.add("protostar.noise@1", None);
    b.set(src, "size", Plain::Float(18.)).unwrap();
    let mask = b.add("protostar.shape@1", None);
    b.set(mask, "size", Plain::floats([320., 200.])).unwrap();
    let keys = [(1001., 380.), (1002., 380.), (1003., 0.), (1004., 380.)]
        .map(|(f, x)| Key::new(b.comp.new_id(IdKind::Key), f, Plain::floats([x, 0.])));
    b.comp.set_param(&b.registry, mask, "position", ParamValue::Keys(keys.to_vec())).unwrap();
    let id = b.add("protostar.planar-tracker@1", Some(src));
    b.connect(id, "exclude", mask);
    let mut input = Tracks::from_node(b.comp.node(id).unwrap()).unwrap();
    put(&mut input, 1001, SEED, None).unwrap();
    put(&mut input, 1004, SEED, None).unwrap();
    let save = |b: &mut Bench, t: &Tracks| {
        b.set(id, "tracks", serde_json::from_value(serde_json::to_value(t).unwrap()).unwrap()).unwrap()
    };
    save(&mut b, &input);
    let run = analyse(&b.engine, &b.request(id, 1001., None), 1005, |_| {}).unwrap();
    assert_eq!(run.last, 1002);
    assert!(run.lost.unwrap().contains("1003"));
    assert_eq!(run.tracks.count(), 12);
    assert!(pose(&run.tracks, 1003).is_none());
    assert_eq!(pose(&run.tracks, 1004), Some(SEED));
    assert!(analyse(&b.engine, &b.request(id, 1001., None), 11002, |_| {}).is_err());
    let mut corrected = run.tracks;
    put(&mut corrected, 1003, SEED, None).unwrap();
    save(&mut b, &corrected);
    // Restarting from the next visible manual key preserves the hidden frame.
    let resume = analyse(&b.engine, &b.request(id, 1004., None), 1005, |_| {}).unwrap();
    assert_eq!(resume.last, 1005);
    assert_eq!(resume.tracks.count(), 20);
    assert!(resume.tracks.points[0].sample(1003).unwrap().score.is_none());
    let flat = b.add("protostar.constant@1", None);
    let other = b.add("protostar.planar-tracker@1", Some(flat));
    b.set(other, "tracks", serde_json::from_value(serde_json::to_value(&input).unwrap()).unwrap()).unwrap();
    assert!(analyse(&b.engine, &b.request(other, 1001., None), 1002, |_| {}).unwrap_err().contains("texture"));
}
