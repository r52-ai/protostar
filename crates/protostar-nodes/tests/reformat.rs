// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reformat's own tests, beside the conformance checks.

use protostar_engine::Rect;
use protostar_graph::{Id, Plain};
use protostar_nodes::reformat::{ReformatParams, Resize};
use protostar_nodes::resample::Filter;
use protostar_nodes::testing::{Bench, run_cases};
use serde_json::Value;

const REFORMAT: &str = "protostar.reformat@1";
const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../nodes/reformat/tests/nuke");
const INPUT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../nodes/transform/tests/nuke/input.exr");

fn read(bench: &mut Bench, path: &str) -> Id {
    let id = bench.add("protostar.read@1", None);
    bench.set(id, "path", Plain::Str(path.to_owned())).unwrap();
    bench.set(id, "colour_space", Plain::from("ACEScg")).unwrap();
    id
}

/// Reformat matches Nuke's in the cases `tests/nuke_check.py` made, away
/// from the image's edge, where Nuke repeats the edge pixel and black fades
/// in here. Growing and padding are exact; shrinking comes within 1% of the
/// brightest value (4), as in Transform. Shrinking with Impulse isn't
/// compared: there Nuke's Reformat picks pixels by a rule that differs from
/// its own Transform's, which this matches.
#[test]
fn matches_nuke() {
    let json: Value = serde_json::from_str(&std::fs::read_to_string(format!("{DIR}/cases.json")).unwrap()).unwrap();
    let (iw, ih) = (32.0, 24.0);
    let mut report = Vec::new();
    let mut failed = false;
    for (name, c) in json["cases"].as_object().unwrap() {
        let p = ReformatParams {
            width: c["size"][0].as_u64().unwrap() as u32,
            height: c["size"][1].as_u64().unwrap() as u32,
            resize: match c["resize"].as_str().unwrap() {
                "fill" => Resize::Fill,
                "none" => Resize::None,
                _ => Resize::Fit,
            },
            filter: Filter::named(c.get("filter").and_then(Value::as_str).unwrap_or("cubic")).unwrap(),
        };
        if p.filter == Filter::Impulse && p.scale(iw, ih) < 1.0 {
            continue;
        }
        let mut bench = Bench::new();
        let src = read(&mut bench, INPUT);
        let node = bench.add(REFORMAT, Some(src));
        bench.set(node, "width", Plain::Int(i64::from(p.width))).unwrap();
        bench.set(node, "height", Plain::Int(i64::from(p.height))).unwrap();
        bench.set(node, "resize", Plain::from(c["resize"].as_str().unwrap())).unwrap();
        bench.set(node, "filter", Plain::from(p.filter.name())).unwrap();
        let nuke_node = read(&mut bench, &format!("{DIR}/{name}.exr"));
        let ours = bench.render(node, None).unwrap();
        let nuke = bench.render(nuke_node, None).unwrap();
        assert_eq!(
            (ours.info.format.width, ours.info.format.height),
            (nuke.info.format.width, nuke.info.format.height),
            "{name}"
        );
        let (w, h) = (p.width as usize, p.height as usize);
        let frame = Rect::size(p.width, p.height);
        let (a, b) = (ours.pixels("rgba", frame), nuke.pixels("rgba", frame));
        let inverse = p.matrix(iw, ih).inverse().unwrap();
        let reach = p.filter.support() * (1.0 / p.scale(iw, ih)).max(1.0) + 1.0;
        let (mut worst, mut n) = ((0.0f32, String::new()), 0);
        for k in 0..w * h {
            let [x, y] = inverse.apply([(k % w) as f64 + 0.5, (k / w) as f64 + 0.5]);
            if x < reach || y < reach || x > iw - reach || y > ih - reach {
                continue;
            }
            n += 1;
            for ch in 0..4 {
                let d = (a[k][ch] - b[k][ch]).abs();
                if d > worst.0 {
                    worst = (d, format!("{ch} at {},{}: ours {} nuke {}", k % w, k / w, a[k][ch], b[k][ch]));
                }
            }
        }
        let tolerance = if p.scale(iw, ih) < 1.0 { 0.04 } else { 1e-5 };
        failed |= worst.0 > tolerance || n == 0;
        report.push(format!("{name}: {:.6} over {n} pixels, tolerance {tolerance} ({})", worst.0, worst.1));
    }
    assert!(!failed, "{}", report.join("\n"));
}

#[test]
fn cases_toml() {
    let fails = run_cases("reformat", REFORMAT);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
fn fit_and_fill_scale_to_the_frame() {
    let p = |resize| ReformatParams { width: 1920, height: 1080, resize, filter: Filter::Cubic };
    assert_eq!(p(Resize::Fit).scale(1000.0, 1000.0), 1.08);
    assert_eq!(p(Resize::Fill).scale(1000.0, 1000.0), 1.92);
    assert_eq!(p(Resize::None).scale(1000.0, 1000.0), 1.0);
}

#[test]
fn the_window_is_cropped_to_the_new_frame() {
    let mut bench = Bench::new();
    let src = bench.pattern("ramp:400x100");
    let node = bench.add(REFORMAT, Some(src));
    bench.set(node, "width", Plain::Int(200)).unwrap();
    bench.set(node, "height", Plain::Int(200)).unwrap();
    bench.set(node, "resize", Plain::from("fill")).unwrap();
    let out = bench.render(node, None).unwrap();
    assert_eq!(out.info.data_window, Rect::size(200, 200));
    assert_eq!((out.info.format.width, out.info.format.height), (200, 200));
}
