// SPDX-License-Identifier: MIT OR Apache-2.0
//! TimeOffset and FrameHold: their cases, and what they do to a sequence
//! whose every frame holds its own number.

use protostar_engine::Rect;
use protostar_graph::{Id, Plain};
use protostar_nodes::frame_hold::held;
use protostar_nodes::testing::{Bench, run_cases};

#[test]
fn cases() {
    for (folder, ty) in [("time-offset", "protostar.time-offset@1"), ("frame-hold", "protostar.frame-hold@1")] {
        let fails = run_cases(folder, ty);
        assert!(fails.is_empty(), "{}", fails.join("\n"));
    }
}

/// A Read of frames 1001 to 1012, each pixel of which is frame − 1000.
fn numbered(name: &str) -> (Bench, Id) {
    numbered_from(name, 1001)
}

fn numbered_from(name: &str, first: i32) -> (Bench, Id) {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = format!("{}/n.####.exr", dir.to_string_lossy().replace('\\', "/"));
    let mut bench = Bench::new();
    let src = bench.pattern("constant:8x8:0,0,0,1");
    let write = bench.add("protostar.write@1", Some(src));
    bench.set(write, "path", Plain::from(path.as_str())).unwrap();
    for f in 1..=12 {
        bench.set(src, "spec", Plain::Str(format!("constant:8x8:{f},0,0,1"))).unwrap();
        protostar_nodes::write::write_frame(&bench.engine, &bench.request(write, f64::from(first + f - 1), None))
            .unwrap();
    }
    let read = bench.add("protostar.read@1", None);
    bench.set(read, "path", Plain::from(path.as_str())).unwrap();
    (bench, read)
}

/// The number of the frame that `node` shows at comp frame `frame`.
fn shown(bench: &Bench, node: Id, frame: i32) -> i32 {
    1000 + red(bench, node, frame)
}

fn red(bench: &Bench, node: Id, frame: i32) -> i32 {
    let r = bench.engine.render(&bench.request(node, f64::from(frame), None)).unwrap();
    r.pixels("rgba", Rect::new(2, 2, 3, 3))[0][0].round() as i32
}

fn range(bench: &Bench, node: Id) -> Option<[f64; 2]> {
    bench.engine.frame_range(&bench.request(node, 1001.0, None)).unwrap()
}

#[test]
fn an_offset_moves_the_footage_later() {
    let (mut bench, read) = numbered("time-offset");
    let node = bench.add("protostar.time-offset@1", Some(read));
    assert_eq!(range(&bench, read), Some([1001.0, 1012.0]));
    bench.set(node, "frames", Plain::Int(4)).unwrap();
    assert_eq!([1005, 1010].map(|f| shown(&bench, node, f)), [1001, 1006]);
    assert_eq!(range(&bench, node), Some([1005.0, 1016.0]));
    bench.set(node, "frames", Plain::Int(-2)).unwrap();
    assert_eq!(shown(&bench, node, 1005), 1007);
    assert_eq!(range(&bench, node), Some([999.0, 1010.0]));
    // Through another node, two offsets add up.
    let grade = bench.add("protostar.grade@1", Some(node));
    let second = bench.add("protostar.time-offset@1", Some(grade));
    bench.set(second, "frames", Plain::Int(5)).unwrap();
    assert_eq!(shown(&bench, second, 1005), 1002);
    assert_eq!(range(&bench, second), Some([1004.0, 1015.0]));
}

#[test]
fn offset_1000_places_first_frame_at_1001_and_the_opposite_sign_advances() {
    let (mut bench, read) = numbered_from("time-offset-one-based", 1);
    let shift = bench.add("protostar.time-offset@1", Some(read));
    // These pixels are the original frame numbers, 1 to 12.
    let picture = |b: &Bench, f| red(b, shift, f);
    assert_eq!(picture(&bench, 1001), 12);
    bench.set(shift, "frames", Plain::Int(1000)).unwrap();
    assert_eq!(range(&bench, shift), Some([1001.0, 1012.0]));
    for f in 1..=12 {
        assert_eq!(picture(&bench, 1000 + f), f);
    }
    bench.set(shift, "frames", Plain::Int(-1000)).unwrap();
    assert_eq!(range(&bench, shift), Some([-999.0, -988.0]));
    assert_eq!(picture(&bench, 1001), 12);
    assert_eq!(picture(&bench, -999), 1);
}

#[test]
fn a_hold_keeps_one_frame_or_steps() {
    let (mut bench, read) = numbered("frame-hold");
    let node = bench.add("protostar.frame-hold@1", Some(read));
    bench.set(node, "frame", Plain::Int(1003)).unwrap();
    assert_eq!([1001, 1007, 1012].map(|f| shown(&bench, node, f)), [1003; 3]);
    assert_eq!(range(&bench, node), None, "a held frame covers any range");
    bench.set(node, "step", Plain::Int(4)).unwrap();
    assert_eq!([1003, 1006, 1007, 1011].map(|f| shown(&bench, node, f)), [1003, 1003, 1007, 1011]);
    assert_eq!(range(&bench, node), Some([1001.0, 1012.0]));
}

#[test]
fn steps_go_backwards_too() {
    assert_eq!(held(1000.0, 1001.0, 3.0), 998.0);
    assert_eq!(held(1003.0, 1001.0, 3.0), 1001.0);
    assert_eq!(held(1004.0, 1001.0, 3.0), 1004.0);
}

#[test]
fn a_generated_image_has_no_frames() {
    let mut bench = Bench::new();
    let node = bench.add("protostar.constant@1", None);
    assert_eq!(range(&bench, node), None);
}

#[test]
fn creator_node_examples() {
    for folder in ["crop", "time-warp", "matte-grade", "dissolve"] {
        let fails = run_cases(folder, &format!("protostar.{folder}@1"));
        assert!(fails.is_empty(), "{folder}: {}", fails.join("\n"));
    }
}

#[test]
fn rational_conform_reverse_hold_and_clear() {
    let (mut bench, read) = numbered("time-warp");
    bench.comp.settings.fps = [24000, 1001];
    let warp = bench.add("protostar.time-warp@1", Some(read));
    for (name, value) in [
        ("source_start", 1001),
        ("start", 1030),
        ("first", 1001),
        ("last", 1012),
        ("numerator", 60000),
        ("denominator", 1001),
    ] {
        bench.set(warp, name, Plain::Int(value)).unwrap();
    }
    bench.set(warp, "filter", Plain::from("linear")).unwrap();
    bench.set(warp, "outside", Plain::from("transparent")).unwrap();
    let pixel = |b: &Bench, f: f64| {
        let r = b.engine.render(&b.request(warp, f, None)).unwrap();
        r.pixels("rgba", Rect::new(1, 1, 2, 2))[0]
    };
    for (f, want) in [(1032.0, 6.0), (1031.0, 3.5), (1030.0, 1.0), (1031.0, 3.5)] {
        assert_eq!(pixel(&bench, f)[0], want);
    }
    assert_eq!(pixel(&bench, 1029.0), [0.0; 4]);
    assert_eq!(pixel(&bench, 1035.0), [0.0; 4]);
    bench.set(warp, "outside", Plain::from("hold")).unwrap();
    assert_eq!(pixel(&bench, 1035.0)[0], 12.0);
    bench.set(warp, "source_start", Plain::Int(1012)).unwrap();
    bench.set(warp, "speed", Plain::Float(-1.0)).unwrap();
    assert_eq!(pixel(&bench, 1031.0)[0], 9.5);
    bench.set(warp, "speed", Plain::Float(0.0)).unwrap();
    assert_eq!(pixel(&bench, 1099.0)[0], 12.0);
    bench.set(warp, "last", Plain::Int(999)).unwrap();
    assert!(bench.engine.render(&bench.request(warp, 1030.0, None)).is_err());
}

#[test]
fn crossed_matte_points_report_an_error() {
    let mut b = Bench::new();
    let src = b.source("protostar.matte-grade@1", None, "ramp:8x8");
    let grade = b.add("protostar.matte-grade@1", Some(src));
    b.set(grade, "black", Plain::Float(1.0)).unwrap();
    assert!(b.render(grade, None).unwrap_err().to_string().contains("White point"));
}
