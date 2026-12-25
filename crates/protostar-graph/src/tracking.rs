// SPDX-License-Identifier: MIT OR Apache-2.0
//! Persistent, full-resolution observations. A hand placed point has no
//! correlation score. Missing frames have no observation, even between keys.

use serde::{Deserialize, Serialize};

use crate::{Node, ParamValue, Plain};

pub const MAX_POINTS: usize = 32;
pub const MAX_SAMPLES: usize = 100_000;
pub const MAX_FRAME: i64 = 1_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub frame: i64,
    pub at: [f64; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point {
    pub name: String,
    pub enabled: bool,
    pub keys: Vec<Sample>,
}

impl Point {
    pub fn sample(&self, frame: i64) -> Option<Sample> {
        self.keys.binary_search_by_key(&frame, |s| s.frame).ok().map(|i| self.keys[i])
    }

    pub fn nearest(&self, frame: i64) -> Option<Sample> {
        let i = self.keys.partition_point(|s| s.frame < frame);
        self.keys[i.saturating_sub(1)..].iter().take(2).min_by_key(|s| s.frame.abs_diff(frame)).copied()
    }

    pub fn put(&mut self, value: Sample) {
        match self.keys.binary_search_by_key(&value.frame, |s| s.frame) {
            Ok(i) => self.keys[i] = value,
            Err(i) => self.keys.insert(i, value),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tracks {
    pub version: u32,
    pub reference: i64,
    pub points: Vec<Point>,
}

impl Tracks {
    pub fn from_node(node: &Node) -> Result<Self, String> {
        match node.params.get("tracks") {
            Some(ParamValue::Const(v)) => Self::parse(v),
            _ => Err("Tracker2D needs a constant tracks value".into()),
        }
    }

    pub fn parse(v: &Plain) -> Result<Self, String> {
        let json = serde_json::to_value(v).map_err(|e| e.to_string())?;
        let data: Self = serde_json::from_value(json).map_err(|e| format!("invalid tracking data ({e})"))?;
        data.validate()?;
        Ok(data)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err("unsupported track version".into());
        }
        if self.reference.unsigned_abs() > MAX_FRAME as u64
            || self.points.len() > MAX_POINTS
            || self.count() > MAX_SAMPLES
        {
            return Err("track data exceeds the supported reference, point or sample limit".into());
        }
        for (i, p) in self.points.iter().enumerate() {
            if p.name.trim().is_empty()
                || p.name.len() > 96
                || p.name.chars().any(char::is_control)
                || self.points[..i].iter().any(|other| other.name == p.name)
            {
                return Err("track names must be unique, short and non-empty".into());
            }
            if p.keys.is_empty() || p.keys.windows(2).any(|w| w[0].frame >= w[1].frame) {
                return Err(format!("{} needs observations in increasing frame order", p.name));
            }
            for k in &p.keys {
                if k.frame.unsigned_abs() > MAX_FRAME as u64
                    || !k.at.iter().all(|v| v.is_finite() && v.abs() <= 1e7)
                    || k.score.is_some_and(|s| !(0.0..=1.0).contains(&s))
                {
                    return Err(format!("{} has an invalid frame, position or score", p.name));
                }
            }
        }
        Ok(())
    }

    pub fn count(&self) -> usize {
        self.points.iter().map(|p| p.keys.len()).sum()
    }

    pub fn add(&mut self, frame: i64, at: [f64; 2]) -> Result<usize, String> {
        if self.points.len() >= MAX_POINTS {
            return Err(format!("Limit of {MAX_POINTS} tracks reached."));
        }
        if self.points.is_empty() {
            self.reference = frame;
        }
        let mut number = 1;
        while self.points.iter().any(|p| p.name == format!("Point {number}")) {
            number += 1;
        }
        let index = self.points.len();
        self.points.push(Point {
            name: format!("Point {number}"),
            enabled: true,
            keys: vec![Sample { frame, at, score: None }],
        });
        Ok(index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrections_are_exact_and_bad_tracks_are_rejected() {
        let mut data = Tracks { version: 1, reference: 1, points: vec![] };
        data.add(1001, [10., 12.]).unwrap();
        let p = &mut data.points[0];
        p.put(Sample { frame: 999, at: [1., 2.], score: Some(0.9) });
        p.put(Sample { frame: 999, at: [2., 3.], score: None });
        assert!(p.sample(1000).is_none());
        assert_eq!(p.keys[0].at, [2., 3.]);
        let v: Plain = serde_json::from_value(serde_json::to_value(&data).unwrap()).unwrap();
        assert_eq!(Tracks::parse(&v).unwrap(), data);
        data.points[0].keys[1].frame = 999;
        assert!(data.validate().is_err());
        data.points[0].keys[1].frame = 1001;
        data.points[0].keys[1].score = Some(2.);
        assert!(data.validate().is_err());
        data.points[0].keys[1].score = None;
        data.version = 42;
        assert!(data.validate().is_err());
    }
}
