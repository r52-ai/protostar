// SPDX-License-Identifier: MIT OR Apache-2.0
//! The tests every node passes (ADR 0013; node style guide, Tests). GPU
//! against CPU is in `gpu.rs`.

use protostar_engine::Rect;
use protostar_graph::manifest::Manifest;
use protostar_graph::{IdKind, Key, ParamType, ParamValue, Plain, PortType};
use protostar_nodes::BUILTINS;
use protostar_nodes::testing::{Bench, cases_at, source_for};

fn manifests() -> Vec<(&'static str, Manifest)> {
    BUILTINS.iter().map(|b| (b.folder, Manifest::parse(b.manifest).unwrap())).collect()
}

/// Nodes with an image or matte input, which the image tests drive with a
/// ramp.
fn image_nodes() -> Vec<(&'static str, Manifest)> {
    manifests().into_iter().filter(|(_, m)| has_image_input(m)).collect()
}

fn has_image_input(m: &Manifest) -> bool {
    m.inputs.iter().any(|(name, spec)| name != "mask" && matches!(spec.ty, PortType::Image | PortType::Matte))
}

#[test]
fn manifests_and_lessons_are_complete() {
    let mut fails = Vec::new();
    for (folder, m) in manifests() {
        for (name, p) in &m.params {
            if p.label.is_none() || p.tip.is_none() {
                fails.push(format!("{folder}: {name} needs a label and a tip"));
            }
            if p.ty == ParamType::Enum && !p.option_labels.is_empty() && p.option_labels.len() != p.options.len() {
                fails.push(format!(
                    "{folder}: {name} has {} option labels for {} options",
                    p.option_labels.len(),
                    p.options.len()
                ));
            }
        }
        let summary = m.summary.clone().unwrap_or_default();
        if summary.is_empty() {
            fails.push(format!("{folder}: no summary"));
        }
        for part in summary.split('{').skip(1) {
            let name = part.split('}').next().unwrap_or_default();
            if m.param(name).is_none() {
                fails.push(format!("{folder}: the summary names {name}, which isn't a parameter"));
            }
        }
        let lesson = std::fs::read_to_string(format!("{}/../../nodes/{folder}/lesson.md", env!("CARGO_MANIFEST_DIR")))
            .unwrap_or_default();
        for section in [
            "## Using it {#using}",
            "## The ideas {#ideas}",
            "## In other apps {#aka}",
            "## Checked against {#checked}",
        ] {
            if !lesson.contains(section) {
                fails.push(format!("{folder}: lesson.md has no {section}"));
            }
        }
        if !lesson.starts_with(&format!("# {}", m.label)) {
            fails.push(format!("{folder}: lesson.md doesn't start with # {}", m.label));
        }
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
fn mix_zero_and_disabled_pass_the_input_through() {
    for (folder, m) in image_nodes() {
        let mut bench = Bench::new();
        let src = bench.source(&m.type_ref().to_string(), None, &source_for(folder, "600x300"));
        let node = bench.add(&m.type_ref().to_string(), Some(src));
        let input = bench.render(src, None).unwrap().pixels("rgba", Rect::size(600, 300));
        if m.param("mix").is_some() {
            bench.set(node, "mix", Plain::Float(0.0)).unwrap();
            let out = bench.render(node, None).unwrap().pixels("rgba", Rect::size(600, 300));
            assert_eq!(out, input, "{folder} at mix 0");
            bench.set(node, "mix", Plain::Float(1.0)).unwrap();
        }
        bench.comp.set_disabled(node, true).unwrap();
        let out = bench.render(node, None).unwrap().pixels("rgba", Rect::size(600, 300));
        assert_eq!(out, input, "{folder} disabled");
    }
}

#[test]
fn tiles_agree_with_the_full_frame() {
    for (folder, m) in image_nodes() {
        let ty = m.type_ref().to_string();
        let same_roi = m.kernel.as_ref().and_then(|k| k.get("roi")).and_then(|v| v.as_str()) == Some("same");
        for (_, case) in cases_at(folder, &ty, Some((600, 300))) {
            let name = &case.name;
            let full =
                case.bench.engine.render(&case.bench.request_output(case.node, &case.output, 1001.0, None)).unwrap();
            let window = full.info.data_window;
            let all = full.pixels("rgba", window);
            let at = |x: i32, y: i32| all[((y - window.y0) * window.width() as i32 + x - window.x0) as usize];
            for region in [Rect::new(250, 250, 262, 262), Rect::new(0, 100, 600, 101), Rect::new(511, 0, 513, 300)] {
                let region = region.intersect(&window);
                // A bench of its own, so nothing comes from the cache.
                let mut fresh = Bench::new();
                fresh.comp = case.bench.comp.clone();
                let part = fresh
                    .engine
                    .render(&fresh.request_output(case.node, &case.output, 1001.0, Some(region)))
                    .unwrap()
                    .pixels("rgba", region);
                for (i, p) in part.iter().enumerate() {
                    let w = region.width() as i32;
                    let (x, y) = (region.x0 + i as i32 % w, region.y0 + i as i32 / w);
                    assert_eq!(*p, at(x, y), "{folder} {name}: {region:?} at {x},{y}");
                }
            }
            if same_roi {
                let input = case.bench.engine.info(&case.bench.request(case.source, 1001.0, None)).unwrap();
                assert_eq!(window, input.data_window, "{folder} {name} keeps the data window");
            }
        }
    }
}

#[test]
fn finite_in_finite_out_at_the_range_ends() {
    for (folder, m) in image_nodes() {
        for (name, p) in &m.params {
            let Some([lo, hi]) = p.range else { continue };
            for end in [lo, hi] {
                let mut bench = Bench::new();
                let src = bench.source(&m.type_ref().to_string(), None, &source_for(folder, "64x64"));
                let node = bench.add(&m.type_ref().to_string(), Some(src));
                bench.feed_required(node, &m.type_ref().to_string(), "ramp:64x64");
                let v = match p.ty.components() {
                    _ if p.ty == ParamType::Int => Plain::Int(end as i64),
                    Some(n) if n > 1 => Plain::floats(vec![end; n]),
                    _ => Plain::Float(end),
                };
                bench.set(node, name, v).unwrap();
                let region = Rect::size(64, 64);
                let out = bench.render(node, Some(region)).unwrap().pixels("rgba", region);
                assert!(out.iter().flatten().all(|v| v.is_finite()), "{folder} {name} = {end}");
            }
        }
    }
}

#[test]
fn animated_parameters_change_the_key() {
    for (folder, m) in image_nodes() {
        for (name, p) in &m.params {
            if !p.animatable || !matches!(p.ty, ParamType::Float | ParamType::Colour | ParamType::Vec4) {
                continue;
            }
            let mut bench = Bench::new();
            let src = bench.source(&m.type_ref().to_string(), None, &source_for(folder, "64x64"));
            let node = bench.add(&m.type_ref().to_string(), Some(src));
            bench.feed_required(node, &m.type_ref().to_string(), "ramp:64x64");
            // Step down when going up would leave the range (mix starts at 1).
            let start = p.default.numbers().and_then(|n| n.first().copied()).unwrap_or(0.0);
            let step = match p.range {
                Some([_, hi]) if start + 0.25 > hi => -0.25,
                _ => 0.25,
            };
            let moved = |d: f64| match p.default.numbers() {
                Some(n) if n.len() > 1 => Plain::floats(n.iter().map(|v| v + d)),
                _ => Plain::Float(p.default.as_f64().unwrap_or(0.0) + d),
            };
            let keys = vec![
                Key::new(bench.comp.new_id(IdKind::Key), 1001.0, moved(0.0)),
                Key::new(bench.comp.new_id(IdKind::Key), 1011.0, moved(step)),
            ];
            bench.comp.set_param(&bench.registry, node, name, ParamValue::Keys(keys)).unwrap();
            bench.engine.render(&bench.request(node, 1001.0, None)).unwrap();
            let later = bench.engine.render(&bench.request(node, 1006.0, None)).unwrap();
            assert!(later.stats.tiles_rendered > 0, "{folder} {name}: a key between frames left the cache key alone");
        }
    }
}

#[test]
fn a_disabled_source_is_empty() {
    for (folder, m) in manifests().into_iter().filter(|(_, m)| !has_image_input(m)) {
        let mut bench = Bench::new();
        let node = bench.add(&m.type_ref().to_string(), None);
        bench.comp.set_disabled(node, true).unwrap();
        let info = bench.engine.info(&bench.request(node, 1001.0, None)).unwrap();
        assert!(info.data_window.is_empty(), "{folder} disabled has data window {:?}", info.data_window);
    }
}
