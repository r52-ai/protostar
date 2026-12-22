// SPDX-License-Identifier: MIT OR Apache-2.0
//! Write: files written and read back.

use std::path::{Path, PathBuf};

use protostar_engine::Rect;
use protostar_graph::{Id, Plain};
use protostar_nodes::testing::{Bench, run_cases};
use protostar_nodes::write::write_frame;

const WRITE: &str = "protostar.write@1";

fn dir(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join("write").join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn slash(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

fn write(bench: &mut Bench, input: Id, path: &str) -> Id {
    let w = bench.add(WRITE, Some(input));
    bench.set(w, "path", Plain::Str(path.to_owned())).unwrap();
    w
}

fn read(bench: &mut Bench, path: &Path) -> Id {
    let r = bench.add("protostar.read@1", None);
    bench.set(r, "path", Plain::Str(slash(path))).unwrap();
    r
}

#[test]
fn cases() {
    let fails = run_cases("write", WRITE);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
fn an_exr_reads_back_exactly_with_its_window() {
    let d = dir("exr");
    let mut bench = Bench::new();
    let src = bench.pattern("ramp:300x200");
    // Moved right, so some pixels lie outside the frame.
    let moved = bench.add("protostar.transform@1", Some(src));
    bench.set(moved, "translate", Plain::floats([40.0, 0.0])).unwrap();
    let w = write(&mut bench, moved, &format!("{}/out.####.exr", slash(&d)));
    bench.set(w, "precision", Plain::from("float")).unwrap();
    let path = write_frame(&bench.engine, &bench.request(w, 1001.0, None)).unwrap();
    assert_eq!(path, d.join("out.1001.exr"));

    let back = read(&mut bench, &path);
    let want = bench.engine.render(&bench.request(moved, 1001.0, None)).unwrap();
    let got = bench.engine.render(&bench.request(back, 1001.0, None)).unwrap();
    assert_eq!(got.info.data_window, want.info.data_window, "the data window survives");
    assert!(got.info.data_window.x1 > 300);
    assert_eq!(got.info.colour_space, "ACEScg", "tagged, so read back without being told");
    let all = want.info.data_window;
    assert_eq!(got.pixels("rgba", all), want.pixels("rgba", all));
}

#[test]
fn half_float_keeps_three_digits() {
    let d = dir("half");
    let mut bench = Bench::new();
    let src = bench.pattern("constant:16x16:0.123456,10.5,1000.25,1.0");
    let w = write(&mut bench, src, &format!("{}/half.exr", slash(&d)));
    let path = write_frame(&bench.engine, &bench.request(w, 1001.0, None)).unwrap();
    let back = read(&mut bench, &path);
    let px = bench.render(back, Some(Rect::new(3, 3, 4, 4))).unwrap().pixels("rgba", Rect::new(3, 3, 4, 4))[0];
    for (got, want) in px.iter().zip([0.123456, 10.5, 1000.25, 1.0]) {
        assert!((got - want).abs() <= want * 1e-3, "{got} vs {want}");
    }
}

#[test]
fn display_lut_bake_is_explicit_and_separate_from_linear_exr() {
    use protostar_graph::comp::DisplayLut;
    let d = dir("lut");
    let mut bench = Bench::new();
    let src = bench.pattern("constant:8x4:0.18,0.18,0.18,0.5");
    let w = write(&mut bench, src, &slash(&d.join("out.png")));
    let exr = write(&mut bench, src, &slash(&d.join("out.exr")));
    let render = |b: &Bench, id| write_frame(&b.engine, &b.request(id, 1001., None));
    let image = |b: &Bench| {
        let path = render(b, w).unwrap();
        let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()));
        let mut r = decoder.read_info().unwrap();
        let mut buf = vec![0; r.output_buffer_size().unwrap()];
        r.next_frame(&mut buf).unwrap();
        buf[..4].to_vec()
    };
    let plain = image(&bench);
    let linear = std::fs::read(render(&bench, exr).unwrap()).unwrap();
    let file = d.join("look.cube");
    std::fs::write(&file, "LUT_1D_SIZE 2\n1 0 0\n1 0 0\n").unwrap();
    bench.comp.settings.colour.display_lut = Some(DisplayLut { path: slash(&file), ..Default::default() });
    assert_eq!(plain, image(&bench));
    assert_eq!(linear, std::fs::read(render(&bench, exr).unwrap()).unwrap());
    bench.set(w, "bake_lut", Plain::Bool(true)).unwrap();
    let result = image(&bench);
    assert_eq!(&result[..3], &[255, 0, 0]);
    assert_eq!(result[3], plain[3]);
    bench.set(exr, "bake_lut", Plain::Bool(true)).unwrap();
    assert!(render(&bench, exr).unwrap_err().to_string().contains("EXR"));
    bench.set(w, "colour_space", Plain::from("ACEScg")).unwrap();
    assert!(render(&bench, w).unwrap_err().to_string().contains("colour space"));
    bench.comp.settings.colour.display_lut = None;
    assert!(render(&bench, w).unwrap_err().to_string().contains("Choose a display LUT"));
}

#[test]
fn a_png_goes_through_the_display_and_view() {
    let d = dir("png");
    let mut bench = Bench::new();
    let src = bench.pattern("constant:8x4:0.18,0.18,0.18,1.0");
    let w = write(&mut bench, src, &format!("{}/grey.png", slash(&d)));
    let path = write_frame(&bench.engine, &bench.request(w, 1001.0, None)).unwrap();

    let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&path).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let frame = reader.next_frame(&mut buf).unwrap();
    assert_eq!((frame.width, frame.height), (8, 4));
    assert_eq!(frame.color_type, png::ColorType::Rgba);
    assert!(reader.info().srgb.is_some(), "the default display is sRGB, and the file says so");

    // The same grey through the config's default display and view.
    let c = &bench.colour;
    let display = c.default_display();
    let t = c.view("ACEScg", &display, &c.default_view(&display)).unwrap();
    let mut grey = [0.18, 0.18, 0.18, 1.0];
    t.apply_rgba(&mut grey);
    let want = (grey[0].clamp(0.0, 1.0) * 255.0).round() as u8;
    assert_eq!(&buf[..4], &[want, want, want, 255]);
}

#[test]
fn display_encoding_keeps_straight_grey_across_coverage() {
    let d = dir("linear-edges");
    for (ext, depth) in [("png", "8"), ("png", "16"), ("mov", "8")] {
        if ext == "mov" && !protostar_io::movie::available() {
            eprintln!("skipped ProRes round trip: ffmpeg unavailable");
            continue;
        }
        let mut b = Bench::new();
        for (i, a) in [1.0_f32, 0.5, 0.25, 0.0].into_iter().enumerate() {
            let v = 0.18 * a;
            let src = b.pattern(&format!("constant:32x16:{v},{v},{v},{a}"));
            let path = d.join(format!("take-{depth}-{i}.{ext}"));
            let old_part = path.with_extension(format!("{ext}.part"));
            std::fs::write(&old_part, b"artist file").unwrap();
            let w = write(&mut b, src, &slash(&path));
            b.set(w, "bit_depth", Plain::from(depth)).unwrap();
            b.set(w, "codec", Plain::from("prores4444")).unwrap();
            write_frame(&b.engine, &b.request(w, 1001.0, None)).unwrap();
            assert_eq!(std::fs::read(old_part).unwrap(), b"artist file");
            let back = read(&mut b, &path);
            let r = Rect::new(16, 8, 17, 9);
            let p = b.render(back, Some(r)).unwrap().pixels("rgba", r)[0];
            for background in [0.0, 1.0] {
                assert!(
                    (p[0] + background * (1.0 - p[3]) - (v + background * (1.0 - a))).abs() < 0.006,
                    "{ext} {depth} alpha {a} read {p:?} over {background}"
                );
            }
            assert!((p[3] - a).abs() < 0.006);
        }
    }
}

#[test]
fn png_alpha_is_straight() {
    let d = dir("straight");
    let mut bench = Bench::new();
    let src = bench.pattern("constant:4x4:0.25,0.0,0.0,0.5");
    let w = write(&mut bench, src, &format!("{}/edge.png", slash(&d)));
    bench.set(w, "colour_space", Plain::from("ACEScg")).unwrap();
    bench.set(w, "bit_depth", Plain::from("16")).unwrap();
    let path = write_frame(&bench.engine, &bench.request(w, 1001.0, None)).unwrap();
    let mut reader =
        png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&path).unwrap())).read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut buf).unwrap();
    let r = u16::from_be_bytes([buf[0], buf[1]]);
    let a = u16::from_be_bytes([buf[6], buf[7]]);
    assert_eq!((r, a), (32768, 32768), "0.25 at alpha 0.5 is 0.5 straight");
}

#[test]
fn a_jpeg_is_written() {
    let d = dir("jpeg");
    let mut bench = Bench::new();
    let src = bench.pattern("ramp:64x32");
    let w = write(&mut bench, src, &format!("{}/look.jpg", slash(&d)));
    bench.set(w, "quality", Plain::Int(75)).unwrap();
    let path = write_frame(&bench.engine, &bench.request(w, 1001.0, None)).unwrap();
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(&bytes[..2], &[0xFF, 0xD8], "a JPEG starts with its marker");
    assert!(!d.join("look.jpg.part").exists(), "nothing half-written is left");
}

#[test]
fn variables_and_frames_name_the_file() {
    let d = dir("names");
    let mut bench = Bench::new();
    bench.comp.settings.variables.insert("OUT".into(), slash(&d));
    let src = bench.pattern("ramp:16x16");
    let w = write(&mut bench, src, "@OUT/shot/v%03d.exr");
    let path = write_frame(&bench.engine, &bench.request(w, 7.0, None)).unwrap();
    assert_eq!(path, d.join("shot").join("v007.exr"));
    assert!(path.exists(), "the folder is made");
}

#[test]
fn what_cant_be_written_says_why() {
    let mut bench = Bench::new();
    let src = bench.pattern("ramp:16x16");
    let w = bench.add(WRITE, Some(src));
    let e = write_frame(&bench.engine, &bench.request(w, 1001.0, None)).unwrap_err();
    assert!(e.message.contains("no file"), "{e}");
    bench.set(w, "path", Plain::from("out.tif")).unwrap();
    let e = write_frame(&bench.engine, &bench.request(w, 1001.0, None)).unwrap_err();
    assert!(e.message.contains(".exr"), "{e}");
    let e = write_frame(&bench.engine, &bench.request(src, 1001.0, None)).unwrap_err();
    assert!(e.message.contains("not a Write"), "{e}");
}
