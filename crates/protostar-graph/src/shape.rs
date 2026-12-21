// SPDX-License-Identifier: MIT OR Apache-2.0
//! Roto's shapes, the value of a `shapes` parameter (data model, Parameters
//! and values; ADR 0023).
//!
//! A `shapes` value is a list of closed shapes, each a JSON object:
//!
//! ```json
//! { "name": "garbage",
//!   "points": [[100, 80], [400, 80, -20, 0, 20, 0], [400, 300], [100, 300]],
//!   "feather": 10, "feather_type": "linear", "falloff": 1,
//!   "feather_points": [[0, 0], [5, -5], [0, 0], [0, 0]],
//!   "opacity": 1, "invert": false, "enabled": true }
//! ```
//!
//! A point is `[x, y]`, a corner, or `[x, y, in_x, in_y, out_x, out_y]`,
//! its tangents as offsets from the point: `in` toward the point before,
//! `out` toward the point after. Coordinates are format pixels, x right
//! and y down. The last point joins the first.
//!
//! `feather` moves the whole feather curve out (positive) or in
//! (negative), in pixels. `feather_points` moves each point's feather
//! point by `[dx, dy]`, its tangents the point's own unless given as four
//! more numbers. Between the shape and its feather curve the matte ramps
//! from 1 to 0, shaped by `feather_type` (linear, smooth0, smooth1 or
//! smooth, Nuke's four) raised to `falloff`.
//!
//! Only `points` is required. The comp stores every field, defaults filled
//! in and points written out in full, so two keys of the same shape have
//! the same structure and its points move smoothly between them.

use std::collections::BTreeMap;

use crate::value::Plain;

/// Nuke's four feather curves, from the feather's outer edge (0) to the
/// shape (1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FeatherType {
    /// `t`.
    #[default]
    Linear,
    /// `t²`: slow to start, from outside.
    Smooth0,
    /// `1 − (1 − t)²`: quick to start.
    Smooth1,
    /// `3t² − 2t³`: slow at both ends.
    Smooth,
}

impl FeatherType {
    pub const NAMES: [&'static str; 4] = ["linear", "smooth0", "smooth1", "smooth"];

    pub fn as_str(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    fn parse(s: &str) -> Option<Self> {
        [Self::Linear, Self::Smooth0, Self::Smooth1, Self::Smooth].into_iter().find(|t| t.as_str() == s)
    }

    /// The curve at `t`, 0 to 1.
    #[must_use]
    pub fn at(self, t: f64) -> f64 {
        match self {
            Self::Linear => t,
            Self::Smooth0 => t * t,
            Self::Smooth1 => 1.0 - (1.0 - t) * (1.0 - t),
            Self::Smooth => t * t * (3.0 - 2.0 * t),
        }
    }
}

/// A point and its tangents, as offsets from it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub at: [f64; 2],
    pub tangent_in: [f64; 2],
    pub tangent_out: [f64; 2],
}

impl Point {
    /// The point and its tangents times `k`.
    #[must_use]
    pub fn scaled(self, k: f64) -> Self {
        let m = |[x, y]: [f64; 2]| [x * k, y * k];
        Self { at: m(self.at), tangent_in: m(self.tangent_in), tangent_out: m(self.tangent_out) }
    }

    fn numbers(self) -> [f64; 6] {
        let ([x, y], [ix, iy], [ox, oy]) = (self.at, self.tangent_in, self.tangent_out);
        [x, y, ix, iy, ox, oy]
    }
}

/// One shape.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub name: Option<String>,
    pub points: Vec<Point>,
    /// Each point's feather point: `at` its offset from the point, the
    /// tangents its own.
    pub feather_points: Vec<Point>,
    pub feather: f64,
    pub feather_type: FeatherType,
    pub falloff: f64,
    pub opacity: f64,
    pub invert: bool,
    pub enabled: bool,
}

const FIELDS: [&str; 9] =
    ["name", "points", "feather_points", "feather", "feather_type", "falloff", "opacity", "invert", "enabled"];

impl Shape {
    /// A shape from its JSON object; `which` names it in errors.
    ///
    /// # Errors
    /// A sentence finishing "<node>.<param> …" when the object isn't a shape.
    pub fn from_plain(v: &Plain, which: &str) -> Result<Self, String> {
        let Plain::Map(m) = v else {
            return Err(format!("needs {which} to be an object with points, not a {}", kind(v)));
        };
        if let Some(k) = m.keys().find(|k| !FIELDS.contains(&k.as_str())) {
            return Err(format!("has {which} with a field {k:?}; a shape's fields are {}", FIELDS.join(", ")));
        }
        let number = |key: &str, default: f64| -> Result<f64, String> {
            match m.get(key) {
                None => Ok(default),
                Some(p) => p
                    .as_f64()
                    .filter(|x| x.is_finite())
                    .ok_or_else(|| format!("needs {which}'s {key} to be a finite number")),
            }
        };
        let boolean = |key: &str, default: bool| -> Result<bool, String> {
            m.get(key).map_or(Ok(default), |p| {
                p.as_bool().ok_or_else(|| format!("needs {which}'s {key} to be true or false"))
            })
        };
        let name = match m.get("name") {
            None => None,
            Some(p) => Some(p.as_str().ok_or_else(|| format!("needs {which}'s name to be text"))?.to_owned()),
        };
        let points =
            point_list(m.get("points").ok_or_else(|| format!("needs {which} to have points"))?, which, "points")?;
        if points.len() < 2 {
            return Err(format!("needs {which} to have at least 2 points, not {}", points.len()));
        }
        let feather_points = match m.get("feather_points") {
            None => points.iter().map(|p| Point { at: [0.0; 2], ..*p }).collect(),
            Some(v) => {
                let items = v.as_list().ok_or_else(|| format!("needs {which}'s feather_points to be a list"))?;
                if items.len() != points.len() {
                    return Err(format!(
                        "needs {which} to have one feather point per point: {} points, {} feather points",
                        points.len(),
                        items.len()
                    ));
                }
                items
                    .iter()
                    .zip(&points)
                    .enumerate()
                    .map(|(i, (item, p))| {
                        let mut f = point(item, which, "feather_points", i)?;
                        if item.as_list().is_some_and(|l| l.len() == 2) {
                            (f.tangent_in, f.tangent_out) = (p.tangent_in, p.tangent_out);
                        }
                        Ok(f)
                    })
                    .collect::<Result<_, String>>()?
            }
        };
        let feather_type = match m.get("feather_type") {
            None => FeatherType::default(),
            Some(p) => p.as_str().and_then(FeatherType::parse).ok_or_else(|| {
                format!("needs {which}'s feather_type to be one of {}", FeatherType::NAMES.join(", "))
            })?,
        };
        let falloff = number("falloff", 1.0)?;
        if falloff < 0.0 {
            return Err(format!("needs {which}'s falloff to be 0 or more, not {falloff}"));
        }
        let opacity = number("opacity", 1.0)?;
        if !(0.0..=1.0).contains(&opacity) {
            return Err(format!("needs {which}'s opacity to be from 0 to 1, not {opacity}"));
        }
        Ok(Self {
            name,
            points,
            feather_points,
            feather: number("feather", 0.0)?,
            feather_type,
            falloff,
            opacity,
            invert: boolean("invert", false)?,
            enabled: boolean("enabled", true)?,
        })
    }

    /// The shape with every distance times `k`: its points, tangents,
    /// feather points and feather. A proxy render draws it at `k` = ½ or ¼.
    #[must_use]
    pub fn scaled(&self, k: f64) -> Self {
        Self {
            points: self.points.iter().map(|p| p.scaled(k)).collect(),
            feather_points: self.feather_points.iter().map(|p| p.scaled(k)).collect(),
            feather: self.feather * k,
            ..self.clone()
        }
    }

    /// The shape as the comp stores it: every field, every point in full.
    #[must_use]
    pub fn to_plain(&self) -> Plain {
        let points = |ps: &[Point]| Plain::List(ps.iter().map(|p| Plain::floats(p.numbers())).collect());
        let mut m = BTreeMap::new();
        if let Some(n) = &self.name {
            m.insert("name".to_owned(), Plain::Str(n.clone()));
        }
        m.insert("points".to_owned(), points(&self.points));
        m.insert("feather_points".to_owned(), points(&self.feather_points));
        m.insert("feather".to_owned(), Plain::Float(self.feather));
        m.insert("feather_type".to_owned(), Plain::Str(self.feather_type.as_str().to_owned()));
        m.insert("falloff".to_owned(), Plain::Float(self.falloff));
        m.insert("opacity".to_owned(), Plain::Float(self.opacity));
        m.insert("invert".to_owned(), Plain::Bool(self.invert));
        m.insert("enabled".to_owned(), Plain::Bool(self.enabled));
        Plain::Map(m)
    }
}

/// The shapes in a `shapes` value.
///
/// # Errors
/// A sentence finishing "<node>.<param> …" when it isn't a list of shapes.
pub fn shapes(v: &Plain) -> Result<Vec<Shape>, String> {
    let items = v.as_list().ok_or_else(|| format!("takes a list of shapes, not {}", kind(v)))?;
    items.iter().enumerate().map(|(i, s)| Shape::from_plain(s, &format!("shape {}", i + 1))).collect()
}

/// The shapes in a `shapes` value worked out at a frame. An eased curve can
/// pass a little beyond its keys, so an opacity or a falloff that does is
/// held to what it may be, where [`shapes`] would refuse it.
///
/// # Errors
/// As [`shapes`], for anything else.
pub fn shapes_at(v: &Plain) -> Result<Vec<Shape>, String> {
    let items = v.as_list().ok_or_else(|| format!("takes a list of shapes, not {}", kind(v)))?;
    let held = |item: &Plain| match item {
        Plain::Map(m) => {
            let mut m = m.clone();
            for (key, most) in [("opacity", 1.0), ("falloff", f64::INFINITY)] {
                if let Some(Plain::Float(x)) = m.get_mut(key) {
                    *x = x.clamp(0.0, most);
                }
            }
            Plain::Map(m)
        }
        other => other.clone(),
    };
    items.iter().enumerate().map(|(i, s)| Shape::from_plain(&held(s), &format!("shape {}", i + 1))).collect()
}

/// A `shapes` value as the comp stores it.
///
/// # Errors
/// As [`shapes`].
pub fn check(v: &Plain) -> Result<Plain, String> {
    Ok(Plain::List(shapes(v)?.iter().map(Shape::to_plain).collect()))
}

fn point_list(v: &Plain, which: &str, field: &str) -> Result<Vec<Point>, String> {
    let items = v.as_list().ok_or_else(|| format!("needs {which}'s {field} to be a list"))?;
    items.iter().enumerate().map(|(i, p)| point(p, which, field, i)).collect()
}

fn point(v: &Plain, which: &str, field: &str, i: usize) -> Result<Point, String> {
    let wrong = || {
        format!(
            "needs {which}'s {field} {} to be [x, y] or [x, y, in_x, in_y, out_x, out_y], all finite numbers",
            i + 1
        )
    };
    let n: Vec<f64> = v.numbers().filter(|n| n.iter().all(|x| x.is_finite())).ok_or_else(wrong)?;
    match n[..] {
        [x, y] => Ok(Point { at: [x, y], ..Point::default() }),
        [x, y, ix, iy, ox, oy] if matches!(v, Plain::List(_)) => {
            Ok(Point { at: [x, y], tangent_in: [ix, iy], tangent_out: [ox, oy] })
        }
        _ => Err(wrong()),
    }
}

fn kind(v: &Plain) -> &'static str {
    match v {
        Plain::Bool(_) => "true or false",
        Plain::Int(_) | Plain::Float(_) => "number",
        Plain::Str(_) => "text",
        Plain::List(_) => "list",
        Plain::Map(_) => "object",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(s: &str) -> Plain {
        serde_json::from_str(s).unwrap()
    }

    #[test]
    fn a_shape_is_stored_in_full() {
        let v = check(&json(r#"[{"points": [[0, 0], [10, 0, -1, 0, 1, 0], [10, 10]], "feather": 2}]"#)).unwrap();
        let s = &shapes(&v).unwrap()[0];
        assert_eq!(s.points[1].tangent_out, [1.0, 0.0]);
        // A feather point's tangents are its point's.
        assert_eq!(s.feather_points[1].tangent_in, [-1.0, 0.0]);
        assert_eq!(s.feather_points[1].at, [0.0, 0.0]);
        assert_eq!((s.feather, s.falloff, s.opacity, s.invert, s.enabled), (2.0, 1.0, 1.0, false, true));
        let Plain::Map(m) = &v.as_list().unwrap()[0] else { panic!() };
        assert_eq!(m.len(), 8, "{m:?}");
        assert_eq!(check(&v).unwrap(), v, "storing again changes nothing");
    }

    #[test]
    fn an_eased_opacity_past_one_is_one() {
        let v = json(r#"[{"points": [[0, 0], [1, 1]], "opacity": 1.02, "falloff": -0.1}]"#);
        assert!(shapes(&v).is_err(), "it can't be stored");
        let s = shapes_at(&v).unwrap();
        assert_eq!((s[0].opacity, s[0].falloff), (1.0, 0.0));
    }

    #[test]
    fn what_isnt_a_shape_is_refused_with_a_reason() {
        for (s, why) in [
            (r#"{"points": []}"#, "list of shapes"),
            (r#"[{"pts": [[0, 0], [1, 1]]}]"#, "a field \"pts\""),
            (r#"[{"points": [[0, 0]]}]"#, "at least 2 points"),
            (r#"[{"points": [[0, 0], [1]]}]"#, "points 2"),
            (r#"[{"points": [[0, 0], [1, 1]], "opacity": 2}]"#, "opacity"),
            (r#"[{"points": [[0, 0], [1, 1]], "feather_type": "soft"}]"#, "smooth0"),
            (r#"[{"points": [[0, 0], [1, 1]], "feather_points": [[0, 0]]}]"#, "one feather point per point"),
        ] {
            let err = check(&json(s)).unwrap_err();
            assert!(err.contains(why), "{s}: {err}");
        }
    }
}
