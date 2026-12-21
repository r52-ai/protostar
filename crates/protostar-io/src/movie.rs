// SPDX-License-Identifier: MIT OR Apache-2.0
//! Movie files, read and written by the ffmpeg on the machine (ADR 0059).
//! ProtoStar ships no codecs: it runs `ffmpeg` and `ffprobe` as programs of
//! their own and passes plain pixels through a pipe.
//!
//! - **Frames.** A movie's frames are numbered from 1, as Nuke numbers them.
//!   A movie whose frames aren't evenly spaced, as phones make, is read at
//!   its nominal rate: frame `n` is the picture showing at that moment.
//! - **Playing and jumping.** A decoder runs on from the frame it last gave,
//!   so frames in order cost one decode each; a jump starts another decoder
//!   at that frame. Decoders nobody has asked for a while are stopped, so
//!   the file isn't held.
//! - **Colour.** YUV becomes RGB by the file's own matrix, or by BT.709 (and
//!   BT.601 at standard definition) when it doesn't say. The result is still
//!   encoded for a display; [`Info::space`] says which.

use std::collections::{HashMap, VecDeque};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use crate::exr::Plane;
use crate::{IoError, Result};

mod audio;
pub use audio::{Player, Preview, Soundtrack, Track, tracks};

/// The kinds of movie read, by extension.
pub const EXTENSIONS: [&str; 11] = ["mp4", "mov", "m4v", "mkv", "webm", "avi", "mxf", "mpg", "mpeg", "ts", "mts"];
/// The demuxers those need. Naming them keeps a file that is really a
/// playlist from opening others.
const DEMUXERS: &str = "mov,matroska,webm,avi,mxf,mpeg,mpegts";
/// A decoder reads on to a frame this far ahead rather than starting again.
const READ_ON: i64 = 24;
/// Decoders kept for one movie: two Reads of it at different times.
const DECODERS: usize = 2;
/// Decoded frames kept for one movie, in bytes.
const KEPT: usize = 256 << 20;
/// How long a decoder waits to be asked again.
const IDLE: Duration = Duration::from_secs(5);

/// Whether `path` names a movie, by its extension.
#[must_use]
pub fn is_movie(path: &Path) -> bool {
    path.extension().is_some_and(|e| EXTENSIONS.iter().any(|k| e.eq_ignore_ascii_case(k)))
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---- Finding ffmpeg -----------------------------------------------------

/// The folders `ffmpeg` is looked for in, best first.
fn folders() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(p) = std::env::var_os("PROTOSTAR_FFMPEG").map(PathBuf::from) {
        out.push(if p.is_file() { p.parent().map(Path::to_path_buf).unwrap_or_default() } else { p });
    }
    out.extend(std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)));
    if let Some(path) = std::env::var_os("PATH") {
        // A relative entry would look in whatever folder this runs in.
        out.extend(std::env::split_paths(&path).filter(|p| p.is_absolute()));
    }
    // Where installers put it. A program started before the install doesn't
    // see the new PATH.
    if cfg!(windows) {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let winget = Path::new(&local).join("Microsoft/WinGet");
            out.push(winget.join("Links"));
            let inside = |d: &Path| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path());
            for package in inside(&winget.join("Packages")) {
                if package.file_name().is_some_and(|n| n.to_string_lossy().contains("FFmpeg")) {
                    out.extend(inside(&package).map(|build| build.join("bin")));
                }
            }
        }
        out.extend(std::env::home_dir().map(|h| h.join("scoop/shims")));
        out.extend(["C:/ffmpeg/bin", "C:/ProgramData/chocolatey/bin"].map(PathBuf::from));
    } else {
        out.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from));
    }
    out
}

/// Where `name`, `ffmpeg` or `ffprobe`, is. Only a find is remembered, so
/// installing it needs no restart.
fn tool(name: &'static str) -> Option<PathBuf> {
    static FOUND: Mutex<Option<HashMap<&'static str, PathBuf>>> = Mutex::new(None);
    if let Some(p) = lock(&FOUND).as_ref().and_then(|f| f.get(name)) {
        return Some(p.clone());
    }
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let at = folders().into_iter().map(|d| d.join(&file)).find(|p| p.is_file())?;
    lock(&FOUND).get_or_insert_default().insert(name, at.clone());
    Some(at)
}

/// Whether movies can be read and written on this machine.
#[must_use]
pub fn available() -> bool {
    tool("ffmpeg").is_some() && tool("ffprobe").is_some()
}

/// How to get ffmpeg here, as a sentence.
#[must_use]
pub fn how_to_install() -> &'static str {
    if cfg!(windows) {
        "Install ffmpeg by typing \"winget install ffmpeg\" in a terminal, then try again"
    } else if cfg!(target_os = "macos") {
        "Install ffmpeg with \"brew install ffmpeg\", then try again"
    } else {
        "Install ffmpeg with your package manager, then try again"
    }
}

fn command(name: &'static str, path: &Path) -> Result<Command> {
    let Some(at) = tool(name) else {
        return Err(IoError::new(path, format!("is a movie, which needs ffmpeg. {}", how_to_install())));
    };
    #[allow(unused_mut)]
    let mut c = Command::new(at);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // No console window of its own.
        c.creation_flags(0x0800_0000);
    }
    Ok(c)
}

/// `path` as ffmpeg takes a file, never as a protocol or an option.
fn file_url(path: &Path) -> std::ffi::OsString {
    let full = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut url = std::ffi::OsString::from("file:");
    url.push(full);
    url
}

/// The last of what ffmpeg said, on one line.
fn said(stderr: &str) -> String {
    let lines: Vec<&str> = stderr.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let from = lines.len().saturating_sub(2);
    if lines.is_empty() { "ffmpeg gave no reason".into() } else { lines[from..].join("; ") }
}

// ---- What a movie holds ---------------------------------------------------

/// What a movie file says of itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    /// As shown: a phone's sideways picture is already turned.
    pub width: u32,
    pub height: u32,
    pub fps: [u32; 2],
    pub frames: i64,
    /// The codec, as ffmpeg names it: `h264`, `prores`.
    pub codec: String,
    pub audio_tracks: usize,
    pub alpha: bool,
    /// More than 8 bits a value, so read in 16.
    pub deep: bool,
    /// The colour spaces it may be in, as OCIO configs name them, the best
    /// first.
    pub space: &'static str,
    /// The frames aren't evenly spaced.
    uneven: bool,
    /// A stream of packets with no index, which can't be jumped into
    /// exactly: read from its start.
    stream: bool,
    /// Seconds from the file's start to its first picture.
    late: f64,
    matrix: Option<&'static str>,
    range: Option<&'static str>,
}

impl Info {
    fn channels(&self) -> usize {
        if self.alpha { 4 } else { 3 }
    }

    fn bytes(&self) -> usize {
        self.width as usize * self.height as usize * self.channels() * if self.deep { 2 } else { 1 }
    }

    fn rate(&self) -> f64 {
        ratio(self.fps)
    }
}

fn ratio([n, d]: [u32; 2]) -> f64 {
    f64::from(n) / f64::from(d.max(1))
}

fn rational(v: &serde_json::Value) -> Option<[u32; 2]> {
    let (n, d) = v.as_str()?.split_once('/')?;
    let r = [n.parse().ok()?, d.parse().ok()?];
    (r[0] > 0 && r[1] > 0).then_some(r)
}

fn number(v: &serde_json::Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str()?.parse().ok())
}

/// The rate film and video run at that `r` means.
fn usual(r: [u32; 2]) -> [u32; 2] {
    const RATES: [[u32; 2]; 9] =
        [[24000, 1001], [24, 1], [25, 1], [30000, 1001], [30, 1], [48, 1], [50, 1], [60000, 1001], [60, 1]];
    let near = |q: &[u32; 2]| (ratio(*q) - ratio(r)).abs() / ratio(r);
    RATES.into_iter().min_by(|a, b| near(a).total_cmp(&near(b))).filter(|q| near(q) < 0.02).unwrap_or(r)
}

fn probe(path: &Path, extra: &[&str]) -> Result<serde_json::Value> {
    probe_formats(path, extra, DEMUXERS)
}

fn probe_formats(path: &Path, extra: &[&str], formats: &str) -> Result<serde_json::Value> {
    let out = command("ffprobe", path)?
        .args(["-v", "error", "-protocol_whitelist", "file", "-format_whitelist", formats])
        .args(["-of", "json", "-show_streams", "-show_format"])
        .args(extra)
        .arg(file_url(path))
        .stdin(Stdio::null())
        .output()
        .map_err(|e| IoError::new(path, format!("can't start ffprobe: {e}")))?;
    if !out.status.success() {
        let why = said(&String::from_utf8_lossy(&out.stderr));
        return Err(IoError::new(path, format!("can't be read as a movie: {why}")));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| IoError::new(path, format!("can't be read as a movie: {e}")))
}

fn describe(path: &Path) -> Result<Info> {
    let json = probe(path, &[])?;
    let streams = json["streams"].as_array().map_or(&[][..], Vec::as_slice);
    let s = streams
        .iter()
        .find(|s| {
            s["codec_type"] == "video"
                && s["disposition"]["attached_pic"] != 1
                && s["disposition"]["timed_thumbnails"] != 1
                && s["disposition"]["still_image"] != 1
        })
        .ok_or_else(|| IoError::new(path, "has no picture in it"))?;
    let text = |k: &str| s[k].as_str().unwrap_or_default();
    let size = |k: &str| s[k].as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0);
    let (Some(mut width), Some(mut height)) = (size("width"), size("height")) else {
        return Err(IoError::new(path, "has no picture in it"));
    };
    let turned = s["side_data_list"].as_array().into_iter().flatten().find_map(|d| d["rotation"].as_f64());
    if turned.is_some_and(|t| (t / 90.0).round() as i64 % 2 != 0) {
        (width, height) = (height, width);
    }
    let (real, mean) = (rational(&s["r_frame_rate"]), rational(&s["avg_frame_rate"]));
    let (fps, uneven) = match (real, mean) {
        // Interlaced video counts fields, and some phones count ticks.
        (Some(r), Some(m)) if ratio(r) > 1.9 * ratio(m) => (usual(m), true),
        (Some(r), Some(m)) => (r, (ratio(r) / ratio(m) - 1.0).abs() > 1e-4),
        (r, m) => (r.or(m).unwrap_or([24, 1]), false),
    };
    let duration = number(&s["duration"]).or_else(|| number(&json["format"]["duration"]));
    let by_time = duration.map(|d| (d * ratio(fps)).round() as i64);
    let counted = match number(&s["nb_frames"]).filter(|n| *n >= 1.0) {
        Some(n) => Some(n as i64),
        None => number(&probe(path, &["-select_streams", "V:0", "-count_packets"])?["streams"][0]["nb_read_packets"])
            .map(|n| n as i64),
    };
    let frames = match (counted, by_time) {
        (_, Some(t)) if uneven => t,
        // A trimmed movie holds frames it doesn't show.
        (Some(n), Some(t)) if number(&s["duration"]).is_some() => n.min(t),
        (n, t) => n.or(t).unwrap_or(0),
    };
    if frames < 1 {
        return Err(IoError::new(path, "has no frames in it"));
    }
    let pix = text("pix_fmt");
    let alpha = ["yuva", "rgba", "bgra", "argb", "abgr", "gbrap", "ya8", "ya16", "ayuv", "vuya"]
        .iter()
        .any(|p| pix.starts_with(p));
    let deep = ["9", "10", "12", "14", "16", "48", "64"].iter().any(|b| {
        let p = pix.trim_end_matches("le").trim_end_matches("be");
        p.ends_with(b) && !matches!(p, "nv16" | "nv12" | "yuv410" | "yuvj410")
    }) || number(&s["bits_per_raw_sample"]).is_some_and(|b| b > 8.0);
    let rgb = ["rgb", "bgr", "gbr", "argb", "abgr", "pal8"].iter().any(|p| pix.starts_with(p));
    let matrix = (!rgb).then(|| match text("color_space") {
        "bt2020nc" | "bt2020c" => "bt2020",
        "smpte170m" | "bt470bg" | "fcc" => "smpte170m",
        "bt709" => "bt709",
        _ if width.min(height) <= 576 && width.max(height) <= 1024 => "smpte170m",
        _ => "bt709",
    });
    let space = match text("color_transfer") {
        "iec61966-2-1" => "sRGB - Display",
        "smpte2084" => "Rec.2100-PQ - Display",
        "arib-std-b67" => "Rec.2100-HLG - Display",
        _ if rgb => "sRGB - Display",
        _ => "Rec.1886 Rec.709 - Display",
    };
    let start = number(&s["start_time"]).unwrap_or(0.0) - number(&json["format"]["start_time"]).unwrap_or(0.0);
    Ok(Info {
        width,
        height,
        fps,
        frames,
        codec: text("codec_name").to_owned(),
        audio_tracks: streams.iter().filter(|s| s["codec_type"] == "audio").count(),
        alpha,
        deep,
        space,
        uneven,
        stream: path
            .extension()
            .is_some_and(|e| ["ts", "mts", "mpg", "mpeg"].iter().any(|k| e.eq_ignore_ascii_case(k))),
        late: start.max(0.0),
        matrix,
        range: match text("color_range") {
            "tv" => Some("limited"),
            "pc" => Some("full"),
            _ => None,
        },
    })
}

// ---- Reading --------------------------------------------------------------

/// An ffmpeg giving frames in order.
struct Decoder {
    child: Child,
    out: ChildStdout,
    /// What it complains of, read as it goes so it never waits on us.
    log: Option<JoinHandle<String>>,
    /// The frame it gives next.
    next: i64,
    used: Instant,
}

impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

type Raw = Arc<Vec<u8>>;

#[derive(Default)]
struct Reading {
    decoders: Vec<Decoder>,
    /// The frames decoded last, the latest at the back.
    kept: VecDeque<(i64, Raw)>,
}

/// A movie file, open for reading.
pub struct Movie {
    pub path: PathBuf,
    pub info: Info,
    reading: Mutex<Reading>,
}

impl std::fmt::Debug for Movie {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Movie").field("path", &self.path).field("info", &self.info).finish_non_exhaustive()
    }
}

type Stamp = (u64, SystemTime);
type Opened = HashMap<PathBuf, (Stamp, Arc<Movie>)>;
static OPEN: LazyLock<Mutex<Opened>> = LazyLock::new(Mutex::default);

impl Movie {
    /// Future opens re-probe the file. Jobs already using an Arc keep it.
    pub fn clear_cache() {
        lock(&OPEN).clear();
    }

    /// The movie at `path`, looked at once for as long as the file stays
    /// the same.
    ///
    /// # Errors
    /// When there is no such file or no ffmpeg, or ffmpeg can't read it.
    pub fn open(path: &Path) -> Result<Arc<Self>> {
        let meta = std::fs::metadata(path).map_err(|e| IoError::new(path, e.to_string()))?;
        let stamp = (meta.len(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH));
        if let Some((s, m)) = lock(&OPEN).get(path)
            && *s == stamp
        {
            return Ok(Arc::clone(m));
        }
        let info = describe(path)?;
        let m = Arc::new(Self { path: path.to_path_buf(), info, reading: Mutex::default() });
        lock(&OPEN).insert(path.to_path_buf(), (stamp, Arc::clone(&m)));
        Ok(m)
    }

    /// Starts a decoder whose first frame is `frame`.
    fn start(&self, frame: i64) -> Result<Decoder> {
        let i = &self.info;
        let frame = if i.stream { 1 } else { frame };
        let at = i.late + (frame - 1) as f64 / i.rate();
        let mut filters = Vec::new();
        let from = if i.uneven {
            // Begins early enough to know which picture is showing.
            let from = (at - 1.0).max(0.0);
            filters.push(format!("setpts=PTS+{from:.6}/TB"));
            filters.push(format!("fps=fps={}/{}:start_time={at:.6}", i.fps[0], i.fps[1]));
            from
        } else if frame <= 1 {
            0.0
        } else {
            // Half a frame early, so rounding can't skip the one wanted.
            at - 0.5 / i.rate()
        };
        if let Some(m) = i.matrix {
            let range = i.range.map(|r| format!(":in_range={r}")).unwrap_or_default();
            filters.push(format!(
                "scale=in_color_matrix={m}{range}:out_range=full:flags=bicubic+accurate_rnd+full_chroma_int+full_chroma_inp"
            ));
        }
        let pix = match (i.alpha, i.deep) {
            (false, false) => "rgb24",
            (false, true) => "rgb48le",
            (true, false) => "rgba",
            (true, true) => "rgba64le",
        };
        filters.push(format!("format={pix}"));
        let mut c = command("ffmpeg", &self.path)?;
        c.args(["-nostdin", "-hide_banner", "-loglevel", "error"]);
        c.args(["-protocol_whitelist", "file", "-format_whitelist", DEMUXERS]);
        if from > 0.0 {
            c.args(["-ss", &format!("{from:.6}")]);
        }
        c.arg("-i").arg(file_url(&self.path));
        c.args(["-map", "0:V:0", "-fps_mode", "passthrough", "-vf", &filters.join(",")]);
        c.args(["-f", "rawvideo", "-pix_fmt", pix, "pipe:1"]);
        let mut child = c
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| IoError::new(&self.path, format!("can't start ffmpeg: {e}")))?;
        let out = child.stdout.take().expect("piped");
        let log = Some(listen(&mut child));
        mind();
        Ok(Decoder { child, out, log, next: frame, used: Instant::now() })
    }

    /// Frame `frame`'s bytes, from 1, or `None` past the last one there is.
    fn raw(&self, frame: i64) -> Result<Option<Raw>> {
        let mut r = lock(&self.reading);
        if let Some((_, raw)) = r.kept.iter().find(|(f, _)| *f == frame) {
            return Ok(Some(Arc::clone(raw)));
        }
        // The decoder closest behind it, or a new one.
        let ahead = if self.info.stream { i64::MAX } else { READ_ON };
        let near = |d: &Decoder| (0..=ahead).contains(&(frame - d.next)).then_some(frame - d.next);
        let best = r.decoders.iter().enumerate().filter_map(|(i, d)| Some((near(d)?, i))).min();
        let mut d = match best {
            Some((_, i)) => r.decoders.remove(i),
            None => self.start(frame)?,
        };
        while d.next <= frame {
            let mut raw = vec![0; self.info.bytes()];
            if let Err(e) = d.out.read_exact(&mut raw) {
                let _ = d.child.wait();
                let log = d.log.take().and_then(|l| l.join().ok()).unwrap_or_default();
                if e.kind() == std::io::ErrorKind::UnexpectedEof && log.trim().is_empty() {
                    return Ok(None);
                }
                return Err(IoError::new(&self.path, format!("can't read frame {}: {}", d.next, said(&log))));
            }
            r.kept.push_back((d.next, Arc::new(raw)));
            d.next += 1;
            while r.kept.len() > 1 && r.kept.len() * self.info.bytes() > KEPT {
                r.kept.pop_front();
            }
        }
        d.used = Instant::now();
        r.decoders.push(d);
        while r.decoders.len() > DECODERS {
            r.decoders.remove(0);
        }
        Ok(r.kept.back().map(|(_, raw)| Arc::clone(raw)))
    }

    /// Frame `frame`, from 1, as planes of `R`, `G`, `B` and maybe `A`,
    /// scaled to 0..1 and still encoded for a display. Alpha is straight.
    ///
    /// # Errors
    /// When the movie has no such frame or ffmpeg can't decode it.
    pub fn frame(&self, frame: i64) -> Result<Vec<Plane>> {
        let i = &self.info;
        if !(1..=i.frames).contains(&frame) {
            return Err(IoError::new(&self.path, format!("has no frame {frame}: it runs 1 to {}", i.frames)));
        }
        // A file's count can be a frame or two over what it shows: the last
        // picture is held for those.
        let least = if frame + 3 > i.frames { (frame - 3).max(1) } else { frame };
        let mut raw = None;
        for f in (least..=frame).rev() {
            raw = self.raw(f)?;
            if raw.is_some() {
                break;
            }
        }
        let raw = raw.ok_or_else(|| IoError::new(&self.path, format!("ends before frame {frame}")))?;
        let n = i.channels();
        let deep = i.deep;
        let channel = |c: usize| -> Vec<f32> {
            if deep {
                let px = raw.chunks_exact(n * 2);
                px.map(|p| f32::from(u16::from_le_bytes([p[c * 2], p[c * 2 + 1]])) / 65535.0).collect()
            } else {
                raw.chunks_exact(n).map(|p| f32::from(p[c]) / 255.0).collect()
            }
        };
        Ok(std::thread::scope(|s| {
            let work: Vec<_> = (0..n).map(|c| s.spawn(move || channel(c))).collect();
            work.into_iter()
                .zip(["R", "G", "B", "A"])
                .map(|(w, name)| Plane { name: name.to_owned(), samples: w.join().expect("a plane") })
                .collect()
        }))
    }
}

/// Reads what a program complains of, to its end.
fn listen(child: &mut Child) -> JoinHandle<String> {
    let mut err = child.stderr.take().expect("piped");
    std::thread::spawn(move || {
        let mut all = Vec::new();
        let _ = err.read_to_end(&mut all);
        String::from_utf8_lossy(&all).into_owned()
    })
}

/// Stops decoders nobody has asked for [`IDLE`], on a thread that ends with
/// the last of them.
fn mind() {
    static MINDING: Mutex<bool> = Mutex::new(false);
    let mut on = lock(&MINDING);
    if std::mem::replace(&mut *on, true) {
        return;
    }
    std::thread::spawn(|| {
        let mut quiet = 0;
        while quiet < 2 {
            std::thread::sleep(Duration::from_secs(1));
            let movies: Vec<_> = lock(&OPEN).values().map(|(_, m)| Arc::clone(m)).collect();
            let mut left = false;
            for m in movies {
                // One being read from now is in use.
                let Ok(mut r) = m.reading.try_lock() else {
                    left = true;
                    continue;
                };
                r.decoders.retain(|d| d.used.elapsed() < IDLE);
                if r.decoders.is_empty() {
                    r.kept.clear();
                }
                left |= !r.decoders.is_empty();
            }
            quiet = if left { 0 } else { quiet + 1 };
        }
        *lock(&MINDING) = false;
    });
}

/// One frame of a movie, decoded when its pixels are first wanted.
#[derive(Debug)]
pub struct MovieFrame {
    pub movie: Arc<Movie>,
    pub frame: i64,
    planes: OnceLock<Result<Vec<Plane>>>,
}

impl MovieFrame {
    #[must_use]
    pub fn new(movie: Arc<Movie>, frame: i64) -> Self {
        Self { movie, frame, planes: OnceLock::new() }
    }

    /// # Errors
    /// As [`Movie::frame`].
    pub fn planes(&self) -> Result<&[Plane]> {
        match self.planes.get_or_init(|| self.movie.frame(self.frame)) {
            Ok(p) => Ok(p),
            Err(e) => Err(e.clone()),
        }
    }
}

// ---- Writing --------------------------------------------------------------

/// How a movie's pictures are packed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    /// Small, 8-bit, plays anywhere: to show someone.
    H264,
    /// Large, 10-bit: to work on further.
    ProRes422Hq,
    /// The same with alpha, 12-bit.
    ProRes4444,
}

impl Codec {
    /// What a movie named `path` is packed as when nobody says: H.264 in an
    /// `.mp4`, ProRes in a `.mov`.
    #[must_use]
    pub fn of_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_string_lossy().to_ascii_lowercase();
        match ext.as_str() {
            "mp4" => Some(Self::H264),
            "mov" => Some(Self::ProRes422Hq),
            _ => None,
        }
    }
}

/// How a display's colour is named in the file, so a player and a Read know
/// it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tag {
    Srgb,
    Rec1886,
    Pq,
    Hlg,
    /// Not one a movie can name.
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MovieOptions {
    pub width: u32,
    pub height: u32,
    pub fps: [u32; 2],
    pub codec: Codec,
    /// H.264: 1 to 100.
    pub quality: u8,
    pub tag: Tag,
}

/// A movie being written: frames in order, then [`MovieWriter::finish`].
/// Until then the file has another name, and dropping the writer removes it.
#[derive(Debug)]
pub struct MovieWriter {
    pub path: PathBuf,
    pub options: MovieOptions,
    part: Option<tempfile::TempPath>,
    child: Child,
    pipe: Option<ChildStdin>,
    log: Option<JoinHandle<String>>,
    frames: u64,
    audio: Option<Soundtrack>,
    youtube: bool,
}

/// The H.264 encoder this ffmpeg has, the best first; some builds leave
/// x264 out.
fn h264(path: &Path) -> Result<&'static str> {
    static FOUND: OnceLock<Option<&'static str>> = OnceLock::new();
    if let Some(Some(e)) = FOUND.get() {
        return Ok(e);
    }
    let out = command("ffmpeg", path)?
        .args(["-hide_banner", "-encoders"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| IoError::new(path, format!("can't start ffmpeg: {e}")))?;
    let list = String::from_utf8_lossy(&out.stdout).into_owned();
    let has = |n: &&str| list.lines().any(|l| l.split_whitespace().nth(1) == Some(*n));
    let own = if cfg!(windows) { "h264_mf" } else { "h264_videotoolbox" };
    FOUND
        .get_or_init(|| ["libx264", own, "libopenh264"].into_iter().find(has))
        .ok_or_else(|| IoError::new(path, "needs an H.264 encoder, which this ffmpeg doesn't have"))
}

impl MovieWriter {
    /// Starts writing a movie at `path`, an `.mp4` or a `.mov`.
    ///
    /// # Errors
    /// When there is no ffmpeg, the codec doesn't go in that kind of file,
    /// or the file can't be made.
    pub fn create(path: &Path, options: MovieOptions) -> Result<Self> {
        Self::delivery(path, options, None, false)
    }

    /// Optional independent soundtrack, anchored at the first submitted frame.
    pub fn delivery(path: &Path, options: MovieOptions, audio: Option<Soundtrack>, youtube: bool) -> Result<Self> {
        let o = options;
        let bad = |m: String| IoError::new(path, m);
        let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let muxer = match (ext.as_str(), o.codec) {
            ("mov", _) => "mov",
            ("mp4", Codec::H264) => "mp4",
            ("mp4", _) => return Err(bad("can't hold ProRes: end its name in .mov, or use H.264".into())),
            _ => return Err(bad("isn't a kind of movie that can be written: end its name in .mp4 or .mov".into())),
        };
        if youtube && (muxer != "mp4" || o.tag != Tag::Rec1886 || h264(path)? != "libx264") {
            return Err(bad("YouTube SDR requires Rec.709, MP4 and ffmpeg with libx264".into()));
        }
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| bad(format!("can't make the folder: {e}")))?;
        }
        let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let part = tempfile::Builder::new()
            .suffix(".part")
            .tempfile_in(dir)
            .map_err(|e| bad(format!("can't stage the movie: {e}")))?
            .into_temp_path();

        let mut c = command("ffmpeg", path)?;
        c.args(["-hide_banner", "-loglevel", "error", "-y"]);
        let alpha = o.codec == Codec::ProRes4444;
        let pix_in = if alpha { "rgba64le" } else { "rgb48le" };
        c.args(["-f", "rawvideo", "-pix_fmt", pix_in, "-video_size", &format!("{}x{}", o.width, o.height)]);
        c.args(["-framerate", &format!("{}/{}", o.fps[0], o.fps[1]), "-i", "pipe:0"]);
        // YUV 4:2:0 and 4:2:2 need an even size.
        let matrix = match o.tag {
            Tag::Pq | Tag::Hlg => "bt2020",
            _ => "bt709",
        };
        let (primaries, transfer) = match o.tag {
            Tag::Srgb => ("bt709", "iec61966-2-1"),
            Tag::Rec1886 => ("bt709", "bt709"),
            Tag::Pq => ("bt2020", "smpte2084"),
            Tag::Hlg => ("bt2020", "arib-std-b67"),
            Tag::Unknown => ("unknown", "unknown"),
        };
        let space = if matrix == "bt2020" { "bt2020nc" } else { "bt709" };
        let pix = match o.codec {
            Codec::H264 => "yuv420p",
            Codec::ProRes422Hq => "yuv422p10le",
            Codec::ProRes4444 => "yuva444p10le",
        };
        let flags = "flags=bicubic+accurate_rnd+full_chroma_int";
        c.args([
            "-vf",
            &format!(
                "crop=trunc(iw/2)*2:trunc(ih/2)*2,scale=out_color_matrix={matrix}:out_range=limited:{flags},\
                 format={pix},setparams=range=limited:color_primaries={primaries}:color_trc={transfer}:colorspace={space}"
            ),
        ]);
        let q = f64::from(o.quality.clamp(1, 100));
        match o.codec {
            Codec::H264 => {
                let name = h264(path)?;
                c.args(["-c:v", name]);
                match name {
                    "libx264" if youtube => {
                        let gop = (ratio(o.fps) / 2.0).round().max(1.0);
                        c.args([
                            "-profile:v",
                            "high",
                            "-g",
                            &gop.to_string(),
                            "-bf",
                            "2",
                            "-b:v",
                            &format!("{}k", sdr_kbps(o.width, o.height, o.fps)),
                        ])
                    }
                    // 90 is CRF 16, which the eye can't tell from the comp.
                    "libx264" => c.args(["-preset", "medium", "-crf", &format!("{:.1}", 12.0 + (100.0 - q) * 0.4)]),
                    "h264_mf" => c.args(["-rate_control", "quality", "-quality", &format!("{q:.0}")]),
                    "h264_videotoolbox" => c.args(["-q:v", &format!("{q:.0}")]),
                    _ => {
                        let per_second = f64::from(o.width) * f64::from(o.height) * ratio(o.fps);
                        c.args(["-b:v", &format!("{:.0}", per_second * 0.002 * q)])
                    }
                };
            }
            Codec::ProRes422Hq => {
                c.args(["-c:v", "prores_ks", "-profile:v", "3", "-vendor", "apl0"]);
            }
            Codec::ProRes4444 => {
                c.args(["-c:v", "prores_ks", "-profile:v", "4", "-alpha_bits", "16", "-vendor", "apl0"]);
            }
        }
        c.args(["-color_primaries", primaries, "-color_trc", transfer, "-colorspace", space, "-color_range", "tv"]);
        c.args(["-movflags", "+faststart+write_colr", "-f", muxer]).arg(file_url(&part));
        let mut child = c
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| bad(format!("can't start ffmpeg: {e}")))?;
        let pipe = child.stdin.take();
        let log = Some(listen(&mut child));
        Ok(Self { path: path.to_path_buf(), options, part: Some(part), child, pipe, log, frames: 0, audio, youtube })
    }

    /// Why ffmpeg stopped.
    fn failed(&mut self) -> IoError {
        self.pipe = None;
        let _ = self.child.wait();
        let log = self.log.take().and_then(|l| l.join().ok()).unwrap_or_default();
        IoError::new(&self.path, format!("can't write the movie: {}", said(&log)))
    }

    /// Adds a frame: `width` × `height` pixels from the top row, clamped to
    /// 0..1. Alpha, for ProRes 4444, is straight.
    ///
    /// # Errors
    /// When the size isn't the movie's or ffmpeg has stopped.
    pub fn frame(&mut self, px: &[[f32; 4]]) -> Result<()> {
        let (w, h) = (self.options.width, self.options.height);
        if px.len() != w as usize * h as usize {
            return Err(IoError::new(&self.path, format!("is {w} × {h}, and a frame of it is another size")));
        }
        let n = if self.options.codec == Codec::ProRes4444 { 4 } else { 3 };
        let mut data = Vec::with_capacity(px.len() * n * 2);
        for p in px {
            for v in &p[..n] {
                let v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
                data.extend_from_slice(&((v * 65535.0).round() as u16).to_le_bytes());
            }
        }
        let sent = self.pipe.as_mut().is_some_and(|p| p.write_all(&data).is_ok());
        if !sent {
            return Err(self.failed());
        }
        self.frames += 1;
        Ok(())
    }

    /// Ends the movie and gives it its name. A movie already there is
    /// replaced only now.
    ///
    /// # Errors
    /// When ffmpeg couldn't finish it, or the file there is in use.
    pub fn finish(mut self) -> Result<PathBuf> {
        self.pipe = None;
        if !self.child.wait().is_ok_and(|s| s.success()) {
            return Err(self.failed());
        }
        // This encoder writes exactly one video stream and one packet per
        // submitted frame. Inspect the staged file before replacing a good take.
        let mut part = self.part.take().expect("unfinished movie");
        if let Some(sound) = &self.audio {
            part = sound.mux(&part, &self.path, self.options.fps, self.frames)?;
        }
        let meta = probe(&part, &["-count_packets"])?;
        let streams = meta["streams"].as_array().map_or(&[][..], Vec::as_slice);
        let video = &meta["streams"][0];
        let codec = if self.options.codec == Codec::H264 { "h264" } else { "prores" };
        let (w, h) = (self.options.width & !1, self.options.height & !1);
        let alpha = video["pix_fmt"].as_str().is_some_and(|f| f.starts_with("yuva"));
        let seconds = self.frames as f64 / ratio(self.options.fps);
        let audio = &meta["streams"][1];
        if streams.len() != 1 + usize::from(self.audio.is_some())
            || (self.audio.is_some() && !audio::verified(audio, seconds))
            || (self.youtube
                && (video["profile"] != "High"
                    || video["pix_fmt"] != "yuv420p"
                    || video["color_space"] != "bt709"
                    || video["color_transfer"] != "bt709"
                    || video["color_primaries"] != "bt709"
                    || video["field_order"] != "progressive"))
            || number(&video["duration"]).is_none_or(|t| (t - seconds).abs() > 0.002)
            || video["codec_type"] != "video"
            || video["codec_name"] != codec
            || video["width"] != w
            || video["height"] != h
            || alpha != (self.options.codec == Codec::ProRes4444)
            || video["nb_read_packets"].as_str().and_then(|v| v.parse::<u64>().ok()) != Some(self.frames)
        {
            return Err(IoError::new(
                &self.path,
                format!(
                    "movie verification failed. Expected {} frames of {w} x {h} {codec} video and {} audio streams",
                    self.frames,
                    usize::from(self.audio.is_some())
                ),
            ));
        }
        // This program may be reading the movie it replaces.
        if let Some((_, m)) = lock(&OPEN).remove(&self.path) {
            lock(&m.reading).decoders.clear();
        }
        part.persist(&self.path)
            .map_err(|e| IoError::new(&self.path, format!("can't replace the movie there: {}", e.error)))?;
        Ok(self.path.clone())
    }
}

/// SDR upload targets for landscape and portrait, in kilobits per second.
#[must_use]
pub fn sdr_kbps(width: u32, height: u32, fps: [u32; 2]) -> u32 {
    let [standard, high] = match width.min(height) {
        0..=360 => [1000, 1500],
        361..=480 => [2500, 4000],
        481..=720 => [5000, 7500],
        721..=1080 => [8000, 12000],
        1081..=1440 => [16000, 24000],
        1441..=2160 => [40000, 60000],
        _ => [120000, 180000],
    };
    if ratio(fps) > 40.0 { high } else { standard }
}

impl Drop for MovieWriter {
    fn drop(&mut self) {
        if self.part.is_some() {
            self.pipe = None;
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
