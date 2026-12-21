// SPDX-License-Identifier: MIT OR Apache-2.0
//! What the filtering nodes share with Nuke's: its four blur filters, its
//! reading past the data window by repeating the edge pixels, and its rule
//! for how far the data window grows.
//!
//! The filters follow Nuke's Blur (and EdgeBlur, which uses the same),
//! sampled in Nuke 17.1. With `t` the distance in pixels over the size:
//!
//! ```text
//! box        how much of the pixel a box the size wide covers
//! triangle   1 − t, up to 1
//! quadratic  ¾ − t² up to ½, then ½ (1.5 − t)² up to 1.5
//! gaussian   e^(−t² / 2σ²), σ = 1 / (2 √(2 ln 2)), cut off at t = 1.5
//! ```
//!
//! So a gaussian's size is its width at half its height. Each is sampled at
//! whole pixels and scaled to add up to 1, so a flat area stays flat. Width
//! and height blur separately, across and then down, which for these
//! filters is the same as the 2D blur.

use protostar_engine::Rect;

/// A blur's filter, in the order the manifests list them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Box,
    Triangle,
    Quadratic,
    Gaussian,
}

impl Filter {
    /// The ids the manifests use.
    pub const IDS: [&str; 4] = ["box", "triangle", "quadratic", "gaussian"];

    #[must_use]
    pub fn parse(id: &str) -> Option<Self> {
        Some(match id {
            "box" => Self::Box,
            "triangle" => Self::Triangle,
            "quadratic" => Self::Quadratic,
            "gaussian" => Self::Gaussian,
            _ => return None,
        })
    }

    /// The weight, before scaling, of the pixel `i` from the centre of a
    /// blur `size` wide. Kernels repeat this (`edge-blur/kernel.wgsl`).
    #[must_use]
    pub fn raw(self, i: f64, size: f64) -> f64 {
        let t = i / size;
        match self {
            Self::Box => {
                let half = size / 2.0;
                ((i + 0.5).min(half) - (i - 0.5).max(-half)).max(0.0)
            }
            Self::Triangle => (1.0 - t).max(0.0),
            Self::Quadratic if t < 0.5 => 0.75 - t * t,
            Self::Quadratic if t < 1.5 => 0.5 * (1.5 - t) * (1.5 - t),
            Self::Quadratic => 0.0,
            Self::Gaussian if t <= 1.5 => {
                let k = 2.0 * (2.0 * std::f64::consts::LN_2).sqrt();
                (-0.5 * (t * k) * (t * k)).exp()
            }
            Self::Gaussian => 0.0,
        }
    }
}

/// The weights along one direction, from the centre out: `k[0]` for the
/// centre, `k[i]` for each of the two pixels `i` away. A size of 0 (or
/// less, or not a number) gives `[1]`, no blur.
#[must_use]
pub fn weights(filter: Filter, size: f32) -> Vec<f32> {
    let (raw, total) = raw_weights(filter, size);
    raw.iter().map(|x| (x / total) as f32).collect()
}

/// The weights before scaling, and what scales them: their sum, both ways.
#[must_use]
pub fn raw_weights(filter: Filter, size: f32) -> (Vec<f64>, f64) {
    let size = f64::from(size);
    if size.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
        return (vec![1.0], 1.0);
    }
    // Every filter is zero past 1.5 × the size.
    let reach = (1.5 * size).ceil() as usize + 1;
    let mut w: Vec<f64> = (0..=reach).map(|i| filter.raw(i as f64, size)).collect();
    while w.len() > 1 && w.last() == Some(&0.0) {
        w.pop();
    }
    let total = w[0] + 2.0 * w[1..].iter().sum::<f64>();
    (w, total)
}

/// Where to read for pixel `(x, y)` of an image whose data window is
/// `window`: the nearest pixel inside it, as Nuke repeats the edge pixels
/// past it. `None` when the window is empty.
#[must_use]
pub fn repeat_edge(window: Rect, x: i32, y: i32) -> Option<(i32, i32)> {
    (!window.is_empty()).then(|| (x.clamp(window.x0, window.x1 - 1), y.clamp(window.y0, window.y1 - 1)))
}

/// The pixels of `window` that reading `rect` with its edges repeated
/// touches: `rect` clamped into `window`, corner by corner. Empty when the
/// window is.
#[must_use]
pub fn clamped(rect: Rect, window: Rect) -> Rect {
    match (repeat_edge(window, rect.x0, rect.y0), repeat_edge(window, rect.x1 - 1, rect.y1 - 1)) {
        (Some((x0, y0)), Some((x1, y1))) if !rect.is_empty() => Rect::new(x0, y0, x1 + 1, y1 + 1),
        _ => Rect::EMPTY,
    }
}

/// The region of an input whose data window is `window` that a filter
/// reaching `dx, dy` needs for `region`: the region grown by the reach,
/// and the edge pixels it repeats when it reaches past the window.
#[must_use]
pub fn reach_request(region: Rect, dx: i32, dy: i32, window: Rect) -> Rect {
    let r = region.expand(dx, dy);
    r.union(&clamped(r, window))
}

/// A data window grown by `dx` across and `dy` down, as Nuke grows a
/// filter's: not past the format when it started at or inside it.
#[must_use]
pub fn grown(window: Rect, format: Rect, dx: i32, dy: i32) -> Rect {
    if window.is_empty() {
        return window;
    }
    let out = window.expand(dx, dy);
    if window.intersect(&format) == window { out.intersect(&format) } else { out }
}

/// The blur over `rect` with weights `kx` across and `ky` down: across
/// each row first, then down, `at(x, y)` giving the input. Each sum runs
/// from the far left (or top) to the far right (or bottom).
pub fn blur(kx: &[f32], ky: &[f32], rect: Rect, at: impl Fn(i32, i32) -> [f32; 4]) -> Vec<[f32; 4]> {
    let each = |k: &[f32]| k.iter().map(|v| [*v; 4]).collect::<Vec<_>>();
    blur_each(&each(kx), &each(ky), rect, at)
}

/// [`blur`] with weights of each channel's own.
pub fn blur_each(kx: &[[f32; 4]], ky: &[[f32; 4]], rect: Rect, at: impl Fn(i32, i32) -> [f32; 4]) -> Vec<[f32; 4]> {
    let (rx, ry) = (kx.len() as i32 - 1, ky.len() as i32 - 1);
    let w = rect.width() as usize;
    let rows = (rect.height() as i32 + 2 * ry) as usize;
    let mut across = vec![[0.0f32; 4]; rows * w];
    for (j, y) in (rect.y0 - ry..rect.y1 + ry).enumerate() {
        let line: Vec<[f32; 4]> = (rect.x0 - rx..rect.x1 + rx).map(|x| at(x, y)).collect();
        for i in 0..w {
            let mut sum = [0.0f32; 4];
            for (d, v) in line[i..=i + 2 * rx as usize].iter().enumerate() {
                let k = kx[(d as i32 - rx).unsigned_abs() as usize];
                for s in 0..4 {
                    sum[s] += k[s] * v[s];
                }
            }
            across[j * w + i] = sum;
        }
    }
    let mut out = vec![[0.0f32; 4]; rect.height() as usize * w];
    for (j, o) in out.chunks_mut(w).enumerate() {
        for d in 0..=2 * ry as usize {
            let k = ky[(d as i32 - ry).unsigned_abs() as usize];
            for (i, p) in o.iter_mut().enumerate() {
                let v = across[(j + d) * w + i];
                for s in 0..4 {
                    p[s] += k[s] * v[s];
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-pixel spike blurred in Nuke 17.1, from the centre out: the
    /// weights themselves (r52Protostar's Blur samples, and EdgeBlur's in
    /// `nodes/edge-blur/tests/nuke.json`'s neighbour, the spike probe).
    #[test]
    #[allow(clippy::excessive_precision)] // the digits Nuke printed
    fn the_filters_are_nukes() {
        let cases: [(Filter, f32, &[f32]); 7] = [
            (Filter::Gaussian, 3.0, &[0.313_237_667, 0.230_188_012, 0.091_350_086, 0.019_577_302, 0.002_265_760_44]),
            (
                Filter::Gaussian,
                4.3,
                &[
                    0.218_542_397,
                    0.188_110_441,
                    0.119_962_208,
                    0.056_680_057_2,
                    0.019_841_319,
                    0.005_145_944_19,
                    0.000_988_812_535,
                ],
            ),
            (Filter::Box, 4.3, &[0.232_558_131, 0.232_558_131, 0.151_162_803]),
            (Filter::Box, 10.0, &[0.1, 0.1, 0.1, 0.1, 0.1, 0.05]),
            (Filter::Triangle, 2.5, &[0.384_615_421, 0.230_769_232, 0.076_923_064_9]),
            (Filter::Quadratic, 2.5, &[0.298_804_76, 0.235_059_768, 0.097_609_564_7, 0.017_928_283_7]),
            (Filter::Box, 3.0, &[1.0 / 3.0, 1.0 / 3.0]),
        ];
        for (filter, size, nuke) in cases {
            let k = weights(filter, size);
            assert_eq!(k.len(), nuke.len(), "{filter:?} {size}: {k:?}");
            for (got, want) in k.iter().zip(nuke) {
                assert!((got - want).abs() < 1e-6, "{filter:?} {size}: {k:?}");
            }
        }
        assert_eq!(weights(Filter::Gaussian, 0.0), vec![1.0]);
    }

    #[test]
    fn the_window_grows_but_not_past_the_format() {
        let format = Rect::size(64, 64);
        assert_eq!(grown(Rect::new(10, 10, 40, 40), format, 4, 4), Rect::new(6, 6, 44, 44));
        assert_eq!(grown(format, format, 4, 4), format);
        assert_eq!(grown(Rect::new(2, 10, 40, 40), format, 4, 1), Rect::new(0, 9, 44, 41));
        // Already past the format: free to grow.
        assert_eq!(grown(Rect::new(-5, 0, 64, 64), format, 2, 2), Rect::new(-7, -2, 66, 66));
        assert!(grown(Rect::EMPTY, format, 3, 3).is_empty());
    }

    #[test]
    fn edges_repeat() {
        let w = Rect::new(10, 10, 40, 40);
        assert_eq!(repeat_edge(w, 5, 45), Some((10, 39)));
        assert_eq!(repeat_edge(w, 20, 20), Some((20, 20)));
        assert_eq!(repeat_edge(Rect::EMPTY, 0, 0), None);
    }
}
