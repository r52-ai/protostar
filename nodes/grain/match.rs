// SPDX-License-Identifier: MIT OR Apache-2.0
//! Fit a small, flat, scene-linear patch to the actual Grain generator.
//! One patch identifies noise at one exposure. It cannot determine a
//! response curve across the whole shot, so fit a constant floor.
use super::{GrainParams, mixing};
use std::sync::OnceLock;

const LAGS: [usize; 5] = [1, 2, 3, 4, 6];
const FEATURELESS: &str = "No measurable grain. Pick an area with visible texture.";
const DETAIL: &str = "Strong edges or uneven texture. Pick a flatter part of the plate.";

#[derive(Clone, Debug)]
pub struct Profile {
    /// Fitted settings for a Grain with Amount 1 and Intensity 0.
    pub size: [f64; 3],
    pub black: [f64; 3],
    pub shared: f64,
    /// Standard deviation of each channel after removing the lighting ramp.
    pub rms: [f64; 3],
    pub approximate: bool,
}

impl Profile {
    /// A neutral swatch with the fitted settings. The caller can boost
    /// this and the plate residual by the same gain for comparison.
    #[must_use]
    pub fn preview(&self, side: usize) -> Vec<[f32; 3]> {
        let params = GrainParams::new(
            1.,
            false,
            1001.,
            349.,
            std::array::from_fn(|i| [self.size[i], 0.6, 0., self.black[i], 0.]),
        );
        let weights = mixing(self.shared as f32);
        (0..side * side)
            .map(|i| {
                let n = params.texture((i % side) as i32, (i / side) as i32, weights);
                std::array::from_fn(|c| n[c] * self.black[c] as f32)
            })
            .collect()
    }
}

#[derive(Debug)]
pub struct Measurement {
    pub profile: Profile,
    pub residual: Vec<[f32; 3]>,
}

#[derive(Debug)]
struct Stats {
    rms: f64,
    corr: [f64; LAGS.len()],
}

/// Remove a fitted plane rather than blurring the plate. A blur would
/// remove coarse grain along with the low frequencies we want to discard.
fn detrend(plane: &mut [f64], n: usize) {
    let centre = (n - 1) as f64 * 0.5;
    let length = (n * n) as f64;
    let norm = length * (length - 1.) / 12.;
    let (mut mean, mut dx, mut dy) = (0., 0., 0.);
    for (i, &v) in plane.iter().enumerate() {
        mean += v;
        dx += v * ((i % n) as f64 - centre);
        dy += v * ((i / n) as f64 - centre);
    }
    for (i, v) in plane.iter_mut().enumerate() {
        *v -= mean / length + (dx * ((i % n) as f64 - centre) + dy * ((i / n) as f64 - centre)) / norm;
    }
}

fn stats(data: &[f64], n: usize) -> Stats {
    let variance = data.iter().map(|v| v * v).sum::<f64>() / data.len() as f64;
    let corr = LAGS.map(|step| {
        let mut sum = 0.;
        for y in 0..n {
            let row = &data[y * n..(y + 1) * n];
            for x in 0..n - step {
                sum += row[x] * row[x + step];
            }
            if y + step < n {
                for x in 0..n {
                    sum += row[x] * data[(y + step) * n + x];
                }
            }
        }
        sum / ((2 * n * (n - step)) as f64 * variance.max(1e-20))
    });
    Stats { rms: variance.sqrt(), corr }
}

/// Calibrate once on the sampling worker. The octave boundary at 2px
/// makes a single formula from neighbour correlation unreliable.
fn library() -> &'static [(f64, Stats)] {
    static TABLE: OnceLock<Vec<(f64, Stats)>> = OnceLock::new();
    TABLE.get_or_init(|| {
        const N: usize = 128;
        (10..=80)
            .map(|step| {
                let size = f64::from(step) * 0.1;
                let p = GrainParams::new(1., false, 1004., 223., [[size, 0.6, 0., 1., 0.]; 3]);
                let mut data: Vec<_> =
                    (0..N * N).map(|i| f64::from(p.channels[0].noise_at((i % N) as i32, (i / N) as i32))).collect();
                detrend(&mut data, N);
                (size, stats(&data, N))
            })
            .collect()
    })
}

fn difference(a: &Stats, b: &Stats) -> f64 {
    a.corr.iter().zip(b.corr).map(|(x, y)| (x - y).powi(2)).sum::<f64>().sqrt()
}

/// Fit the patch and retain the signed high-frequency detail for review.
///
/// # Errors
/// Rejects ill-defined samples before they can replace existing settings.
pub fn measure(pixels: &[[f32; 4]], side: usize) -> Result<Measurement, String> {
    if !(64..=256).contains(&side) || side * side != pixels.len() {
        return Err("Choose a square between 64 and 256 pixels across.".into());
    }
    if pixels.iter().any(|p| p.iter().any(|v| !v.is_finite()) || p[3] < 0.999) {
        return Err("Pick an opaque area away from transparent edges and invalid pixels.".into());
    }
    let planes: [_; 3] = std::array::from_fn(|i| {
        let mut values: Vec<_> = pixels.iter().map(|p| f64::from(p[i])).collect();
        detrend(&mut values, side);
        values
    });
    let analysis = planes.each_ref().map(|p| stats(p, side));
    let rms = analysis.each_ref().map(|s| s.rms);
    let peak = rms.into_iter().fold(0., f64::max);
    if peak < 1e-6 {
        return Err(FEATURELESS.into());
    }
    let active = rms.map(|v| v > (peak * 0.01).max(1e-7));
    let mut size = [1.; 3];
    let mut black = [0.; 3];
    let mut approximate = false;
    let mut correlation = 0.;
    let mut pairs = 0;
    for (i, s) in analysis.iter().enumerate() {
        if !active[i] {
            continue;
        }
        // A strong line, clipped step or isolated high values can have a
        // measurable RMS without representing a usable patch of grain.
        let kurtosis = planes[i].iter().map(|v| v.powi(4)).sum::<f64>() / pixels.len() as f64 / s.rms.powi(4);
        if !(1.6..=7.5).contains(&kurtosis) || s.corr[4] > 0.5 {
            return Err(DETAIL.into());
        }
        let (px, model) =
            library().iter().min_by(|a, b| difference(s, &a.1).total_cmp(&difference(s, &b.1))).ok_or(FEATURELESS)?;
        let distance = difference(s, model);
        if distance > 0.46 {
            return Err(DETAIL.into());
        }
        approximate |= distance > 0.18 || *px >= 8.;
        size[i] = *px;
        black[i] = s.rms / model.rms;
        for j in 0..i {
            if active[j] {
                correlation += planes[i].iter().zip(&planes[j]).map(|(a, b)| a * b).sum::<f64>()
                    / (rms[i] * rms[j] * pixels.len() as f64);
                pairs += 1;
            }
        }
    }
    let shared = correlation / f64::from(pairs.max(1));
    approximate |= shared < -0.1;
    let shared = if shared < 0.02 { 0. } else { shared.min(1.) };
    let residual = (0..pixels.len()).map(|i| std::array::from_fn(|c| planes[c][i] as f32)).collect();
    Ok(Measurement { profile: Profile { size, black, shared, rms, approximate }, residual })
}
