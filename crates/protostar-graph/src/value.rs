// SPDX-License-Identifier: MIT OR Apache-2.0
//! Parameter values: a constant, keys, an expression, or one value per
//! component (data model, Parameters and values; ADR 0006).
//!
//! Between two keys a number follows a cubic Bezier curve, ported from
//! r52Protostar's keyframes (r52 ADRs 0014, 0015). Each side of a key says how
//! the curve leaves or arrives: in a straight line, easing, passing smoothly
//! through, or (out side only) holding still. An ease is stored as an
//! influence, how far into the segment its handle reaches, and a speed, the
//! slope at the key in value per frame (0 eases to a stop). They become Bezier
//! handles here, at evaluation. Before the first key the value is the first
//! key's, and after the last the last key's. Values that are not numbers
//! (strings, choices, switches) hold from one key to the next. Values made
//! of lists and maps, such as Roto's shapes, follow the curve number by
//! number when two keys have the same structure (the same keys, lists of
//! the same lengths), and hold otherwise (ADR 0023).

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::id::Id;

/// Two frames closer than this are the same frame.
pub const SAME_FRAME: f64 = 1e-6;

/// The shortest ease handle, as a fraction of the segment: 0.1%.
pub const MIN_INFLUENCE: f64 = 0.001;

/// The influence of a side that is not an ease, and of a new ease: a third.
pub const DEFAULT_INFLUENCE: f64 = 1.0 / 3.0;

/// One value, as JSON holds it. Integers and floats stay apart (`1` and
/// `1.0`), so a file reads back to the same bytes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Plain {
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    List(Vec<Plain>),
    /// Named values, a JSON object, its keys in order (ADR 0023).
    Map(BTreeMap<String, Plain>),
}

impl Plain {
    /// The value as one number, if it is one.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Plain::Int(i) => Some(*i as f64),
            Plain::Float(f) => Some(*f),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Plain::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Plain::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// The value as its components, if it is a number or a list of numbers.
    pub fn numbers(&self) -> Option<Vec<f64>> {
        match self {
            Plain::List(items) => items.iter().map(Plain::as_f64).collect(),
            other => other.as_f64().map(|x| vec![x]),
        }
    }

    /// The value under `key`, if this is a map holding one.
    pub fn get(&self, key: &str) -> Option<&Plain> {
        match self {
            Plain::Map(m) => m.get(key),
            _ => None,
        }
    }

    /// The items, if this is a list.
    pub fn as_list(&self) -> Option<&[Plain]> {
        match self {
            Plain::List(items) => Some(items),
            _ => None,
        }
    }

    /// Whether `self` and `other` have the same structure: numbers where
    /// the other has numbers, the same kind of everything else, lists of
    /// the same lengths and maps with the same keys.
    fn same_structure(&self, other: &Plain) -> bool {
        match (self, other) {
            (Plain::Int(_) | Plain::Float(_), Plain::Int(_) | Plain::Float(_))
            | (Plain::Bool(_), Plain::Bool(_))
            | (Plain::Str(_), Plain::Str(_)) => true,
            (Plain::List(a), Plain::List(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.same_structure(b)),
            (Plain::Map(a), Plain::Map(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|((ka, a), (kb, b))| ka == kb && a.same_structure(b))
            }
            _ => false,
        }
    }

    /// Every number in the value, in order.
    fn leaves(&self, out: &mut Vec<f64>) {
        match self {
            Plain::Int(_) | Plain::Float(_) => out.extend(self.as_f64()),
            Plain::List(items) => items.iter().for_each(|i| i.leaves(out)),
            Plain::Map(m) => m.values().for_each(|i| i.leaves(out)),
            Plain::Bool(_) | Plain::Str(_) => {}
        }
    }

    /// This value with its numbers taken from `numbers` in order; an
    /// integer is rounded.
    fn with_leaves(&self, numbers: &mut impl Iterator<Item = f64>) -> Plain {
        match self {
            Plain::Int(_) => Plain::Int(numbers.next().unwrap_or(0.0).round() as i64),
            Plain::Float(_) => Plain::Float(numbers.next().unwrap_or(0.0)),
            Plain::List(items) => Plain::List(items.iter().map(|i| i.with_leaves(numbers)).collect()),
            Plain::Map(m) => Plain::Map(m.iter().map(|(k, v)| (k.clone(), v.with_leaves(numbers))).collect()),
            other => other.clone(),
        }
    }

    /// A list of floats.
    pub fn floats(values: impl IntoIterator<Item = f64>) -> Plain {
        Plain::List(values.into_iter().map(Plain::Float).collect())
    }
}

impl From<f64> for Plain {
    fn from(x: f64) -> Self {
        Plain::Float(x)
    }
}

impl From<i64> for Plain {
    fn from(x: i64) -> Self {
        Plain::Int(x)
    }
}

impl From<bool> for Plain {
    fn from(x: bool) -> Self {
        Plain::Bool(x)
    }
}

impl From<&str> for Plain {
    fn from(x: &str) -> Self {
        Plain::Str(x.to_string())
    }
}

/// How the value changes on one side of a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Interp {
    /// A straight line toward the neighbouring key. New keys are linear.
    #[default]
    Linear,
    /// Arrives or leaves at the ease's speed, its handle reaching the ease's
    /// influence into the segment.
    Ease,
    /// Passes through the key without a corner, sloping as the line from the
    /// previous key to the next does.
    Smooth,
    /// Out side only: keeps the key's value until the next key, then jumps.
    /// On the in side it counts as linear.
    Hold,
}

/// An ease on one side of a key.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Ease {
    /// How far into the segment the handle reaches, as a fraction of its
    /// length, from [`MIN_INFLUENCE`] to 1.
    pub influence: f64,
    /// The slope at the key, in value per frame; 0 eases to a stop.
    pub speed: f64,
}

impl Default for Ease {
    fn default() -> Self {
        Self { influence: DEFAULT_INFLUENCE, speed: 0.0 }
    }
}

/// A value set at a frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Key {
    pub id: Id,
    /// Frames are `f64`: keys may sit between frames.
    pub frame: f64,
    pub value: Plain,
    /// How the curve arrives at this key.
    #[serde(rename = "in", default)]
    pub in_interp: Interp,
    /// How the curve leaves this key.
    #[serde(rename = "out", default)]
    pub out_interp: Interp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ease_in: Option<Ease>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ease_out: Option<Ease>,
}

impl Key {
    /// A key, linear on both sides.
    pub fn new(id: Id, frame: f64, value: impl Into<Plain>) -> Self {
        Self {
            id,
            frame,
            value: value.into(),
            in_interp: Interp::Linear,
            out_interp: Interp::Linear,
            ease_in: None,
            ease_out: None,
        }
    }

    /// The same key with the given interpolation on each side.
    pub fn with_interp(mut self, in_interp: Interp, out_interp: Interp) -> Self {
        self.in_interp = in_interp;
        self.out_interp = out_interp;
        self
    }
}

/// What a parameter holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ParamValue {
    /// One value at every frame: a curve with no keys.
    Const(Plain),
    /// Keys in frame order, never two on the same frame.
    Keys(Vec<Key>),
    /// An expression ([`crate::expr`]). Stored as text.
    Expr(String),
    /// Separate dimensions: one value per component of a `vec*` or `colour`.
    Split(Vec<ParamValue>),
}

impl ParamValue {
    pub fn constant(value: impl Into<Plain>) -> Self {
        ParamValue::Const(value.into())
    }

    /// The value at `frame`, or `None` for an expression, whose names only
    /// the comp knows ([`Comp::value_at`](crate::Comp::value_at)), or a list
    /// of keys with none in it.
    pub fn at(&self, frame: f64) -> Option<Plain> {
        match self {
            ParamValue::Const(v) => Some(v.clone()),
            ParamValue::Keys(keys) => keys_at(keys, frame),
            ParamValue::Expr(_) => None,
            ParamValue::Split(parts) => {
                let numbers: Option<Vec<f64>> = parts.iter().map(|p| p.at(frame).and_then(|v| v.as_f64())).collect();
                numbers.map(Plain::floats)
            }
        }
    }

    /// Whether it is an expression, or split with one in a dimension.
    #[must_use]
    pub fn has_expr(&self) -> bool {
        match self {
            ParamValue::Expr(_) => true,
            ParamValue::Split(parts) => parts.iter().any(ParamValue::has_expr),
            ParamValue::Const(_) | ParamValue::Keys(_) => false,
        }
    }

    /// This with the text of every expression in it changed by `f`.
    #[must_use]
    pub fn with_text(&self, f: &dyn Fn(&str) -> String) -> Self {
        match self {
            ParamValue::Expr(t) => ParamValue::Expr(f(t)),
            ParamValue::Split(parts) => ParamValue::Split(parts.iter().map(|p| p.with_text(f)).collect()),
            v => v.clone(),
        }
    }

    /// Every key in the value, including those inside split components.
    pub fn keys(&self) -> Vec<&Key> {
        match self {
            ParamValue::Keys(keys) => keys.iter().collect(),
            ParamValue::Split(parts) => parts.iter().flat_map(ParamValue::keys).collect(),
            ParamValue::Const(_) | ParamValue::Expr(_) => Vec::new(),
        }
    }
}

/// The value of `keys`, in frame order, at `frame`.
fn keys_at(keys: &[Key], frame: f64) -> Option<Plain> {
    let first = keys.first()?;
    // The key holding at this frame, for values that don't follow a curve.
    let held = &keys[keys.partition_point(|k| k.frame <= frame + SAME_FRAME).saturating_sub(1)].value;
    let numbers: Option<Vec<Vec<f64>>> = keys.iter().map(|k| k.value.numbers()).collect();
    match numbers {
        Some(values) if values.iter().all(|v| v.len() == values[0].len()) => {
            let result = numbers_at(keys, &values, frame);
            Some(match &first.value {
                Plain::List(_) => Plain::floats(result),
                Plain::Int(_) => Plain::Int(result[0].round() as i64),
                _ => Plain::Float(result[0]),
            })
        }
        // Lists and maps of the same structure follow the curve number by
        // number; anything that isn't a number holds.
        _ if matches!(first.value, Plain::List(_) | Plain::Map(_))
            && keys.iter().all(|k| k.value.same_structure(&first.value)) =>
        {
            let values: Vec<Vec<f64>> = keys
                .iter()
                .map(|k| {
                    let mut v = Vec::new();
                    k.value.leaves(&mut v);
                    v
                })
                .collect();
            if values[0].is_empty() {
                return Some(held.clone());
            }
            Some(held.with_leaves(&mut numbers_at(keys, &values, frame).into_iter()))
        }
        // Not numbers: hold each key's value until the next.
        _ => Some(held.clone()),
    }
}

/// The components at `frame` of keys whose values are `values`.
fn numbers_at(keys: &[Key], values: &[Vec<f64>], frame: f64) -> Vec<f64> {
    let last = keys.len() - 1;
    if frame <= keys[0].frame {
        return values[0].clone();
    }
    if frame >= keys[last].frame {
        return values[last].clone();
    }
    // keys[j] is on or before the frame and keys[j + 1] after it.
    let j = keys.partition_point(|k| k.frame <= frame) - 1;
    let (a, b) = (&keys[j], &keys[j + 1]);
    if a.out_interp == Interp::Hold {
        return values[j].clone();
    }
    let out_inf = influence(a.out_interp, a.ease_out);
    let in_inf = influence(b.in_interp, b.ease_in);
    let s = (frame - a.frame) / (b.frame - a.frame);
    let u = segment_param(out_inf, in_inf, s);
    (0..values[j].len()).map(|c| bezier(segment(keys, values, j, c), u)).collect()
}

/// How far into the segment a side's handle reaches.
fn influence(interp: Interp, ease: Option<Ease>) -> f64 {
    match (interp, ease) {
        (Interp::Ease, Some(e)) if e.influence.is_finite() => e.influence.clamp(MIN_INFLUENCE, 1.0),
        _ => DEFAULT_INFLUENCE,
    }
}

/// The slope through key `j`, in value per frame, for a smooth side: from the
/// previous key to the next, or toward the one neighbour at either end.
fn slope(keys: &[Key], values: &[Vec<f64>], j: usize, c: usize) -> f64 {
    let prev = j.checked_sub(1);
    let next = (j + 1 < keys.len()).then_some(j + 1);
    let through = |p: usize, n: usize| (values[n][c] - values[p][c]) / (keys[n].frame - keys[p].frame);
    match (prev, next) {
        (Some(p), Some(n)) => through(p, n),
        (None, Some(n)) => through(j, n),
        (Some(p), None) => through(p, j),
        (None, None) => 0.0,
    }
}

/// The four value control points of component `c` between keys `j` and `j + 1`.
fn segment(keys: &[Key], values: &[Vec<f64>], j: usize, c: usize) -> [f64; 4] {
    let (a, b) = (&keys[j], &keys[j + 1]);
    let (y0, y3) = (values[j][c], values[j + 1][c]);
    let dt = b.frame - a.frame;
    let y1 = match a.out_interp {
        Interp::Ease => {
            let e = a.ease_out.unwrap_or_default();
            y0 + e.speed * influence(Interp::Ease, Some(e)) * dt
        }
        Interp::Smooth => y0 + slope(keys, values, j, c) * dt / 3.0,
        Interp::Linear | Interp::Hold => y0 + (y3 - y0) / 3.0,
    };
    let y2 = match b.in_interp {
        Interp::Ease => {
            let e = b.ease_in.unwrap_or_default();
            y3 - e.speed * influence(Interp::Ease, Some(e)) * dt
        }
        Interp::Smooth => y3 - slope(keys, values, j + 1, c) * dt / 3.0,
        Interp::Linear | Interp::Hold => y3 - (y3 - y0) / 3.0,
    };
    [y0, y1, y2, y3]
}

/// A cubic Bezier through control points `p` at parameter `t`.
fn bezier(p: [f64; 4], t: f64) -> f64 {
    if p == [p[0]; 4] {
        // Two keys of one value hold it exactly: rounding would take a 1
        // past 1.
        return p[0];
    }
    let m = 1.0 - t;
    m * m * m * p[0] + 3.0 * m * m * t * p[1] + 3.0 * m * t * t * p[2] + t * t * t * p[3]
}

/// The curve parameter at which a segment reaches `s`, the fraction of its
/// length in time. In time the segment runs 0, `out_inf`, `1 - in_inf`, 1:
/// with both at a third that is a straight line and the parameter is `s`.
/// Otherwise it is found by bisection, which is safe because with every
/// influence between 0 and 1 time never runs backward along the curve.
fn segment_param(out_inf: f64, in_inf: f64, s: f64) -> f64 {
    if (out_inf - DEFAULT_INFLUENCE).abs() < 1e-12 && (in_inf - DEFAULT_INFLUENCE).abs() < 1e-12 {
        return s;
    }
    let x = [0.0, out_inf, 1.0 - in_inf, 1.0];
    let (mut lo, mut hi) = (0.0, 1.0);
    // Each step halves the interval: 60 steps reach double precision.
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        if bezier(x, mid) < s {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::IdKind;

    fn kid(n: u32) -> Id {
        Id::new(IdKind::Key, n).unwrap()
    }

    #[track_caller]
    fn assert_close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "{a} is not {b}");
    }

    fn at(v: &ParamValue, frame: f64) -> f64 {
        v.at(frame).unwrap().as_f64().unwrap()
    }

    /// A number that doesn't change between two keys doesn't change by a
    /// rounding either.
    #[test]
    fn between_two_keys_of_one_value_it_is_that_value() {
        let keys = ParamValue::Keys(vec![Key::new(kid(1), 1001.0, 1.0), Key::new(kid(2), 1024.0, 1.0)]);
        for f in 1001..=1024 {
            assert_eq!(at(&keys, f64::from(f)), 1.0, "at {f}");
        }
    }

    /// Shapes with the same structure move number by number; text holds;
    /// a different structure holds the whole value.
    #[test]
    fn lists_and_maps_of_one_structure_follow_the_curve() {
        let shape = |x: f64, name: &str| -> Plain {
            serde_json::from_str(&format!(
                r#"[{{"name": "{name}", "points": [[{x}, 0.0], [10.0, 0.0]], "invert": false}}]"#
            ))
            .unwrap()
        };
        let keys =
            ParamValue::Keys(vec![Key::new(kid(1), 0.0, shape(0.0, "a")), Key::new(kid(2), 10.0, shape(4.0, "b"))]);
        assert_eq!(keys.at(5.0).unwrap(), shape(2.0, "a"));
        assert_eq!(keys.at(10.0).unwrap(), shape(4.0, "b"));
        let three: Plain = serde_json::from_str(
            r#"[{"name": "b", "points": [[4.0, 0.0], [10.0, 0.0], [5.0, 5.0]], "invert": false}]"#,
        )
        .unwrap();
        let held =
            ParamValue::Keys(vec![Key::new(kid(1), 0.0, shape(0.0, "a")), Key::new(kid(2), 10.0, three.clone())]);
        assert_eq!(held.at(5.0).unwrap(), shape(0.0, "a"));
        assert_eq!(held.at(10.0).unwrap(), three);
    }

    fn two_keys(out: Interp, inn: Interp) -> ParamValue {
        ParamValue::Keys(vec![
            Key::new(kid(1), 0.0, 0.0).with_interp(Interp::Linear, out),
            Key::new(kid(2), 10.0, 10.0).with_interp(inn, Interp::Linear),
        ])
    }

    #[test]
    fn a_constant_is_the_same_everywhere() {
        let v = ParamValue::constant(0.8);
        assert_eq!(v.at(-5.0), Some(Plain::Float(0.8)));
        assert_eq!(v.at(1e6), Some(Plain::Float(0.8)));
    }

    #[test]
    fn linear_is_a_straight_line_and_the_ends_hold() {
        let v = two_keys(Interp::Linear, Interp::Linear);
        for f in [0.0, 2.5, 5.0, 7.25, 10.0] {
            assert_close(at(&v, f), f);
        }
        assert_close(at(&v, -3.0), 0.0);
        assert_close(at(&v, 13.0), 10.0);
    }

    #[test]
    fn hold_keeps_the_value_until_the_next_key() {
        let v = two_keys(Interp::Hold, Interp::Linear);
        assert_close(at(&v, 9.99), 0.0);
        assert_close(at(&v, 10.0), 10.0);
    }

    #[test]
    fn an_ease_at_speed_zero_starts_flat_and_is_symmetric() {
        let v = two_keys(Interp::Ease, Interp::Ease);
        assert!(at(&v, 1.0) < 1.0, "an ease starts slower than a line");
        assert_close(at(&v, 5.0), 5.0);
        assert_close(at(&v, 2.0) + at(&v, 8.0), 10.0);
    }

    #[test]
    fn an_ease_with_the_lines_speed_is_the_line() {
        // A linear segment from 0 to 10 over 10 frames has speed 1.
        let mut v = two_keys(Interp::Ease, Interp::Ease);
        if let ParamValue::Keys(keys) = &mut v {
            keys[0].ease_out = Some(Ease { influence: DEFAULT_INFLUENCE, speed: 1.0 });
            keys[1].ease_in = Some(Ease { influence: DEFAULT_INFLUENCE, speed: 1.0 });
        }
        for f in [0.0, 1.0, 3.3, 5.0, 9.0] {
            assert_close(at(&v, f), f);
        }
    }

    #[test]
    fn a_long_influence_eases_more_slowly() {
        let mut v = two_keys(Interp::Ease, Interp::Linear);
        let third = at(&v, 2.0);
        if let ParamValue::Keys(keys) = &mut v {
            keys[0].ease_out = Some(Ease { influence: 0.9, speed: 0.0 });
        }
        assert!(at(&v, 2.0) < third);
    }

    #[test]
    fn smooth_passes_through_a_middle_key_without_a_corner() {
        let v = ParamValue::Keys(vec![
            Key::new(kid(1), 0.0, 0.0),
            Key::new(kid(2), 10.0, 10.0).with_interp(Interp::Smooth, Interp::Smooth),
            Key::new(kid(3), 20.0, 30.0),
        ]);
        let h = 1e-4;
        let left = (at(&v, 10.0) - at(&v, 10.0 - h)) / h;
        let right = (at(&v, 10.0 + h) - at(&v, 10.0)) / h;
        assert!((left - right).abs() < 1e-2, "slopes {left} and {right}");
        // The line from the first key to the last: 30 over 20 frames.
        assert!((left - 1.5).abs() < 1e-2, "slope {left}");
    }

    #[test]
    fn components_share_one_set_of_keys() {
        let v = ParamValue::Keys(vec![
            Key::new(kid(1), 0.0, Plain::floats([0.0, 10.0])),
            Key::new(kid(2), 10.0, Plain::floats([10.0, 0.0])),
        ]);
        assert_eq!(v.at(2.5), Some(Plain::floats([2.5, 7.5])));
    }

    #[test]
    fn split_dimensions_evaluate_each_component() {
        let v = ParamValue::Split(vec![
            two_keys(Interp::Linear, Interp::Linear),
            ParamValue::constant(3.0),
            ParamValue::constant(Plain::Int(4)),
        ]);
        assert_eq!(v.at(5.0), Some(Plain::floats([5.0, 3.0, 4.0])));
    }

    #[test]
    fn values_that_are_not_numbers_hold() {
        let v = ParamValue::Keys(vec![Key::new(kid(1), 0.0, "box"), Key::new(kid(2), 10.0, "gaussian")]);
        assert_eq!(v.at(-1.0), Some(Plain::from("box")));
        assert_eq!(v.at(9.0), Some(Plain::from("box")));
        assert_eq!(v.at(10.0), Some(Plain::from("gaussian")));
    }

    #[test]
    fn integer_keys_give_integers() {
        let v = ParamValue::Keys(vec![Key::new(kid(1), 0.0, Plain::Int(0)), Key::new(kid(2), 10.0, Plain::Int(10))]);
        assert_eq!(v.at(4.6), Some(Plain::Int(5)));
    }

    #[test]
    fn an_expression_has_no_value_without_its_comp() {
        assert_eq!(ParamValue::Expr("Grade1.gain * 2".into()).at(1.0), None);
    }

    #[test]
    fn values_read_back_as_written() {
        let text = r#"{"keys":[{"id":"k_02b1d4","frame":1001.0,"value":0.2,"in":"linear","out":"ease","ease_out":{"influence":0.333,"speed":0.0}}]}"#;
        let v: ParamValue = serde_json::from_str(text).unwrap();
        assert_eq!(serde_json::to_string(&v).unwrap(), text);
        for text in [r#"{"const":1}"#, r#"{"const":1.0}"#, r#"{"const":[1.0,0.5,0.25,1.0]}"#, r#"{"expr":"frame"}"#] {
            let v: ParamValue = serde_json::from_str(text).unwrap();
            assert_eq!(serde_json::to_string(&v).unwrap(), text);
        }
    }
}
