// SPDX-License-Identifier: MIT OR Apache-2.0
//! Constant, Ramp and Noise, which make images from nothing: their pixels,
//! and the size they take from the comp.

use protostar_engine::{Rect, Rendered};
use protostar_graph::{Id, Plain};
use protostar_nodes::testing::Bench;

fn frame(bench: &Bench) -> Rect {
    let f = bench.comp.settings.format;
    Rect::size(f.width, f.height)
}

fn at(r: &Rendered, x: i32, y: i32) -> [f32; 4] {
    r.pixels("rgba", Rect::new(x, y, x + 1, y + 1))[0]
}

fn close(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5)
}

#[test]
fn fitted_titles_reflow_and_ease_without_fading_twice() {
    let mut b = Bench::new();
    let text = b.add("protostar.text@1", None);
    b.comp.settings.frames.first = 1001;
    b.set(text, "text", Plain::from("Ayanna May\nPhotography")).unwrap();
    b.set(text, "motion", Plain::from("fade")).unwrap();
    b.set(text, "duration", Plain::Int(25)).unwrap();
    b.set(text, "ease", Plain::Int(6)).unwrap();
    let image = |b: &Bench, f: f64| b.engine.render(&b.request(text, f, None)).unwrap();
    for (w, h) in [(320, 180), (180, 320)] {
        b.comp.settings.format.width = w;
        b.comp.settings.format.height = h;
        for layout in ["lower", "bug", "card"] {
            b.set(text, "layout", Plain::from(layout)).unwrap();
            let full = image(&b, 1013.0);
            let r = full.info.data_window;
            assert!(
                r.x0 >= (w / 10) as i32
                    && r.y0 >= (h / 10) as i32
                    && r.x1 <= (w * 9 / 10) as i32
                    && r.y1 <= (h * 9 / 10) as i32,
                "{layout} {r:?}"
            );
            let half = image(&b, 1004.0);
            assert!(at(&full, r.x0, r.y0)[3] > 0.8);
            assert!(close(at(&half, r.x0, r.y0), at(&full, r.x0, r.y0).map(|v| v * 0.5)));
            assert!(image(&b, 1001.0).info.data_window.is_empty());
            assert!(image(&b, 1025.0).info.data_window.is_empty());
        }
    }
    b.set(text, "motion", Plain::from("reveal")).unwrap();
    assert!(image(&b, 1004.0).info.data_window.width() < image(&b, 1013.0).info.data_window.width());
    b.set(text, "motion", Plain::from("slide")).unwrap();
    assert!(image(&b, 1004.0).info.data_window.x0 < image(&b, 1013.0).info.data_window.x0);
}

#[test]
fn probing_a_plate_before_a_moved_title_does_not_erase_letters_from_the_cached_tile() {
    let mut b = Bench::new();
    b.comp.settings.format.width = 1280;
    b.comp.settings.format.height = 720;
    let plate = b.add("protostar.constant@1", None);
    let title = b.add("protostar.text@1", None);
    b.set(title, "text", Plain::from("TRANSIT")).unwrap();
    b.set(title, "size", Plain::Float(78.)).unwrap();
    b.set(title, "position", Plain::floats([0., -12.])).unwrap();
    let moving = b.add("protostar.transform@1", Some(title));
    b.set(moving, "translate", Plain::floats([-160., 0.])).unwrap();
    let composite = b.add("protostar.merge@1", Some(plate));
    b.connect(composite, "a", moving);

    // Both points lie in the same output tile. A probe under the type
    // needs no glyph pixels by itself. The rest of that tile still does.
    let sample = |x, y| at(&b.render(composite, Some(Rect::new(x, y, x + 1, y + 1))).unwrap(), x, y);
    let full = b.render(composite, None).unwrap();
    let letter = at(&full, 333, 343);
    let background = at(&full, 400, 440);
    assert!(letter[0] > 0.9 && background[0] < 0.2);
    for first in [(400, 440), (333, 343)] {
        b.engine.clear_cache();
        sample(first.0, first.1);
        assert_eq!(sample(333, 343), letter);
        assert_eq!(sample(400, 440), background);
        // The transform also needs both input tiles across x=512.
        let tile = Rect::new(256, 256, 512, 512);
        let warm = b.render(composite, Some(tile)).unwrap();
        assert!(warm.pixels("rgba", tile) == full.pixels("rgba", tile));
    }
}

#[test]
fn title_handles_use_full_outlines_through_templates_motion_and_clipping() {
    let mut b = Bench::new();
    let id = b.add("protostar.text@1", None);
    b.comp.settings.frames.first = 1001;
    b.comp.settings.format.width = 1280;
    b.comp.settings.format.height = 720;
    b.set(id, "text", Plain::from("A wide title\nSecond line")).unwrap();
    b.set(id, "tracking", Plain::Float(0.15)).unwrap();
    b.set(id, "align", Plain::from("right")).unwrap();
    b.set(id, "typeface", Plain::from("mono")).unwrap();
    b.set(id, "ease", Plain::Int(8)).unwrap();
    let measured = |b: &Bench, frame| {
        let req = b.request(id, frame, None);
        let plan = b.engine.plan(&req).unwrap();
        let shape = protostar_nodes::text::placement(&plan.ctx(plan.top.unwrap())).unwrap();
        (plan.info.data_window, shape)
    };
    for layout in ["lower", "bug", "card"] {
        b.set(id, "layout", Plain::from(layout)).unwrap();
        let (drawn, shape) = measured(&b, 1010.);
        let block = shape.unwrap();
        assert_eq!(drawn, block.ink.expand(block.padding, block.padding));
        assert!(block.fit_size.is_finite() && block.fit_size > 0.);
    }
    b.set(id, "motion", Plain::from("reveal")).unwrap();
    let (half, half_box) = measured(&b, 1005.);
    let (full, full_box) = measured(&b, 1010.);
    assert_eq!(half_box, full_box);
    assert!(half.width() < full.width());
    b.set(id, "motion", Plain::from("slide")).unwrap();
    let (moving, moving_box) = measured(&b, 1005.);
    let moving_box = moving_box.unwrap();
    assert!(moving.x0 < full.x0);
    assert_eq!(moving_box.ink.x0 - moving_box.padding, moving.x0);
    b.set(id, "layout", Plain::from("free")).unwrap();
    b.set(id, "position", Plain::floats([-450., 0.])).unwrap();
    let (clipped, whole) = measured(&b, 1010.);
    assert_eq!(clipped.x0, 0);
    assert!(whole.unwrap().ink.x0 < 0);
    b.set(id, "text", Plain::from("  ")).unwrap();
    assert!(measured(&b, 1010.).1.is_none());
}

#[test]
fn resizing_moves_cached_titles_and_shapes_like_a_cold_render() {
    use protostar_engine::Proxy;
    for ty in ["protostar.shape@1", "protostar.text@1"] {
        let mut bench = Bench::new();
        let id = bench.add(ty, None);
        if ty.contains("text") {
            bench.set(id, "text", Plain::from("T")).unwrap();
            bench.set(id, "size", Plain::Float(20.0)).unwrap();
        } else {
            bench.set(id, "size", Plain::floats([8.0, 8.0])).unwrap();
        }
        for proxy in [Proxy::Full, Proxy::Half] {
            for (width, height) in [(64, 48), (96, 48), (96, 112), (650, 120), (64, 48)] {
                bench.comp.settings.format.width = width;
                bench.comp.settings.format.height = height;
                let render = || {
                    let mut req = bench.request(id, 1.0, None);
                    req.proxy = proxy;
                    let r = bench.engine.render(&req).unwrap();
                    r.pixels("rgba", r.info.format_rect())
                };
                let warm = render();
                assert!(warm.iter().any(|p| p[3] > 0.5), "{ty} vanished at {width} x {height}");
                bench.engine.clear_cache();
                assert!(render() == warm, "{ty} moved at {width} x {height} with {proxy:?}");
            }
        }
    }
}

#[test]
fn they_fill_the_comps_format() {
    for ty in ["protostar.constant@1", "protostar.ramp@1", "protostar.noise@1"] {
        let mut bench = Bench::new();
        let node = bench.add(ty, None);
        let info = bench.engine.info(&bench.request(node, 1001.0, None)).unwrap();
        assert_eq!((info.data_window, info.format_rect()), (frame(&bench), frame(&bench)), "{ty}");
    }
}

#[test]
fn a_constant_is_one_colour() {
    let mut bench = Bench::new();
    let node = bench.add("protostar.constant@1", None);
    assert_eq!(at(&bench.render(node, None).unwrap(), 700, 500), [0.18, 0.18, 0.18, 1.0]);
    bench.set(node, "colour", Plain::floats([2.0, 0.5, -0.1, 0.25])).unwrap();
    assert_eq!(at(&bench.render(node, None).unwrap(), 0, 0), [2.0, 0.5, -0.1, 0.25]);
}

fn ramp(bench: &mut Bench, settings: &[(&str, Plain)]) -> Id {
    let node = bench.add("protostar.ramp@1", None);
    for (k, v) in settings {
        bench.set(node, k, v.clone()).unwrap();
    }
    node
}

#[test]
fn a_ramp_goes_from_start_to_end() {
    let mut bench = Bench::new();
    let line = [
        ("start", Plain::floats([100.5, 0.5])),
        ("end", Plain::floats([200.5, 0.5])),
        ("start_colour", Plain::floats([1.0, 0.0, 0.0, 0.0])),
        ("end_colour", Plain::floats([0.0, 2.0, 0.0, 1.0])),
    ];
    let node = ramp(&mut bench, &line);
    let r = bench.render(node, None).unwrap();
    for (x, want) in [
        (0, [1.0, 0.0, 0.0, 0.0]),
        (100, [1.0, 0.0, 0.0, 0.0]),
        (125, [0.75, 0.5, 0.0, 0.25]),
        (200, [0.0, 2.0, 0.0, 1.0]),
        (900, [0.0, 2.0, 0.0, 1.0]),
    ] {
        assert!(close(at(&r, x, 300), want), "{x}: {:?}", at(&r, x, 300));
    }
    bench.set(node, "ease", Plain::from("smooth")).unwrap();
    let t = 0.25f32 * 0.25 * (3.0 - 0.5);
    assert!((at(&bench.render(node, None).unwrap(), 125, 0)[3] - t).abs() < 1e-5);
    bench.set(node, "ease", Plain::from("linear")).unwrap();
    bench.set(node, "shape", Plain::from("radial")).unwrap();
    let r = bench.render(node, None).unwrap();
    assert!((at(&r, 130, 40)[3] - 0.5).abs() < 1e-5, "50 pixels from the centre: {:?}", at(&r, 130, 40));
    bench.set(node, "end", Plain::floats([100.5, 0.5])).unwrap();
    assert_eq!(at(&bench.render(node, None).unwrap(), 100, 0), [0.0, 2.0, 0.0, 1.0], "no length: all past the end");
}

#[test]
fn noise_is_the_same_each_time_and_moves_with_speed() {
    let mut bench = Bench::new();
    let node = bench.add("protostar.noise@1", None);
    let region = Rect::new(200, 200, 800, 600);
    let get = |b: &Bench, f: f64| b.engine.render(&b.request(node, f, Some(region))).unwrap().pixels("rgba", region);
    let first = get(&bench, 1001.0);
    let mean = first.iter().map(|p| p[0]).sum::<f32>() / first.len() as f32;
    let (lo, hi) = first.iter().fold((1.0f32, 0.0f32), |(l, h), p| (l.min(p[0]), h.max(p[0])));
    assert!((mean - 0.5).abs() < 0.12 && lo < 0.3 && hi > 0.7, "mean {mean}, {lo} to {hi}");
    assert!(first.iter().all(|p| p[3] == 1.0 && (0.0..=1.0).contains(&p[0])));
    assert_eq!(first, get(&bench, 1050.0), "still without a speed");
    bench.set(node, "seed", Plain::Int(1)).unwrap();
    assert_ne!(first, get(&bench, 1001.0), "another seed");
    bench.set(node, "seed", Plain::Int(0)).unwrap();
    bench.set(node, "speed", Plain::Float(0.02)).unwrap();
    let (a, b) = (get(&bench, 1001.0), get(&bench, 1002.0));
    let step = a.iter().zip(&b).map(|(a, b)| (a[0] - b[0]).abs()).fold(0.0f32, f32::max);
    assert!(step > 0.001 && step < 0.5, "it changes a little each frame: {step}");
}

#[test]
fn an_offset_moves_the_noise() {
    let mut bench = Bench::new();
    let node = bench.add("protostar.noise@1", None);
    let before = bench.render(node, None).unwrap();
    bench.set(node, "offset", Plain::floats([30.0, 12.0])).unwrap();
    let after = bench.render(node, None).unwrap();
    for (x, y) in [(300, 300), (511, 700), (40, 20)] {
        let (a, b) = (at(&after, x, y)[0], at(&before, x - 30, y - 12)[0]);
        assert!((a - b).abs() < 2e-3, "{x},{y}: {a} not {b}");
    }
}

fn total(r: &Rendered, rect: Rect) -> f64 {
    r.pixels("rgba", rect).iter().map(|p| f64::from(p[3])).sum()
}

#[test]
fn shapes_cover_the_area_they_should() {
    let mut bench = Bench::new();
    let full = frame(&bench);
    let node = bench.add("protostar.shape@1", None);
    bench.set(node, "size", Plain::floats([101.5, 60.0])).unwrap();
    let area = |b: &Bench| total(&b.render(node, None).unwrap(), full);
    assert!((area(&bench) - 101.5 * 60.0).abs() < 1.0, "rectangle {}", area(&bench));
    bench.set(node, "rotate", Plain::Float(30.0)).unwrap();
    assert!((area(&bench) - 101.5 * 60.0).abs() < 20.0, "turned {}", area(&bench));
    bench.set(node, "shape", Plain::from("ellipse")).unwrap();
    let want = std::f64::consts::PI * 50.75 * 30.0;
    assert!((area(&bench) / want - 1.0).abs() < 0.01, "ellipse {} for {want}", area(&bench));
    bench.set(node, "border", Plain::Float(4.0)).unwrap();
    assert!(area(&bench) < want * 0.3);
}

#[test]
fn a_shape_is_premultiplied_and_turns_the_way_transform_does() {
    let mut bench = Bench::new();
    let f = frame(&bench);
    let (cx, cy) = (f.width() as i32 / 2, f.height() as i32 / 2);
    let node = bench.add("protostar.shape@1", None);
    bench.set(node, "colour", Plain::floats([1.0, 0.5, 0.0, 0.5])).unwrap();
    assert_eq!(at(&bench.render(node, None).unwrap(), cx, cy), [0.5, 0.25, 0.0, 0.5]);
    // A long bar turned 45 degrees counter-clockwise runs up to the right.
    bench.set(node, "size", Plain::floats([600.0, 20.0])).unwrap();
    bench.set(node, "rotate", Plain::Float(45.0)).unwrap();
    let r = bench.render(node, None).unwrap();
    assert!(at(&r, cx + 100, cy - 100)[3] > 0.4);
    assert!(at(&r, cx + 100, cy + 100)[3] < 0.1);
}

/// A flat, very soft ellipse falls away from its middle with no crease.
#[test]
fn a_soft_flat_ellipse_has_no_crease() {
    let mut bench = Bench::new();
    let f = frame(&bench);
    let (cx, cy) = (f.width() as i32 / 2, f.height() as i32 / 2);
    let node = bench.add("protostar.shape@1", None);
    bench.set(node, "shape", Plain::from("ellipse")).unwrap();
    bench.set(node, "size", Plain::floats([800.0, 80.0])).unwrap();
    bench.set(node, "softness", Plain::Float(80.0)).unwrap();
    let r = bench.render(node, None).unwrap();
    for x in [cx, cx + 150, cx + 300] {
        let col: Vec<f32> = (cy..cy + 90).map(|y| at(&r, x, y)[3]).collect();
        assert!(col[0] > 0.2 && col[89] < 0.01, "at {x}: {} to {}", col[0], col[89]);
        let most = col.windows(2).map(|w| (w[0] - w[1]).abs()).fold(0.0, f32::max);
        assert!(most < 0.03, "at {x}: a step of {most}");
    }
}

#[test]
fn text_sits_where_it_is_put() {
    let mut bench = Bench::new();
    let f = frame(&bench);
    let (cx, cy) = (f.width() as i32 / 2, f.height() as i32 / 2);
    let node = bench.add("protostar.text@1", None);
    bench.set(node, "text", Plain::from("HHH")).unwrap();
    let window = |b: &Bench| b.engine.info(&b.request(node, 1001.0, None)).unwrap().data_window;
    let w = window(&bench);
    assert!((w.x0 + w.x1 - 2 * cx).abs() <= 2, "{w:?} isn't centred");
    assert!((w.y0 + w.y1 - 2 * cy).abs() < 30, "{w:?} isn't near the middle");
    // Capitals are about 0.73 of Inter's size.
    assert!((68..=78).contains(&w.height()), "{w:?}");
    let left = |b: &mut Bench, a: &str| {
        b.set(node, "align", Plain::from(a)).unwrap();
        window(b)
    };
    assert!(left(&mut bench, "left").x0 >= cx && left(&mut bench, "right").x1 <= cx);
    bench.set(node, "text", Plain::from("HHH\nHHH")).unwrap();
    assert!(window(&bench).height() > 180);
    bench.set(node, "text", Plain::from(" ")).unwrap();
    assert!(window(&bench).is_empty());
}

#[test]
fn letters_are_filled_and_their_holes_are_not() {
    let mut bench = Bench::new();
    let f = frame(&bench);
    let (cx, cy) = (f.width() as i32 / 2, f.height() as i32 / 2);
    let node = bench.add("protostar.text@1", None);
    bench.set(node, "size", Plain::Float(400.0)).unwrap();
    bench.set(node, "text", Plain::from("O")).unwrap();
    let r = bench.render(node, None).unwrap();
    let row: Vec<f32> = (cx - 200..cx + 200).map(|x| at(&r, x, cy)[3]).collect();
    assert_eq!(row[200], 0.0, "the O is filled in");
    assert!(row.iter().filter(|a| **a == 1.0).count() > 60, "the O has no sides");
    let w = bench.engine.info(&bench.request(node, 1001.0, None)).unwrap().data_window;
    assert_eq!(total(&r, Rect::new(w.x0, w.y0, w.x1, w.y1)), total(&r, f));
    bench.set(node, "font_file", Plain::from("no-such-font.ttf")).unwrap();
    let e = bench.render(node, None).unwrap_err().to_string();
    assert!(e.contains("no-such-font.ttf"), "{e}");
}

/// A checker pinned to a card that leans away: the diagonals of the card
/// cross where the middle of the image is.
#[test]
fn a_pinned_image_is_in_perspective() {
    let mut bench = Bench::new();
    let src = bench.pattern("ramp:400x400");
    let node = bench.add("protostar.corner-pin@1", Some(src));
    for (k, v) in [
        ("top_left", [100.0, 100.0]),
        ("top_right", [200.0, 100.0]),
        ("bottom_right", [300.0, 300.0]),
        ("bottom_left", [0.0, 300.0]),
    ] {
        bench.set(node, k, Plain::floats(v)).unwrap();
    }
    // The diagonals cross at (150, 150).
    let p = bench.render(node, None).unwrap().pixels("rgba", Rect::new(149, 149, 151, 151));
    let mean: [f32; 4] = std::array::from_fn(|s| p.iter().map(|p| p[s]).sum::<f32>() / 4.0);
    let whole = bench.render(src, None).unwrap().pixels("rgba", Rect::new(199, 199, 201, 201));
    let want: [f32; 4] = std::array::from_fn(|s| whole.iter().map(|p| p[s]).sum::<f32>() / 4.0);
    assert!((0..4).all(|s| (mean[s] - want[s]).abs() < 0.005), "{mean:?}, not {want:?}");
    // Corners in a line leave nothing.
    bench.set(node, "bottom_right", Plain::floats([150.0, 100.0])).unwrap();
    bench.set(node, "bottom_left", Plain::floats([120.0, 100.0])).unwrap();
    assert!(bench.engine.info(&bench.request(node, 1001.0, None)).unwrap().data_window.is_empty());
}
