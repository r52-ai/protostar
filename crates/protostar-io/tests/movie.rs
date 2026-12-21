// SPDX-License-Identifier: MIT OR Apache-2.0
//! Movies through the ffmpeg on the machine. Without one these tests say so
//! and pass.

use std::path::{Path, PathBuf};
use std::process::Command;

use protostar_io::image::ImageFile;
use protostar_io::movie::{Codec, Movie, MovieOptions, MovieWriter, Tag, available};
use protostar_io::sequence::Sequence;

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Option<Self> {
        if !available() {
            eprintln!("skipped: there is no ffmpeg here");
            return None;
        }
        let d = std::env::temp_dir().join(format!("protostar-movie-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Some(Self(d))
    }

    fn at(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const W: u32 = 64;
const H: u32 = 48;

fn options(codec: Codec) -> MovieOptions {
    MovieOptions { width: W, height: H, fps: [24, 1], codec, quality: 100, tag: Tag::Srgb }
}

/// Frame `f`'s grey: no two of sixty alike.
fn grey(f: i64) -> f32 {
    0.1 + f as f32 * 0.013
}

fn write(path: &Path, frames: i64, o: MovieOptions) {
    let mut w = MovieWriter::create(path, o).unwrap();
    for f in 1..=frames {
        w.frame(&vec![[grey(f), grey(f), grey(f), 1.0]; (o.width * o.height) as usize]).unwrap();
    }
    w.finish().unwrap();
}

/// Which frame a movie gave for `f`, by its grey.
fn which(m: &Movie, f: i64) -> i64 {
    let v = m.frame(f).unwrap()[1].samples[(W * H / 2 + W / 2) as usize];
    ((v - 0.1) / 0.013).round() as i64
}

fn ffmpeg(args: &[&str], from: &Path, to: &Path) -> bool {
    let mut c = Command::new("ffmpeg");
    // `@before` arguments go ahead of the input.
    let (before, after): (Vec<&str>, Vec<&str>) = args.iter().partition(|a| a.starts_with('@'));
    c.args(["-v", "error", "-y"]);
    c.args(before.iter().flat_map(|a| a[1..].split(' '))).arg("-i").arg(from).args(after).arg(to);
    c.status().is_ok_and(|s| s.success())
}

#[test]
fn any_frame_in_any_order_is_the_one_asked_for() {
    let Some(d) = Dir::new("order") else { return };
    for (name, codec) in [("a.mp4", Codec::H264), ("a.mov", Codec::ProRes422Hq)] {
        let p = d.at(name);
        write(&p, 60, options(codec));
        let m = Movie::open(&p).unwrap();
        assert_eq!((m.info.width, m.info.height, m.info.fps, m.info.frames), (W, H, [24, 1], 60), "{name}");
        for f in (1..=60).chain([60, 1, 37, 38, 36, 59, 2, 30, 12, 60, 25]) {
            assert_eq!(which(&m, f), f, "{name}");
        }
        assert!(m.frame(0).unwrap_err().message.contains("runs 1 to 60"));
        assert!(m.frame(61).is_err());
        assert_eq!(Sequence::parse(&p).frames().unwrap(), (1..=60).collect::<Vec<_>>());
    }
}

#[test]
fn sound_keeps_stream_delay_and_adds_timeline_delay_once() {
    use protostar_io::movie::Soundtrack;
    let Some(d) = Dir::new("audio-delay") else { return };
    let path = d.at("late.mov");
    assert!(
        Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=s=64x48:d=1:r=25",
                "-itsoffset",
                "0.2",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=1000:duration=0.4:sample_rate=48000",
                "-c:v",
                "mpeg4",
                "-c:a",
                "pcm_s16le"
            ])
            .arg(&path)
            .status()
            .unwrap()
            .success()
    );
    let mut track = Soundtrack { path, stream: 1, trim: 0, offset: 5 };
    // 20 ms per peak. There are 200 ms of source delay and 200 ms of placement.
    let peaks = track.preview([25, 1], 25).unwrap().peaks();
    assert_eq!(peaks.len(), 50);
    assert!(peaks[..20].iter().all(|&p| p == 0.0));
    assert!(peaks[20..40].iter().all(|&p| p > 0.01));
    assert!(peaks[40..].iter().all(|&p| p == 0.0));
    track.trim = 5;
    track.offset = -5;
    let peaks = track.preview([25, 1], 25).unwrap().peaks();
    assert!(peaks[..10].iter().all(|&p| p > 0.01));
    assert!(peaks[10..].iter().all(|&p| p == 0.0));
}

#[test]
fn other_containers_and_rates_seek_to_the_frame_too() {
    let Some(d) = Dir::new("kinds") else { return };
    let mut o = options(Codec::H264);
    o.fps = [30000, 1001];
    let a = d.at("a.mp4");
    write(&a, 60, o);
    for name in ["b.mkv", "b.ts"] {
        let b = d.at(name);
        assert!(ffmpeg(&["-c", "copy"], &a, &b));
        let m = Movie::open(&b).unwrap();
        assert_eq!((m.info.frames, m.info.fps), (60, [30000, 1001]), "{name}");
        for f in [1, 2, 41, 17, 60, 59, 33] {
            assert_eq!(which(&m, f), f, "{name}");
        }
    }
    // Trimmed without being made again: the movie holds frames it doesn't show.
    let t = d.at("trimmed.mp4");
    assert!(ffmpeg(&["@-ss 0.5005", "-c", "copy"], &a, &t));
    let m = Movie::open(&t).unwrap();
    let first = which(&m, 1);
    for f in [1, 5, 20, 3, m.info.frames] {
        assert_eq!(which(&m, f), first + f - 1, "trimmed, frame {f} of {}", m.info.frames);
    }
}

#[test]
fn a_phones_uneven_frames_keep_their_moments() {
    let Some(d) = Dir::new("uneven") else { return };
    let (a, b) = (d.at("a.mp4"), d.at("b.mp4"));
    write(&a, 60, options(Codec::H264));
    // Every seventh frame isn't there: the one before it stays on screen.
    assert!(ffmpeg(&["-vf", "select=not(eq(mod(n\\,7)\\,3))", "-fps_mode", "vfr", "-crf", "5"], &a, &b));
    let m = Movie::open(&b).unwrap();
    // The sixtieth is one of those.
    assert_eq!((m.info.fps, m.info.frames), ([24, 1], 59));
    let shown = |f: i64| if (f - 1) % 7 == 3 { f - 1 } else { f };
    for f in (1..=59).chain([11, 46, 4, 59, 32, 2]) {
        assert_eq!(which(&m, f), shown(f), "frame {f}");
    }
}

#[test]
fn a_sideways_phone_picture_is_turned() {
    let Some(d) = Dir::new("turned") else { return };
    let (a, b) = (d.at("a.mp4"), d.at("b.mp4"));
    write(&a, 3, options(Codec::H264));
    assert!(ffmpeg(&["@-display_rotation 90", "-c", "copy"], &a, &b));
    let m = Movie::open(&b).unwrap();
    assert_eq!((m.info.width, m.info.height), (H, W));
    assert_eq!(m.frame(2).unwrap()[0].samples.len(), (W * H) as usize);
}

#[test]
fn colours_come_back_as_they_were_written() {
    let Some(d) = Dir::new("colour") else { return };
    let colours =
        [[0.8, 0.1, 0.1], [0.1, 0.7, 0.2], [0.15, 0.2, 0.9], [1.0, 1.0, 1.0], [0.0, 0.0, 0.0], [0.5, 0.5, 0.5]];
    // HD and SD: the matrix is the file's own, not guessed from its size.
    for (w, h) in [(1280, 720), (64, 48)] {
        for (name, codec) in [("a.mp4", Codec::H264), ("a.mov", Codec::ProRes422Hq), ("b.mov", Codec::ProRes4444)] {
            let p = d.at(name);
            let mut writer = MovieWriter::create(&p, MovieOptions { width: w, height: h, ..options(codec) }).unwrap();
            for [r, g, b] in colours {
                writer.frame(&vec![[r, g, b, 0.25]; (w * h) as usize]).unwrap();
            }
            writer.finish().unwrap();
            for (f, want) in (1..).zip(colours) {
                let file = ImageFile::open_at(&p, f).unwrap();
                let part = &file.parts().unwrap()[0];
                assert_eq!(part.text[0].1, "sRGB - Display", "{name}");
                let (planes, rows) = file.decode_rows(0, 10, 12).unwrap();
                assert_eq!(rows, 10..12);
                for (c, want) in want.iter().enumerate() {
                    let got = planes[c].samples[30];
                    assert!((got - want).abs() < 0.012, "{name} {w}: frame {f} channel {c}: {got} for {want}");
                }
                assert_eq!(file.straight_alpha(), codec == Codec::ProRes4444);
                if codec == Codec::ProRes4444 {
                    assert!((planes[3].samples[30] - 0.25).abs() < 0.002, "alpha {}", planes[3].samples[30]);
                }
            }
        }
    }
}

#[test]
fn a_movie_is_there_only_when_it_is_whole() {
    let Some(d) = Dir::new("whole") else { return };
    let p = d.at("out/a.mp4");
    write(&p, 5, options(Codec::H264));
    let m = Movie::open(&p).unwrap();
    assert_eq!(which(&m, 3), 3);
    let mut w = MovieWriter::create(&p, options(Codec::H264)).unwrap();
    w.frame(&vec![[0.5; 4]; (W * H) as usize]).unwrap();
    assert!(w.frame(&[[0.5; 4]; 3]).is_err(), "a frame of another size");
    drop(w);
    assert_eq!(Movie::open(&p).unwrap().info.frames, 5, "what was there stays");
    assert_eq!(std::fs::read_dir(d.at("out")).unwrap().count(), 1, "nothing left behind");
    // Replaced while it was just read from.
    assert_eq!(which(&m, 2), 2);
    write(&p, 8, options(Codec::H264));
    assert_eq!(Movie::open(&p).unwrap().info.frames, 8);
}

#[test]
fn what_is_no_movie_says_so() {
    let Some(d) = Dir::new("bad") else { return };
    let p = d.at("a.mp4");
    std::fs::write(&p, b"not a movie").unwrap();
    assert!(Movie::open(&p).unwrap_err().message.contains("can't be read as a movie"));
    // A playlist by another name opens nothing.
    std::fs::write(&p, b"#EXTM3U\n#EXTINF:1,\nother.ts\n#EXT-X-ENDLIST\n").unwrap();
    assert!(Movie::open(&p).is_err());
    let e = MovieWriter::create(&d.at("b.mp4"), options(Codec::ProRes4444)).unwrap_err();
    assert!(e.message.contains(".mov"), "{e}");
    let e = MovieWriter::create(&d.at("b.avi"), options(Codec::H264)).unwrap_err();
    assert!(e.message.contains(".mp4 or .mov"), "{e}");
}
