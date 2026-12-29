// SPDX-License-Identifier: MIT OR Apache-2.0
//! Immutable brush samples in full-resolution pixels, stored in draw order.
//! A tracker export stores its poses here so a later tracking edit cannot
//! change an approved cleanup.

use crate::{Node, ParamValue, Plain, tracking::MAX_FRAME};
use serde::{Deserialize, Serialize};

pub const MAX_STROKES: usize = 1024;
pub const MAX_POINTS: usize = 100_000;
pub const MAX_POSES: usize = 25_000;
pub const MAX_HOLDS: usize = 8;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Paint {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub motion: Vec<Pose>,
    pub strokes: Vec<Stroke>,
}

impl Default for Paint {
    fn default() -> Self {
        Self { version: 1, motion: vec![], strokes: vec![] }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pose {
    pub frame: i64,
    pub corners: [[f64; 2]; 4],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stroke {
    pub name: String,
    pub enabled: bool,
    /// Where the artist drew the path. All spatial values use this pose.
    pub frame: i64,
    /// Inclusive lifetime. None covers all available frames.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<[i64; 2]>,
    pub source: [f64; 2],
    /// Use the optional clean plate instead of the original input.
    #[serde(default)]
    pub clean: bool,
    /// None samples the current input frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<i64>,
    pub radius: f64,
    pub softness: f64,
    pub opacity: f64,
    /// Path samples are [x, y, pressure]. A mouse supplies unit pressure.
    pub points: Vec<[f64; 3]>,
}

impl Stroke {
    pub fn active(&self, f: f64) -> bool {
        self.enabled && self.opacity > 0. && self.range.is_none_or(|[a, b]| (a as f64..=b as f64).contains(&f))
    }
}

impl Paint {
    pub fn from_node(node: &Node) -> Result<Self, String> {
        match node.params.get("paint") {
            Some(ParamValue::Const(v)) => Self::parse(v),
            _ => Err("ClonePaint needs a constant paint value.".into()),
        }
    }

    pub fn parse(value: &Plain) -> Result<Self, String> {
        let json = serde_json::to_value(value).map_err(|e| e.to_string())?;
        let data: Self = serde_json::from_value(json).map_err(|e| format!("Invalid paint data ({e})."))?;
        data.validate()?;
        Ok(data)
    }

    pub fn span(&self) -> Option<[i64; 2]> {
        Some([self.motion.first()?.frame, self.motion.last()?.frame])
    }

    pub fn covers(&self, f: f64) -> bool {
        self.span().is_none_or(|[a, b]| (a as f64..=b as f64).contains(&f))
    }

    pub fn validate(&self) -> Result<(), String> {
        let coord = |v: f64| v.is_finite() && v.abs() <= 1e7;
        let time = |f: i64| f.unsigned_abs() <= MAX_FRAME as u64;
        let ratio = |v: f64| (0.0..=1.0).contains(&v);
        if self.version != 1 {
            return Err("Unsupported paint data version.".into());
        }
        if self.strokes.len() > MAX_STROKES || self.strokes.iter().map(|s| s.points.len()).sum::<usize>() > MAX_POINTS {
            return Err("Start a second ClonePaint node for more strokes.".into());
        }
        if self.motion.len() > MAX_POSES
            || self.motion.windows(2).any(|w| w[0].frame.checked_add(1) != Some(w[1].frame))
        {
            return Err("Paint needs consecutive motion samples within the pose limit.".into());
        }
        for pose in &self.motion {
            let q = pose.corners;
            if !time(pose.frame)
                || !q.iter().flatten().copied().all(coord)
                || !(0..4).all(|i| {
                    let [a, b, c] = [i, (i + 1) % 4, (i + 2) % 4].map(|j| q[j]);
                    (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]) > 1e-5
                })
            {
                return Err("Motion needs four clockwise corners on each frame.".into());
            }
        }
        let mut holds = std::collections::BTreeSet::new();
        for (i, s) in self.strokes.iter().enumerate() {
            if s.name.trim().is_empty()
                || s.name.len() > 96
                || s.name.chars().any(char::is_control)
                || s.points.is_empty()
                || !s.source.into_iter().all(coord)
                || !s.points.iter().all(|&[x, y, p]| coord(x) && coord(y) && ratio(p))
                || !(0.5..=1024.).contains(&s.radius)
                || !ratio(s.softness)
                || !ratio(s.opacity)
                || !time(s.frame)
                || !self.covers(s.frame as f64)
                || s.range.is_some_and(|[a, b]| !time(a) || !time(b) || a > b)
            {
                return Err(format!("Check the brush, points and lifetime of stroke {}.", i + 1));
            }
            if let Some(f) = s.hold {
                if !time(f) || !self.covers(f as f64) {
                    return Err("Choose a source frame inside the motion range.".into());
                }
                holds.insert((s.clean, f));
            }
        }
        if holds.len() > MAX_HOLDS {
            return Err(format!("Use up to {MAX_HOLDS} distinct held sources per ClonePaint node."));
        }
        Ok(())
    }
}
