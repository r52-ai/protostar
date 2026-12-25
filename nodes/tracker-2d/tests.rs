// SPDX-License-Identifier: MIT OR Apache-2.0
//! Match synthetic pixels independently of the app and exercise the real
//! CPU pipeline with arbitrary start frames and manual anchors.
use super::*;
use crate::testing::Bench;
use protostar_engine::Stop;
use protostar_graph::{Id, IdKind, Key, ParamValue, Plain};

fn fixture() -> (Bench, Id, Id, Tracks) {
    let mut b = Bench::new();
    b.comp.settings.format.width = 180;
    b.comp.settings.format.height = 100;
    let plate = b.add("protostar.shape@1", None);
    b.set(plate, "size", Plain::floats([50., 40.])).unwrap();
    let keys = vec![
        Key::new(b.comp.new_id(IdKind::Key), 1001., Plain::floats([0., 0.])),
        Key::new(b.comp.new_id(IdKind::Key), 1011., Plain::floats([40., 10.])),
        Key::new(b.comp.new_id(IdKind::Key), 1012., Plain::floats([-60., 0.])),
    ];
    b.comp.set_param(&b.registry, plate, "position", ParamValue::Keys(keys)).unwrap();
    let id = b.add("protostar.tracker-2d@1", Some(plate));
    let mut tracks = Tracks::from_node(b.comp.node(id).unwrap()).unwrap();
    tracks.add(1001, [65.25, 30.25]).unwrap();
    tracks.add(1001, [115.25, 70.25]).unwrap();
    (b, plate, id, tracks)
}
fn seed(b: &mut Bench, id: Id, tracks: &Tracks) {
    b.set(id, "tracks", serde_json::from_value(serde_json::to_value(tracks).unwrap()).unwrap()).unwrap();
}

#[test]
fn bidirectional_roi_manual_and_loss() {
    let (mut b, plate, id, mut tracks) = fixture();
    let anchor = Sample { frame: 1005, at: [82., 34.], score: None };
    tracks.points[0].put(anchor);
    seed(&mut b, id, &tracks);
    let rect = Rect::new(40, 10, 120, 90);
    let pixels = |n| b.render(n, Some(rect)).unwrap().pixels("rgba", rect);
    assert_eq!(pixels(plate), pixels(id));
    let mut seen = vec![];
    let mut out = analyse(&b.engine, &b.request(id, 1001., None), 1012, |f| seen.push(f)).unwrap();
    assert_eq!(seen, (1002..=1011).collect::<Vec<_>>());
    assert_eq!(out.last, 1011);
    assert!(out.lost.unwrap().contains("1012"));
    assert_eq!(out.tracks.count(), 22);
    assert_eq!(out.tracks.points[0].sample(1005), Some(anchor));
    for p in &out.tracks.points {
        let s = p.sample(1011).unwrap();
        assert!(s.score.unwrap() > 0.99);
        let delta = s.at[0] - p.keys[0].at[0];
        assert!((delta - 40.).abs() < 1., "{delta}");
    }
    for p in &mut out.tracks.points {
        p.keys.retain(|s| s.frame == 1011);
    }
    seed(&mut b, id, &out.tracks);
    let back = analyse(&b.engine, &b.request(id, 1011., None), 1001, |_| {}).unwrap();
    assert_eq!(back.last, 1001);
    assert!(back.lost.is_none());
    assert_eq!(back.tracks.count(), 22);
    assert!((back.tracks.points[1].keys[0].at[0] - 115.25).abs() < 0.15);
}

#[test]
fn disabled_missing_cancelled_and_blank_do_not_manufacture_motion() {
    let (mut b, _, id, mut data) = fixture();
    data.points[1].keys[0].at = [90., 50.];
    seed(&mut b, id, &data);
    assert!(analyse(&b.engine, &b.request(id, 1001., None), 1002, |_| {}).unwrap_err().contains("Flat"));
    data.points[1].enabled = false;
    seed(&mut b, id, &data);
    let result = analyse(&b.engine, &b.request(id, 1001., None), 1003, |_| {}).unwrap();
    assert_eq!(result.tracks.points[1], data.points[1]);
    assert!(analyse(&b.engine, &b.request(id, 1002., None), 1004, |_| {}).is_err());
    let stop = Stop::new();
    let req = Request { stop: Some(&stop), ..b.request(id, 1001., None) };
    assert!(analyse(&b.engine, &req, 1005, |_| stop.stop()).is_err());
    assert_eq!(data, Tracks::from_node(b.comp.node(id).unwrap()).unwrap());
}

#[test]
fn contrast_offset_ambiguity_and_clipping() {
    let patch = |repeat: bool| {
        let mut luma = vec![0.1; 27 * 27];
        for i in 0..7 {
            for j in 0..7 {
                let v = (i * 37 + j * 71 + i * j * 11) % 43;
                luma[(j + 9) * 27 + i + 5] = v as f32 * 0.03 + 0.1;
                if repeat {
                    luma[(j + 9) * 27 + i + 15] = v as f32 * 0.03 + 0.1;
                }
            }
        }
        Patch { bounds: Rect::new(0, 0, 27, 27), luma }
    };
    let values =
        patch(false).luma.chunks(27).skip(9).take(7).flat_map(|r| r[5..12].iter().map(|x| x * 2. + 0.5)).collect();
    let mut seed = Patch { bounds: Rect::new(0, 0, 7, 7), luma: values };
    let template = Template::new(&seed, [3., 3.], 3).unwrap();
    let (pos, score) = template.locate(&patch(false), 0.9, None).unwrap();
    assert!((pos[0] - 8.).abs() < 0.25 && (pos[1] - 12.).abs() < 0.25 && score > 0.999);
    assert!(template.locate(&patch(true), 0.9, None).unwrap_err().contains("Ambiguous"));
    seed.bounds = Rect::new(0, 0, 5, 7);
    assert!(Template::new(&seed, [1., 3.], 3).is_err());
}

#[test]
fn measured_hd_motion_is_within_one_pixel() {
    let mut b = Bench::new();
    b.comp.settings.format.width = 1920;
    b.comp.settings.format.height = 1080;
    let plate = b.add("protostar.shape@1", None);
    let keys = vec![
        Key::new(b.comp.new_id(IdKind::Key), 1001., Plain::floats([0., 0.])),
        Key::new(b.comp.new_id(IdKind::Key), 1049., Plain::floats([258., -113.])),
    ];
    b.comp.set_param(&b.registry, plate, "position", ParamValue::Keys(keys)).unwrap();
    let id = b.add("protostar.tracker-2d@1", Some(plate));
    let mut tracks = Tracks::from_node(b.comp.node(id).unwrap()).unwrap();
    tracks.add(1001, [660., 390.]).unwrap();
    seed(&mut b, id, &tracks);
    let result = analyse(&b.engine, &b.request(id, 1001., None), 1049, |_| {}).unwrap();
    assert_eq!(result.last, 1049, "{:?}", result.lost);
    let mut errors: Vec<_> = result.tracks.points[0]
        .keys
        .iter()
        .skip(1)
        .map(|s| {
            let t = (s.frame - 1001) as f64 / 48.;
            (s.at[0] - 660. - 258. * t).hypot(s.at[1] - 390. + 113. * t)
        })
        .collect();
    errors.sort_by(f64::total_cmp);
    let median = (errors[23] + errors[24]) / 2.;
    let max = errors[47];
    eprintln!("1080p · 48 measured frames · median {median:.4} px · max {max:.4} px");
    assert!(median <= 1. && max <= 1.);
}
