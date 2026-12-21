// SPDX-License-Identifier: MIT OR Apache-2.0
//! One chosen stream at normal speed. The movie still owns the duration.
//! Source PTS is relative to the first picture, or sample zero for WAV.
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use super::{IoError, Result, command, file_url, number, probe_formats, rational, said};

const FORMATS: &str = "mov,matroska,webm,avi,mxf,mpeg,mpegts,wav";
const RATE: i128 = 48000;

#[derive(Clone, Debug)]
pub struct Track {
    pub codec: String,
    pub channels: u64,
    pub rate: u64,
    pub language: String,
    pub picture_rate: Option<[u32; 2]>,
    pub variable: bool,
    origin: f64,
    start: f64,
    end: Option<f64>,
}

/// In ffmpeg's audio-only stream order. Skip cover pictures when finding time zero.
pub fn tracks(path: &Path) -> Result<Vec<Track>> {
    let doc = probe_formats(path, &[], FORMATS)?;
    let streams = doc["streams"].as_array().map_or(&[][..], Vec::as_slice);
    let picture = streams.iter().find(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"] != 1);
    let origin =
        picture.and_then(|s| number(&s["start_time"])).or_else(|| number(&doc["format"]["start_time"])).unwrap_or(0.0);
    let picture_rate = picture.and_then(|s| rational(&s["r_frame_rate"]));
    let mean = picture.and_then(|s| rational(&s["avg_frame_rate"]));
    let variable = picture_rate.zip(mean).is_some_and(|(r, m)| (super::ratio(r) / super::ratio(m) - 1.0).abs() > 1e-4);
    Ok(streams
        .iter()
        .filter(|s| s["codec_type"] == "audio")
        .map(|s| {
            let start = number(&s["start_time"]).unwrap_or(origin) - origin;
            Track {
                codec: s["codec_name"].as_str().unwrap_or("?").to_owned(),
                channels: s["channels"].as_u64().unwrap_or_default(),
                rate: number(&s["sample_rate"]).unwrap_or_default() as u64,
                language: s["tags"]["language"].as_str().unwrap_or_default().to_owned(),
                origin,
                start,
                picture_rate,
                variable,
                end: number(&s["duration"]).map(|d| start + d),
            }
        })
        .collect())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Soundtrack {
    pub path: PathBuf,
    /// One-based, as displayed in Write.
    pub stream: u32,
    /// Frames to skip at the start of the original material.
    pub trim: i64,
    /// First audible event frame relative to the requested render start.
    pub offset: i64,
}

fn samples(frames: i128, [n, d]: [u32; 2]) -> Option<i64> {
    if n == 0 || d == 0 || frames < 0 {
        return None;
    }
    i64::try_from((frames * RATE * i128::from(d) + i128::from(n) / 2) / i128::from(n)).ok()
}

impl Soundtrack {
    fn filter(&self, fps: [u32; 2], frames: u64) -> Result<String> {
        let bad = |m: &str| IoError::new(&self.path, m);
        let all = tracks(&self.path)?;
        let track = all.get(self.stream.wrapping_sub(1) as usize).ok_or_else(|| {
            bad(&format!(
                "audio track {} is unavailable ({} found). Choose another source or mute audio.",
                self.stream,
                all.len()
            ))
        })?;
        let count = |f| samples(f, fps).ok_or_else(|| bad("invalid audio time or frame rate"));
        let offset = i128::from(self.offset);
        let length = count(i128::from(frames))?;
        let delay = count(offset.max(0))?;
        let skip = count(i128::from(self.trim) + (-offset).max(0))?;
        let end = skip.checked_add(length - delay).ok_or_else(|| bad("invalid audio range"))?;
        if self.trim < 0
            || delay >= length
            || track.end.is_some_and(|t| t <= skip as f64 / RATE as f64)
            || track.start >= end as f64 / RATE as f64
        {
            return Err(bad("the soundtrack does not overlap this render. Adjust trim or offset, or mute audio."));
        }
        // -copyts keeps the input clock. Correct timestamp gaps before cutting.
        // Trim precedes placement, so a positive delay never restores trimmed samples.
        Ok(format!(
            "asetpts=PTS-({:.9})/TB,aresample=48000:async=1:first_pts=0,atrim=start_sample={skip}:end_sample={end},asetpts=PTS-STARTPTS,adelay={delay}S:all=1,apad=whole_len={length},atrim=end_sample={length}",
            track.origin
        ))
    }

    pub fn check(&self, fps: [u32; 2], frames: u64) -> Result<()> {
        self.filter(fps, frames).map(drop)
    }

    fn input(&self, c: &mut Command) {
        c.args(["-protocol_whitelist", "file", "-format_whitelist", FORMATS, "-i"]).arg(file_url(&self.path));
    }

    /// Remux into a second sibling. Video is copied byte for byte, never re-encoded.
    pub(super) fn mux(&self, video: &Path, target: &Path, fps: [u32; 2], frames: u64) -> Result<tempfile::TempPath> {
        let filter = self.filter(fps, frames)?;
        let part = tempfile::Builder::new()
            .suffix(".part")
            .tempfile_in(video.parent().unwrap_or(Path::new(".")))
            .map_err(|e| IoError::new(target, format!("can't stage sound: {e}")))?
            .into_temp_path();
        let format = if target.extension().is_some_and(|e| e.eq_ignore_ascii_case("mov")) { "mov" } else { "mp4" };
        let mut c = command("ffmpeg", target)?;
        c.args(["-v", "error", "-xerror", "-y", "-copyts", "-i"]).arg(file_url(video));
        self.input(&mut c);
        let out = c
            .args([
                "-map",
                "0:v:0",
                "-map",
                &format!("1:a:{}", self.stream - 1),
                "-map_metadata",
                "-1",
                "-map_chapters",
                "-1",
                "-c:v",
                "copy",
                "-af",
                &filter,
                "-c:a",
                "aac",
                "-profile:a",
                "aac_low",
                "-b:a",
                "384k",
                "-ar",
                "48000",
                "-ac",
                "2",
                "-movflags",
                "+faststart+write_colr",
                "-f",
                format,
            ])
            .arg(file_url(&part))
            .stdin(Stdio::null())
            .output()
            .map_err(|e| IoError::new(target, e.to_string()))?;
        if !out.status.success() {
            return Err(IoError::new(
                &self.path,
                format!("audio failed: {}", said(&String::from_utf8_lossy(&out.stderr))),
            ));
        }
        Ok(part)
    }

    /// Short, bounded audition of the same source window used by export.
    pub fn preview(&self, fps: [u32; 2], frames: u64) -> Result<Preview> {
        let frames = frames.min((super::ratio(fps) * 10.0).ceil() as u64);
        let filter = self.filter(fps, frames)?;
        let mut c = command("ffmpeg", &self.path)?;
        c.args(["-v", "error", "-xerror", "-copyts"]);
        self.input(&mut c);
        let out = c
            .args([
                "-map",
                &format!("0:a:{}", self.stream - 1),
                "-af",
                &filter,
                "-ac",
                "2",
                "-ar",
                "48000",
                "-f",
                "s16le",
                "pipe:1",
            ])
            .stdin(Stdio::null())
            .output()
            .map_err(|e| IoError::new(&self.path, e.to_string()))?;
        if !out.status.success() || out.stdout.is_empty() {
            return Err(IoError::new(&self.path, said(&String::from_utf8_lossy(&out.stderr))));
        }
        Ok(Preview { pcm: out.stdout })
    }
}

#[derive(Debug)]
pub struct Preview {
    pcm: Vec<u8>,
}

impl Preview {
    pub fn peaks(&self) -> Vec<f32> {
        self.pcm
            .chunks(4 * 960)
            .map(|bin| {
                bin.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|p| f32::from(i16::from_le_bytes([p[0], p[1]]).unsigned_abs()) / 32768.0)
                    .fold(0.0, f32::max)
            })
            .collect()
    }

    pub fn play(&self) -> Result<Player> {
        use std::io::Write;
        let path = Path::new("ffplay");
        let mut child = command("ffplay", path)?
            .args([
                "-v",
                "error",
                "-nodisp",
                "-autoexit",
                "-f",
                "s16le",
                "-ar",
                "48000",
                "-ch_layout",
                "stereo",
                "-i",
                "pipe:0",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| IoError::new(path, e.to_string()))?;
        let mut pipe = child.stdin.take().expect("piped");
        let data = self.pcm.clone();
        std::thread::spawn(move || {
            let _ = pipe.write_all(&data);
        });
        Ok(Player(child))
    }
}

#[derive(Debug)]
pub struct Player(Child);

impl Player {
    pub fn finished(&mut self) -> bool {
        !matches!(self.0.try_wait(), Ok(None))
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub(super) fn verified(audio: &serde_json::Value, seconds: f64) -> bool {
    audio["codec_type"] == "audio"
        && audio["codec_name"] == "aac"
        && audio["profile"] == "LC"
        && audio["sample_rate"] == "48000"
        && audio["channels"] == 2
        && number(&audio["start_time"]).is_some_and(|v| v.abs() <= 0.002)
        && number(&audio["duration"]).is_some_and(|v| (v - seconds).abs() <= 0.002)
        && number(&audio["nb_read_packets"]).is_some_and(|v| v > 0.0)
}
