// SPDX-License-Identifier: MIT OR Apache-2.0
//! Ordered input/output pairs for editable transfer functions. They are
//! stored as numbers, so comp files and param.set use the same format.

use crate::Plain;

pub const MAX_POINTS: usize = 64;
pub const LIMIT: f64 = 65_504.;
pub const MIN_STEP: f64 = 0.000001;

#[must_use]
pub fn value(points: &[[f64; 2]]) -> Plain {
    Plain::List(points.iter().map(|p| Plain::floats(*p)).collect())
}

/// Check in the editor's precision and again in render precision. Distinct
/// f64 values can become the same f32 input, especially in HDR highlights.
pub fn points(value: &Plain) -> Result<Vec<[f64; 2]>, String> {
    let rows = value.as_list().ok_or("expected a list of [input, output] pairs")?;
    if !(2..=MAX_POINTS).contains(&rows.len()) {
        return Err(format!("a curve needs 2 to {MAX_POINTS} points"));
    }
    let mut prev = f64::NEG_INFINITY;
    let mut points = Vec::with_capacity(rows.len());
    for (i, pair) in rows.iter().enumerate() {
        let bad = || format!("point {} needs two finite numbers within ±{LIMIT}", i + 1);
        let Some([x, y]) = pair.as_list() else { return Err(bad()) };
        let read = |v: &Plain| v.as_f64().filter(|v| v.abs() <= LIMIT).ok_or_else(bad);
        let (x, y) = (read(x)?, read(y)?);
        if x - prev < MIN_STEP || (x as f32) <= prev as f32 {
            return Err(format!("point {} needs a distinct input greater than the previous input", i + 1));
        }
        points.push([x, y]);
        prev = x;
    }
    Ok(points)
}
