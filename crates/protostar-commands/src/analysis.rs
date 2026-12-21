// SPDX-License-Identifier: MIT OR Apache-2.0
//! The analysis functions a recipe's `first_pass` may call
//! (recipe-format.md, Analysis functions). Each measures the footage
//! connected to a slot, over frames spread across the comp's range, and
//! returns numbers. They are built in; a recipe can't add one.
//!
//! `screen_colour`, `screen_evenness`, `noise_level`, `black_point` and
//! `white_point` look at pixels. `frame_range` and `layers` ask what the
//! footage is, and read none.

use std::collections::HashMap;

use crate::first_pass::Val;

/// What an analysis function is asked besides the slot.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Ask {
    /// How many frames to measure.
    Frames(usize),
    /// `layers`' word, or which end `frame_range` gives.
    Word(String),
}

impl Ask {
    /// The arguments of a call to `f`: the slot, and what is asked of it.
    ///
    /// # Errors
    /// Saying how `f` is called.
    pub fn of(f: &str, args: &[Val]) -> Result<(String, Self), String> {
        let looks = !matches!(f, "layers" | "frame_range");
        match (f, args) {
            ("layers", [Val::Slot(s), Val::Text(w)]) => Ok((s.clone(), Self::Word(w.clone()))),
            ("layers", _) => Err("layers takes a slot and a word to look for, such as layers(cg, \"depth\")".into()),
            ("frame_range", [Val::Slot(s)]) => Ok((s.clone(), Self::Word(String::new()))),
            ("frame_range", [Val::Slot(s), Val::Text(w)]) if w == "first" || w == "last" => {
                Ok((s.clone(), Self::Word(w.clone())))
            }
            ("frame_range", _) => Err("frame_range takes a slot, and \"first\" or \"last\" for one end".into()),
            (_, [Val::Slot(s)]) if looks => Ok((s.clone(), Self::Frames(5))),
            (_, [Val::Slot(s), Val::Num(n)]) if looks => Ok((s.clone(), Self::Frames((*n).max(1.0) as usize))),
            _ => Err(format!("{f} takes a slot, and how many frames to measure")),
        }
    }
}

/// `frame_range`: the footage's first and last frames, or one of them. A
/// still covers the comp's whole range.
#[must_use]
pub fn frame_range(footage: Option<[f64; 2]>, comp: [i64; 2], which: &str) -> Val {
    let [first, last] = footage.unwrap_or(comp.map(|f| f as f64));
    match which {
        "first" => Val::Num(first),
        "last" => Val::Num(last),
        _ => Val::List(vec![first, last]),
    }
}

/// `layers`: the first layer whose name holds `word`, whatever its case, or
/// no text when none does.
#[must_use]
pub fn layer_named(layers: &[String], word: &str) -> Val {
    let word = word.to_lowercase();
    Val::Text(layers.iter().find(|l| l.to_lowercase().contains(&word)).cloned().unwrap_or_default())
}
use crate::render::Image;

/// Rec. 709's luma weights, as Nuke rounds them.
const LUMA: [f32; 3] = [0.2125, 0.7154, 0.0721];

/// The frames to measure: `n` spread over `first..=last`, ends included.
#[must_use]
pub fn frames(first: i64, last: i64, n: usize) -> Vec<f64> {
    let n = n.max(1);
    if n == 1 || last <= first {
        return vec![first as f64];
    }
    let mut out: Vec<f64> =
        (0..n).map(|i| (first as f64 + (last - first) as f64 * i as f64 / (n - 1) as f64).round()).collect();
    out.dedup();
    out
}

/// The names analysis functions answer to.
pub const FUNCTIONS: [&str; 7] =
    ["screen_colour", "screen_evenness", "noise_level", "black_point", "white_point", "frame_range", "layers"];

/// Runs an analysis function that looks at pixels over `images`, one per
/// frame measured.
pub fn run(name: &str, images: &[Image]) -> Result<Val, String> {
    if images.is_empty() {
        return Err(format!("{name} has no frames to measure"));
    }
    let per_frame: Vec<Vec<f64>> = images
        .iter()
        .map(|im| match name {
            "screen_colour" => screen(im).map(|s| s.colour.to_vec()),
            "screen_evenness" => screen(im).map(|s| vec![s.evenness]),
            "noise_level" => Ok(noise_level(im).to_vec()),
            "black_point" => Ok(vec![luma_percentile(im, 0.01)]),
            "white_point" => Ok(vec![luma_percentile(im, 0.99)]),
            _ => Err(format!("there is no analysis function {name}; they are {}", FUNCTIONS.join(", "))),
        })
        .collect::<Result<_, _>>()?;
    // The median of the frames, item by item, so one odd frame doesn't move it.
    let n = per_frame[0].len();
    let v: Vec<f64> = (0..n).map(|i| median(per_frame.iter().map(|f| f[i]).collect())).collect();
    Ok(if v.len() == 1 { Val::Num(v[0]) } else { Val::List(v) })
}

fn median(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f64::total_cmp);
    let m = v.len() / 2;
    if v.len() % 2 == 1 { v[m] } else { 0.5 * (v[m - 1] + v[m]) }
}

fn percentile(mut v: Vec<f32>, p: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f32::total_cmp);
    let i = ((v.len() - 1) as f64 * p).round() as usize;
    f64::from(v[i])
}

/// What the screen is: its colour and how even it is.
struct Screen {
    colour: [f64; 4],
    evenness: f64,
}

/// How far a pixel leans to channel `c` (1 green, 2 blue) over the others.
fn lean(px: [f32; 4], c: usize) -> f32 {
    let other = if c == 1 { 2 } else { 1 };
    px[c] - 0.5 * (px[0] + px[other])
}

/// The screen: pixels that lean clearly to green, or to blue, whichever
/// covers more of the frame. Its colour is the median of those pixels per
/// channel; its evenness is `1 − (p95 − p5) / median` of their lean, so a
/// flat screen is 1 and one whose light varies by half its level is 0.
fn screen(im: &Image) -> Result<Screen, String> {
    let pick = |c: usize| -> Vec<[f32; 4]> {
        im.px
            .iter()
            .copied()
            .filter(|p| {
                let l = lean(*p, c);
                let other = if c == 1 { p[2] } else { p[1] };
                l > 0.0 && p[c] > 1.5 * p[0].max(other) && l > 0.25 * p[c]
            })
            .collect()
    };
    let (green, blue) = (pick(1), pick(2));
    let (px, c) = if green.len() >= blue.len() { (green, 1) } else { (blue, 2) };
    if px.len() < im.px.len() / 100 {
        return Err("there is no green or blue screen in the footage: under 1% of it leans to green or blue".into());
    }
    let colour = [0, 1, 2].map(|ch| percentile(px.iter().map(|p| p[ch]).collect(), 0.5));
    let leans: Vec<f32> = px.iter().map(|p| lean(*p, c)).collect();
    let (lo, mid, hi) = (percentile(leans.clone(), 0.05), percentile(leans.clone(), 0.5), percentile(leans, 0.95));
    let evenness = if mid > 0.0 { (1.0 - (hi - lo) / mid).clamp(0.0, 1.0) } else { 0.0 };
    Ok(Screen { colour: [colour[0], colour[1], colour[2], 1.0], evenness })
}

/// The standard deviation of the noise, per channel: each pixel less the
/// mean of its 3×3 neighbourhood, measured robustly (the median absolute
/// value over 0.6745), so edges and detail, a small part of a frame, don't
/// count. The residual keeps 8/9 of the noise's variance, which is undone.
fn noise_level(im: &Image) -> [f64; 3] {
    let (w, h) = (im.width, im.height);
    let mut out = [0.0; 3];
    if w < 3 || h < 3 {
        return out;
    }
    for (c, o) in out.iter_mut().enumerate() {
        let mut res = Vec::with_capacity((w - 2) * (h - 2));
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let mut sum = 0.0;
                for dy in 0..3 {
                    for dx in 0..3 {
                        sum += im.px[(y + dy - 1) * w + x + dx - 1][c];
                    }
                }
                res.push((im.px[y * w + x][c] - sum / 9.0).abs());
            }
        }
        *o = percentile(res, 0.5) / 0.6745 / (8.0f64 / 9.0).sqrt();
    }
    out
}

/// Where a frame shows the screen: pixels that lean to the screen's channel
/// at least 80% as far as the screen's median does, so the screen's dimmer
/// parts count and a see-through subject in front of it doesn't.
#[must_use]
pub fn screen_mask(im: &Image) -> Option<Vec<bool>> {
    let green = im.px.iter().filter(|p| lean(**p, 1) > 0.25 * p[1]).count();
    let blue = im.px.iter().filter(|p| lean(**p, 2) > 0.25 * p[2]).count();
    let c = if green >= blue { 1 } else { 2 };
    let s = screen(im).ok()?;
    let mid = lean([s.colour[0] as f32, s.colour[1] as f32, s.colour[2] as f32, 1.0], c);
    (mid > 0.0).then(|| im.px.iter().map(|p| lean(*p, c) >= 0.8 * mid).collect())
}

fn luma_percentile(im: &Image, p: f64) -> f64 {
    percentile(im.px.iter().map(|px| LUMA[0] * px[0] + LUMA[1] * px[1] + LUMA[2] * px[2]).collect(), p)
}

/// Results already measured, by function, slot and frames, for one apply.
#[derive(Debug, Default)]
pub struct Memo(pub HashMap<(String, String, Ask), Val>);

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(c: [f32; 4]) -> Image {
        Image { width: 64, height: 32, px: vec![c; 64 * 32] }
    }

    #[test]
    fn a_flat_screen_is_its_colour_and_even() {
        let im = flat([0.05, 0.4, 0.08, 1.0]);
        let Val::List(c) = run("screen_colour", std::slice::from_ref(&im)).unwrap() else { panic!() };
        assert!((c[1] - 0.4).abs() < 1e-6 && (c[3] - 1.0).abs() < 1e-12);
        assert_eq!(run("screen_evenness", &[im]).unwrap(), Val::Num(1.0));
    }

    #[test]
    fn grey_has_no_screen() {
        assert!(run("screen_colour", &[flat([0.3, 0.3, 0.3, 1.0])]).unwrap_err().contains("no green or blue"));
    }

    #[test]
    fn the_footage_is_described() {
        let names = ["rgba", "C_Key", "Z_Depth"].map(String::from);
        assert_eq!(layer_named(&names, "depth"), Val::Text("Z_Depth".into()));
        assert_eq!(layer_named(&names, "rim"), Val::Text(String::new()));
        assert_eq!(frame_range(Some([1.0, 24.0]), [1001, 1010], "last"), Val::Num(24.0));
        assert_eq!(frame_range(None, [1001, 1010], ""), Val::List(vec![1001.0, 1010.0]), "a still");
        let slot = Val::Slot("cg".into());
        assert_eq!(Ask::of("noise_level", std::slice::from_ref(&slot)), Ok(("cg".into(), Ask::Frames(5))));
        for (f, args) in [("layers", vec![slot.clone()]), ("frame_range", vec![slot.clone(), Val::Num(3.0)])] {
            assert!(Ask::of(f, &args).unwrap_err().contains(f));
        }
    }

    #[test]
    fn frames_spread_over_the_range() {
        assert_eq!(frames(1001, 1024, 5), vec![1001.0, 1007.0, 1013.0, 1018.0, 1024.0]);
        assert_eq!(frames(1, 1, 5), vec![1.0]);
    }
}
