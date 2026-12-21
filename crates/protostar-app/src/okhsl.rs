// SPDX-License-Identifier: MIT OR Apache-2.0
//! Oklab and OkHSL: hue, saturation and lightness that look even.
//!
//! Oklab is a perceptual colour space by Björn Ottosson (2020). OkHSL (2021)
//! is his HSL built on it: lightness looks the same across hues, and every
//! saturation from 0 to 1 stays inside the screen's colours. The colour
//! picker uses it for its ring and square.
//!
//! Ported from Ottosson's reference code, MIT licensed:
//! <https://bottosson.github.io/posts/oklab/> and
//! <https://bottosson.github.io/posts/colorpicker/>, by way of
//! r52Protostar (r52 ADR 0032).
//!
//! Colours here are linear, with sRGB (Rec.709) primaries: the picker
//! converts from the working space and back. Hue is 0..1 (a full turn), saturation and lightness 0..1.

/// Linear sRGB to Oklab `[L, a, b]`.
pub fn oklab_from_linear([r, g, b]: [f64; 3]) -> [f64; 3] {
    let l = 0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b;
    let m = 0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b;
    let s = 0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b;
    let (l, m, s) = (l.cbrt(), m.cbrt(), s.cbrt());
    [
        0.210_454_255_3 * l + 0.793_617_785_0 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205_0 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766_0 * s,
    ]
}

/// Oklab to linear sRGB.
pub fn linear_from_oklab([l, a, b]: [f64; 3]) -> [f64; 3] {
    let l_ = l + 0.396_337_777_4 * a + 0.215_803_757_3 * b;
    let m_ = l - 0.105_561_345_8 * a - 0.063_854_172_8 * b;
    let s_ = l - 0.089_484_177_5 * a - 1.291_485_548_0 * b;
    let (l, m, s) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    [
        4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
        -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
        -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701_0 * s,
    ]
}

/// The most saturation reachable at hue `(a, b)` (unit length) before a
/// channel leaves 0..1: a polynomial guess, then one Halley step.
fn max_saturation(a: f64, b: f64) -> f64 {
    let (k, w) = if -1.881_703_28 * a - 0.809_364_93 * b > 1.0 {
        // Red runs out first.
        (
            [1.190_862_77, 1.765_767_28, 0.596_626_41, 0.755_151_97, 0.567_712_45],
            [4.076_741_662_1, -3.307_711_591_3, 0.230_969_929_2],
        )
    } else if 1.814_441_04 * a - 1.194_452_76 * b > 1.0 {
        // Green.
        (
            [0.739_565_15, -0.459_544_04, 0.082_854_27, 0.125_410_70, 0.145_032_04],
            [-1.268_438_004_6, 2.609_757_401_1, -0.341_319_396_5],
        )
    } else {
        // Blue.
        (
            [1.357_336_52, -0.009_157_99, -1.151_302_10, -0.505_596_06, 0.006_921_67],
            [-0.004_196_086_3, -0.703_418_614_7, 1.707_614_701_0],
        )
    };
    let mut s = k[0] + k[1] * a + k[2] * b + k[3] * a * a + k[4] * a * b;
    let k_l = 0.396_337_777_4 * a + 0.215_803_757_3 * b;
    let k_m = -0.105_561_345_8 * a - 0.063_854_172_8 * b;
    let k_s = -0.089_484_177_5 * a - 1.291_485_548_0 * b;
    let (l_, m_, s_) = (1.0 + s * k_l, 1.0 + s * k_m, 1.0 + s * k_s);
    let (l, m, s3) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    let (l_ds, m_ds, s_ds) = (3.0 * k_l * l_ * l_, 3.0 * k_m * m_ * m_, 3.0 * k_s * s_ * s_);
    let (l_ds2, m_ds2, s_ds2) = (6.0 * k_l * k_l * l_, 6.0 * k_m * k_m * m_, 6.0 * k_s * k_s * s_);
    let f = w[0] * l + w[1] * m + w[2] * s3;
    let f1 = w[0] * l_ds + w[1] * m_ds + w[2] * s_ds;
    let f2 = w[0] * l_ds2 + w[1] * m_ds2 + w[2] * s_ds2;
    s -= f * f1 / (f1 * f1 - 0.5 * f * f2);
    s
}

/// The lightness and chroma of the most saturated colour at a hue.
fn find_cusp(a: f64, b: f64) -> (f64, f64) {
    let s_cusp = max_saturation(a, b);
    let rgb = linear_from_oklab([1.0, s_cusp * a, s_cusp * b]);
    let l_cusp = (1.0 / rgb[0].max(rgb[1]).max(rgb[2])).cbrt();
    (l_cusp, l_cusp * s_cusp)
}

/// Where the line from `(l0, 0)` to `(l1, c1)` leaves the gamut, as a
/// fraction of the way along it.
fn gamut_intersection(a: f64, b: f64, l1: f64, c1: f64, l0: f64, (cl, cc): (f64, f64)) -> f64 {
    if (l1 - l0) * cc - (cl - l0) * c1 <= 0.0 {
        // The lower half: a straight edge.
        return cc * l0 / (c1 * cl + cc * (l0 - l1));
    }
    // The upper half: a guess, then one Halley step on each channel.
    let mut t = cc * (l0 - 1.0) / (c1 * (cl - 1.0) + cc * (l0 - l1));
    let (dl, dc) = (l1 - l0, c1);
    let k_l = 0.396_337_777_4 * a + 0.215_803_757_3 * b;
    let k_m = -0.105_561_345_8 * a - 0.063_854_172_8 * b;
    let k_s = -0.089_484_177_5 * a - 1.291_485_548_0 * b;
    let (l_dt, m_dt, s_dt) = (dl + dc * k_l, dl + dc * k_m, dl + dc * k_s);
    let l = l0 * (1.0 - t) + t * l1;
    let c = t * c1;
    let (l_, m_, s_) = (l + c * k_l, l + c * k_m, l + c * k_s);
    let (ll, mm, ss) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    let (ldt, mdt, sdt) = (3.0 * l_dt * l_ * l_, 3.0 * m_dt * m_ * m_, 3.0 * s_dt * s_ * s_);
    let (ldt2, mdt2, sdt2) = (6.0 * l_dt * l_dt * l_, 6.0 * m_dt * m_dt * m_, 6.0 * s_dt * s_dt * s_);
    let step = |w: [f64; 3]| {
        let f = w[0] * ll + w[1] * mm + w[2] * ss - 1.0;
        let f1 = w[0] * ldt + w[1] * mdt + w[2] * sdt;
        let f2 = w[0] * ldt2 + w[1] * mdt2 + w[2] * sdt2;
        let u = f1 / (f1 * f1 - 0.5 * f * f2);
        if u >= 0.0 { -f * u } else { f64::MAX }
    };
    let tr = step([4.076_741_662_1, -3.307_711_591_3, 0.230_969_929_2]);
    let tg = step([-1.268_438_004_6, 2.609_757_401_1, -0.341_319_396_5]);
    let tb = step([-0.004_196_086_3, -0.703_418_614_7, 1.707_614_701_0]);
    t += tr.min(tg).min(tb);
    t
}

const K1: f64 = 0.206;
const K2: f64 = 0.03;
const K3: f64 = (1.0 + K1) / (1.0 + K2);

/// Oklab lightness to OkHSL's, which matches CIELab's lightness better.
fn toe(x: f64) -> f64 {
    0.5 * (K3 * x - K1 + ((K3 * x - K1).powi(2) + 4.0 * K2 * K3 * x).sqrt())
}

fn toe_inv(x: f64) -> f64 {
    (x * x + K1 * x) / (K3 * (x + K2))
}

/// A smooth guess at the cusp's slopes, used to shape the middle of the
/// saturation scale.
fn st_mid(a: f64, b: f64) -> (f64, f64) {
    let s = 0.115_169_93
        + 1.0
            / (7.447_789_70
                + 4.159_012_40 * b
                + a * (-2.195_573_47
                    + 1.751_984_01 * b
                    + a * (-2.137_049_48 - 10.023_010_43 * b
                        + a * (-4.248_945_61 + 5.387_708_19 * b + 4.698_910_13 * a))));
    let t = 0.112_396_42
        + 1.0
            / (1.613_203_20 - 0.681_243_79 * b
                + a * (0.403_706_12
                    + 0.901_481_23 * b
                    + a * (-0.270_879_43
                        + 0.612_239_90 * b
                        + a * (0.002_992_15 - 0.453_995_68 * b - 0.146_618_72 * a))));
    (s, t)
}

/// The chroma at saturation 0.8 and 1, and the slope at 0, for lightness
/// `l` and hue `(a, b)`.
fn chromas(l: f64, a: f64, b: f64) -> (f64, f64, f64) {
    let cusp = find_cusp(a, b);
    let c_max = gamut_intersection(a, b, l, 1.0, l, cusp);
    let (s_max, t_max) = (cusp.1 / cusp.0, cusp.1 / (1.0 - cusp.0));
    let k = c_max / (l * s_max).min((1.0 - l) * t_max);
    let (s_mid, t_mid) = st_mid(a, b);
    let (ca, cb) = (l * s_mid, (1.0 - l) * t_mid);
    let c_mid = 0.9 * k * (1.0 / (1.0 / ca.powi(4) + 1.0 / cb.powi(4))).sqrt().sqrt();
    let (ca, cb) = (l * 0.4, (1.0 - l) * 0.8);
    let c_0 = (1.0 / (1.0 / (ca * ca) + 1.0 / (cb * cb))).sqrt();
    (c_0, c_mid, c_max)
}

const MID: f64 = 0.8;
const MID_INV: f64 = 1.25;

/// OkHSL `[h, s, l]` to linear sRGB.
pub fn linear_from_okhsl([h, s, l]: [f64; 3]) -> [f64; 3] {
    if l >= 1.0 {
        return [1.0; 3];
    }
    if l <= 0.0 {
        return [0.0; 3];
    }
    let (b_, a_) = (std::f64::consts::TAU * h).sin_cos();
    let big_l = toe_inv(l);
    let (c_0, c_mid, c_max) = chromas(big_l, a_, b_);
    let c = if s < MID {
        let t = MID_INV * s;
        let k_1 = MID * c_0;
        let k_2 = 1.0 - k_1 / c_mid;
        t * k_1 / (1.0 - k_2 * t)
    } else {
        let t = (s - MID) / (1.0 - MID);
        let k_0 = c_mid;
        let k_1 = (1.0 - MID) * c_mid * c_mid * MID_INV * MID_INV / c_0;
        let k_2 = 1.0 - k_1 / (c_max - c_mid);
        k_0 + t * k_1 / (1.0 - k_2 * t)
    };
    linear_from_oklab([big_l, c * a_, c * b_])
}

/// Linear sRGB to OkHSL `[h, s, l]`. Grey has no hue: it comes back as 0,
/// with saturation 0.
pub fn okhsl_from_linear(rgb: [f64; 3]) -> [f64; 3] {
    let [big_l, a, b] = oklab_from_linear(rgb);
    let l = toe(big_l);
    let c = a.hypot(b);
    if c < 1e-7 || big_l <= 0.0 || big_l >= 1.0 {
        return [0.0, 0.0, l.clamp(0.0, 1.0)];
    }
    let (a_, b_) = (a / c, b / c);
    let h = 0.5 + 0.5 * (-b).atan2(-a) / std::f64::consts::PI;
    let (c_0, c_mid, c_max) = chromas(big_l, a_, b_);
    let s = if c < c_mid {
        let k_1 = MID * c_0;
        let k_2 = 1.0 - k_1 / c_mid;
        let t = c / (k_1 + k_2 * c);
        t * MID
    } else {
        let k_0 = c_mid;
        let k_1 = (1.0 - MID) * c_mid * c_mid * MID_INV * MID_INV / c_0;
        let k_2 = 1.0 - k_1 / (c_max - c_mid);
        let t = (c - k_0) / (k_1 + k_2 * (c - k_0));
        MID + (1.0 - MID) * t
    };
    [h, s, l]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close3(a: [f64; 3], b: [f64; 3], tol: f64) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < tol)
    }

    #[test]
    fn oklab_matches_its_published_values() {
        // From Ottosson's post: linear sRGB white and the primaries.
        assert!(close3(oklab_from_linear([1.0, 1.0, 1.0]), [1.0, 0.0, 0.0], 1e-4));
        assert!(close3(oklab_from_linear([1.0, 0.0, 0.0]), [0.627_955, 0.224_863, 0.125_846], 1e-4));
        assert!(close3(oklab_from_linear([0.0, 1.0, 0.0]), [0.866_440, -0.233_888, 0.179_498], 1e-4));
        assert!(close3(oklab_from_linear([0.0, 0.0, 1.0]), [0.452_014, -0.032_457, -0.311_528], 1e-4));
    }

    #[test]
    fn oklab_round_trips() {
        for rgb in [[0.2, 0.5, 0.9], [0.9, 0.1, 0.05], [0.01, 0.02, 0.03], [1.0, 1.0, 0.0]] {
            assert!(close3(linear_from_oklab(oklab_from_linear(rgb)), rgb, 1e-6));
        }
    }

    #[test]
    fn okhsl_round_trips_over_the_cube() {
        let steps = [0.0, 0.05, 0.2, 0.45, 0.7, 1.0];
        for r in steps {
            for g in steps {
                for b in steps {
                    let rgb = [r, g, b];
                    let back = linear_from_okhsl(okhsl_from_linear(rgb));
                    assert!(close3(back, rgb, 2e-4), "{rgb:?} -> {back:?}");
                }
            }
        }
    }

    #[test]
    fn primaries_are_fully_saturated_and_greys_not() {
        for rgb in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 1.0, 0.0]] {
            let [_, s, _] = okhsl_from_linear(rgb);
            assert!((s - 1.0).abs() < 1e-3, "{rgb:?}: {s}");
        }
        let [_, s, l] = okhsl_from_linear([0.18, 0.18, 0.18]);
        assert!(s < 1e-6);
        // Mid grey reads near the middle, as it looks.
        assert!((0.45..0.6).contains(&l), "{l}");
    }

    #[test]
    fn every_okhsl_colour_is_on_screen() {
        for i in 0..24 {
            for s in [0.0, 0.3, 0.8, 1.0] {
                for l in [0.1, 0.5, 0.9] {
                    let rgb = linear_from_okhsl([i as f64 / 24.0, s, l]);
                    assert!(rgb.iter().all(|v| (-1e-3..=1.0 + 1e-3).contains(v)), "{i} {s} {l}: {rgb:?}");
                }
            }
        }
    }
}
