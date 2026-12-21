// SPDX-License-Identifier: MIT OR Apache-2.0
//! PNG and JPEG reading: every PNG colour type and depth, JPEG, and files
//! told apart by their bytes rather than their names.

use std::path::{Path, PathBuf};

use protostar_io::exr::Sample;
use protostar_io::image::ImageFile;
use protostar_io::write::{write_jpeg, write_png};

fn dir(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join("flat").join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A PNG from raw rows, as the `png` crate writes them.
fn raw_png(
    path: &Path,
    w: u32,
    h: u32,
    colour: png::ColorType,
    depth: png::BitDepth,
    data: &[u8],
    palette: Option<&[u8]>,
) {
    let file = std::fs::File::create(path).unwrap();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    enc.set_color(colour);
    enc.set_depth(depth);
    if let Some(p) = palette {
        enc.set_palette(p.to_vec());
    }
    enc.write_header().unwrap().write_image_data(data).unwrap();
}

/// Channel names and the samples of pixel `i`.
fn pixel(file: &ImageFile, i: usize) -> (Vec<String>, Vec<f32>) {
    let parts = file.parts().unwrap();
    let h = parts[0].data_window.height() as i32;
    let (planes, rows) = file.decode_rows(0, 0, h).unwrap();
    assert_eq!(rows, 0..h);
    (planes.iter().map(|p| p.name.clone()).collect(), planes.iter().map(|p| p.samples[i]).collect())
}

#[test]
fn an_8_bit_rgba_png_reads_straight() {
    let d = dir("rgba8");
    let path = d.join("a.png");
    let px: Vec<[f32; 4]> = (0..12).map(|i| [i as f32 / 11.0, 0.5, 1.0, 0.25]).collect();
    write_png(&path, 4, 3, &px, true, false, true).unwrap();
    let file = ImageFile::open(&path).unwrap();
    assert_eq!(file.kind(), "png");
    assert!(file.straight_alpha());
    let parts = file.parts().unwrap();
    assert_eq!((parts[0].data_window.width(), parts[0].data_window.height()), (4, 3));
    assert!(parts[0].channels.iter().all(|c| c.sample == Sample::Half));
    let (names, v) = pixel(&file, 11);
    assert_eq!(names, ["R", "G", "B", "A"]);
    assert_eq!(v, [1.0, 128.0 / 255.0, 1.0, 64.0 / 255.0]);
}

#[test]
fn a_16_bit_png_keeps_its_bits() {
    let d = dir("rgb16");
    let path = d.join("a.png");
    let px = vec![[0.123_456, 0.5, 0.9, 1.0]; 6];
    write_png(&path, 3, 2, &px, false, true, false).unwrap();
    let file = ImageFile::open(&path).unwrap();
    assert!(!file.straight_alpha(), "no alpha, nothing to premultiply");
    assert!(file.parts().unwrap()[0].channels.iter().all(|c| c.sample == Sample::Float));
    let (names, v) = pixel(&file, 5);
    assert_eq!(names, ["R", "G", "B"]);
    assert!((v[0] - 0.123_456).abs() < 1.0 / 65535.0, "{v:?}");
}

#[test]
fn grey_and_palette_pngs_become_rgb() {
    let d = dir("grey");
    let grey = d.join("grey.png");
    raw_png(&grey, 2, 1, png::ColorType::Grayscale, png::BitDepth::Eight, &[0, 51], None);
    let (names, v) = pixel(&ImageFile::open(&grey).unwrap(), 1);
    assert_eq!((names.len(), v), (3, vec![0.2, 0.2, 0.2]));

    let grey_alpha = d.join("ga.png");
    raw_png(&grey_alpha, 1, 1, png::ColorType::GrayscaleAlpha, png::BitDepth::Eight, &[255, 102], None);
    let file = ImageFile::open(&grey_alpha).unwrap();
    assert!(file.straight_alpha());
    assert_eq!(pixel(&file, 0).1, [1.0, 1.0, 1.0, 0.4]);

    let palette = d.join("palette.png");
    raw_png(&palette, 2, 1, png::ColorType::Indexed, png::BitDepth::Eight, &[1, 0], Some(&[0, 0, 0, 255, 0, 51]));
    assert_eq!(pixel(&ImageFile::open(&palette).unwrap(), 0).1, [1.0, 0.0, 0.2]);
}

#[test]
fn a_jpeg_reads_as_rgb() {
    let d = dir("jpeg");
    let path = d.join("a.jpg");
    let px = vec![[0.2, 0.5, 0.8, 1.0]; 16 * 8];
    write_jpeg(&path, 16, 8, &px, 100).unwrap();
    let file = ImageFile::open(&path).unwrap();
    assert_eq!(file.kind(), "jpeg");
    let (names, v) = pixel(&file, 37);
    assert_eq!(names, ["R", "G", "B"]);
    for (got, want) in v.iter().zip([0.2, 0.5, 0.8]) {
        assert!((got - want).abs() < 3.0 / 255.0, "{v:?}");
    }
}

#[test]
fn the_bytes_say_what_a_file_is() {
    let d = dir("sniff");
    let path = d.join("really-a-png.exr");
    write_png(&path, 1, 1, &[[1.0, 0.0, 0.0, 1.0]], false, false, false).unwrap();
    assert_eq!(ImageFile::open(&path).unwrap().kind(), "png");
    let text = d.join("notes.png");
    std::fs::write(&text, "not an image").unwrap();
    let e = ImageFile::open(&text).unwrap_err();
    assert!(e.message.contains("isn't an EXR, PNG, JPEG or movie"), "{e}");
    let broken = d.join("broken.png");
    std::fs::write(&broken, b"\x89PNG\r\n\x1a\nrubbish").unwrap();
    assert!(ImageFile::open(&broken).unwrap_err().message.contains("can't decode the PNG"));
}

#[test]
fn rows_outside_the_image_are_left_out() {
    let d = dir("rows");
    let path = d.join("a.png");
    write_png(&path, 2, 4, &[[0.5, 0.5, 0.5, 1.0]; 8], false, false, false).unwrap();
    let file = ImageFile::open(&path).unwrap();
    let (planes, rows) = file.decode_rows(0, 2, 256).unwrap();
    assert_eq!((rows, planes[0].samples.len()), (2..4, 4));
    let (planes, rows) = file.decode_rows(0, -256, 0).unwrap();
    assert_eq!((rows.is_empty(), planes[0].samples.len()), (true, 0));
}
