// SPDX-License-Identifier: MIT OR Apache-2.0
//! Cryptomatte: its cases, the hash, the header, and the IDs coming through
//! a file unharmed.

use std::collections::BTreeMap;

use protostar_engine::{Precision, Proxy, Rect, Request};
use protostar_graph::Plain;
use protostar_nodes::cryptomatte::{fits, id_of, ids, level, manifest, murmur3, names};
use protostar_nodes::testing::{Bench, Pattern, run_cases};

#[test]
fn cases() {
    let fails = run_cases("cryptomatte", "protostar.cryptomatte@1");
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// Published values of MurmurHash3's x86 32-bit kind with seed 0.
#[test]
fn the_hash_is_murmur3() {
    for (text, want) in [
        ("", 0),
        ("hello", 0x248b_fa47),
        ("hello, world", 0x149b_bb7f),
        ("The quick brown fox jumps over the lazy dog", 0x2e4f_f723),
    ] {
        assert_eq!(murmur3(text.as_bytes()), want, "{text}");
    }
}

#[test]
fn an_id_is_always_an_ordinary_number() {
    for i in 0..20_000 {
        let v = f32::from_bits(id_of(&format!("object_{i}")));
        assert!(v.is_normal(), "object_{i}: {v}");
    }
}

#[test]
fn names_layers_and_patterns() {
    let attributes: BTreeMap<String, String> = [
        ("cryptomatte/ab12345/name", "CryptoMaterial"),
        ("cryptomatte/ab12345/manifest", r#"{"paint":"0000002a","glass":"3f800000"}"#),
        ("cryptomatte/cd12345/name", "view.CryptoObject"),
        ("software", "a renderer"),
    ]
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .into();
    assert_eq!(names(&attributes), ["CryptoMaterial", "view.CryptoObject"]);
    let m = manifest(&attributes, "CryptoMaterial");
    assert_eq!(m.get("paint"), Some(&42));
    assert!(manifest(&attributes, "view.CryptoObject").is_empty());
    assert_eq!(level("CryptoMaterial02", "CryptoMaterial"), Some(2));
    assert_eq!(level("CryptoMaterial", "CryptoMaterial"), None, "the preview");
    assert_eq!(level("CryptoMaterialX1", "CryptoMaterial"), None);

    assert_eq!(ids("paint", &m), [42], "the manifest's ID wins");
    assert_eq!(ids(" *a*s*, , paint", &m), [42, 0x3f80_0000]);
    let mut two = [id_of("wheel"), 0x1a2b_3c4d];
    two.sort_unstable();
    assert_eq!(ids("wheel,#1a2b3c4d", &m), two, "no manifest entry: its hash, or the ID itself");
    for (p, n, want) in [
        ("wheel_*", "wheel_l", true),
        ("wheel_*", "awheel_l", false),
        ("*_l", "wheel_l", true),
        ("a*b*a", "aba", true),
        ("a*a", "a", false),
        ("plain", "plain", true),
        ("plain", "plains", false),
    ] {
        assert_eq!(fits(p, n), want, "{p} on {n}");
    }
}

#[test]
fn an_image_without_one_says_what_it_has() {
    let mut bench = Bench::new();
    let src = bench.pattern("ramp:16x16");
    let node = bench.add("protostar.cryptomatte@1", Some(src));
    let e = bench.render(node, None).unwrap_err().to_string();
    assert!(e.contains("no Cryptomatte") && e.contains("rgba"), "{e}");
}

/// Written as half floats in another colour space and read back: the IDs
/// and the header are as they were, at full size and at a proxy's.
#[test]
fn ids_survive_a_file() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("cryptomatte");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = format!("{}/c.exr", dir.to_string_lossy().replace('\\', "/"));
    let mut bench = Bench::new();
    let src = bench.pattern("crypto:300x300");
    let write = bench.add("protostar.write@1", Some(src));
    for (k, v) in [("path", path.as_str()), ("precision", "half"), ("colour_space", "lin_rec709")] {
        bench.set(write, k, Plain::from(v)).unwrap();
    }
    protostar_nodes::write::write_frame(&bench.engine, &bench.request(write, 1001.0, None)).unwrap();
    let read = bench.add("protostar.read@1", None);
    bench.set(read, "path", Plain::from(path.as_str())).unwrap();
    let got = bench.render(read, None).unwrap();
    assert_eq!(got.info.layer("CryptoObject00").unwrap().precision, Precision::Float);
    assert_eq!(got.info.layer("rgba").unwrap().precision, Precision::Half);
    let p = Pattern::parse("crypto:300x300").unwrap();
    let want = |x: i32, y: i32| p.pairs(x, y).map(f32::to_bits);
    let region = Rect::size(300, 300);
    for (i, px) in got.pixels("CryptoObject00", region).iter().enumerate() {
        assert_eq!(px.map(f32::to_bits), want(i as i32 % 300, i as i32 / 300), "pixel {i}");
    }
    let small = bench.engine.render(&Request { proxy: Proxy::Half, ..bench.request(read, 1001.0, None) }).unwrap();
    for (i, px) in small.pixels("CryptoObject00", Rect::size(150, 150)).iter().enumerate() {
        let (x, y) = (i as i32 % 150, i as i32 / 150);
        assert_eq!(px.map(f32::to_bits), want(2 * x + 1, 2 * y + 1), "proxy {x},{y}");
    }
    let node = bench.add("protostar.cryptomatte@1", Some(read));
    bench.set(node, "names", Plain::from("l*")).unwrap();
    let out = bench.engine.render(&bench.request_output(node, "matte", 1001.0, None)).unwrap();
    assert_eq!(out.pixels("rgba", Rect::new(149, 150, 152, 151)), [[1.0; 4], [0.25; 4], [0.0; 4]]);
}
