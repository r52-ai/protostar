// SPDX-License-Identifier: MIT OR Apache-2.0
//! IEEE half floats, for tiles held as `rgba16float` (ADR 0015).

/// `v` as a half float's bits, rounded to nearest, ties to even, as the
/// GPU rounds when it stores one.
#[must_use]
pub fn to_half(v: f32) -> u16 {
    let x = v.to_bits();
    let sign = ((x >> 16) & 0x8000) as u16;
    let exp = ((x >> 23) & 0xff) as i32;
    let man = x & 0x7f_ffff;
    if exp == 0xff {
        // Infinity, or NaN kept quiet.
        return sign | 0x7c00 | if man != 0 { 0x200 } else { 0 };
    }
    let e = exp - 127 + 15;
    if e >= 0x1f {
        return sign | 0x7c00;
    }
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        // Subnormal: shift the mantissa, with its hidden bit, into place.
        let m = man | 0x80_0000;
        let shift = (14 - e) as u32;
        let half = 1u32 << (shift - 1);
        let rest = m & ((1 << shift) - 1);
        let mut h = m >> shift;
        if rest > half || (rest == half && h & 1 == 1) {
            h += 1;
        }
        return sign | h as u16;
    }
    let mut h = ((e as u32) << 10) | (man >> 13);
    let rest = man & 0x1fff;
    if rest > 0x1000 || (rest == 0x1000 && h & 1 == 1) {
        // A carry into the exponent is right, up to infinity.
        h += 1;
    }
    sign | h as u16
}

/// Pack adjacent samples into little-endian GPU texels. The slice
/// converter can use the host's vector instructions. Keep the same signed
/// quiet NaN encoding as the scalar conversion, regardless of the backend.
pub(crate) fn pack(samples: &[f32]) -> Vec<u8> {
    use ::half::{f16, slice::HalfFloatSliceExt};
    let mut bytes = vec![[0; 2]; samples.len()];
    let mut scratch = [f16::ZERO; 1024];
    for (src, dst) in samples.chunks(1024).zip(bytes.chunks_mut(1024)) {
        let half = &mut scratch[..src.len()];
        half.convert_from_f32_slice(src);
        for (out, value) in dst.iter_mut().zip(half.iter()) {
            let bits = value.to_bits();
            let bits = if bits & 0x7fff > 0x7c00 { (bits & 0x8000) | 0x7e00 } else { bits };
            *out = bits.to_le_bytes();
        }
    }
    bytes.into_flattened()
}

/// A half float's bits as an `f32`.
#[must_use]
pub fn from_half(h: u16) -> f32 {
    let sign = u32::from(h & 0x8000) << 16;
    let exp = u32::from((h >> 10) & 0x1f);
    let man = u32::from(h & 0x3ff);
    let bits = match (exp, man) {
        (0, 0) => sign,
        (0, _) => {
            // Subnormal: normalise.
            let mut e = 127 - 15 + 1;
            let mut m = man;
            while m & 0x400 == 0 {
                m <<= 1;
                e -= 1;
            }
            sign | ((e as u32) << 23) | ((m & 0x3ff) << 13)
        }
        (0x1f, 0) => sign | 0x7f80_0000,
        (0x1f, _) => sign | 0x7fc0_0000 | (man << 13),
        _ => sign | ((exp + 127 - 15) << 23) | (man << 13),
    };
    f32::from_bits(bits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_upload_matches_scalar_bits_including_ties_and_exceptional_values() {
        let mut pixels = Vec::new();
        for h in 0..=u16::MAX {
            let v = from_half(h);
            pixels.push(v);
            // Also cover midpoints, subnormal rounding and overflow.
            let tie = (v + from_half(h.wrapping_add(1))) * 0.5;
            pixels.extend([tie.next_down(), tie, tie.next_up()]);
        }
        pixels.extend([65520., -65520., f32::MIN_POSITIVE, f32::from_bits(0xffaa_1234), f32::from_bits(0x7fff_f123)]);
        let bytes = super::pack(&pixels);
        assert_eq!(bytes.len(), pixels.len() * 2);
        for (&v, b) in pixels.iter().zip(bytes.as_chunks::<2>().0) {
            assert_eq!(u16::from_le_bytes(*b), to_half(v), "{v}");
        }
    }

    #[test]
    fn round_trips_and_rounds() {
        for v in [0.0f32, 1.0, -2.5, 0.18, 65504.0, 6.1e-5, 5.96e-8, 1e-3, 3.25] {
            let back = from_half(to_half(v));
            assert!((back - v).abs() <= v.abs() * 1e-3 + 6e-8, "{v} → {back}");
        }
        assert_eq!(to_half(1.0), 0x3c00);
        assert_eq!(to_half(65520.0), 0x7c00, "rounds up to infinity");
        assert_eq!(from_half(to_half(f32::INFINITY)), f32::INFINITY);
        // Every half survives the trip.
        for h in 0..=0xffffu16 {
            let v = from_half(h);
            if !v.is_nan() {
                assert_eq!(to_half(v), h, "{h:#x}");
            }
        }
    }
}
