// SPDX-License-Identifier: MIT OR Apache-2.0
//! Per-channel statistics, as `frame.stats` and the file tests give them.

/// Statistics of one channel's samples.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChannelStats {
    /// Over finite samples; 0 when there are none.
    pub min: f64,
    pub max: f64,
    pub mean: f64,
    /// Population standard deviation over finite samples.
    pub stddev: f64,
    pub nan: u64,
    pub inf: u64,
    pub finite: u64,
}

impl ChannelStats {
    pub fn of(samples: &[f32]) -> Self {
        let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut sum, mut nan, mut inf, mut finite) = (0.0f64, 0u64, 0u64, 0u64);
        for &s in samples {
            if s.is_nan() {
                nan += 1;
            } else if s.is_infinite() {
                inf += 1;
            } else {
                let v = f64::from(s);
                min = min.min(v);
                max = max.max(v);
                sum += v;
                finite += 1;
            }
        }
        if finite == 0 {
            return Self { min: 0.0, max: 0.0, mean: 0.0, stddev: 0.0, nan, inf, finite };
        }
        let mean = sum / finite as f64;
        // A second pass keeps the variance exact for small spreads.
        let var = samples.iter().filter(|s| s.is_finite()).map(|&s| (f64::from(s) - mean).powi(2)).sum::<f64>()
            / finite as f64;
        Self { min, max, mean, stddev: var.sqrt(), nan, inf, finite }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_moments() {
        let s = ChannelStats::of(&[1.0, 3.0, f32::NAN, f32::INFINITY, -f32::INFINITY]);
        assert_eq!((s.min, s.max, s.mean, s.stddev), (1.0, 3.0, 2.0, 1.0));
        assert_eq!((s.nan, s.inf, s.finite), (1, 2, 2));
        assert_eq!(ChannelStats::of(&[]).finite, 0);
    }
}
