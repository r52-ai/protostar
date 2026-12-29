// SPDX-License-Identifier: MIT OR Apache-2.0
//! Bake ordinary editable keys, without changing the plate branch or
//! establishing a hidden dependency between the result and the tracker.

use protostar_graph::{
    Comp, Id, Level, Plain,
    shape::{Shape, shapes_at},
    tracking::{Point, Tracks},
};
use serde_json::{Value as Json, json};

use crate::overlay::{P, add, sub};

#[derive(Clone, Copy)]
pub(super) enum Output {
    Match,
    Stabilize,
    StabilizePlane,
    Pin,
    Roto(Id),
    Paint,
}

pub(super) struct Motion<'a> {
    points: Vec<&'a Point>,
    pub first: i64,
    pub last: i64,
    reference: i64,
}

#[derive(Debug, Clone, Copy)]
struct Similarity {
    /// Screen-space complex coefficients (y points down).
    a: f64,
    b: f64,
    from: P,
    to: P,
}

impl Similarity {
    fn fit(start: &[P], end: &[P]) -> Result<Self, String> {
        let centroid = |points: &[P]| points.iter().copied().fold([0., 0.], add).map(|x| x / points.len() as f64);
        let from = centroid(start);
        let to = centroid(end);
        let mut motion = Self { a: 1., b: 0., from, to };
        if start.len() > 1 {
            let (mut dot, mut cross, mut norm) = (0., 0., 0.);
            for (&s, &t) in start.iter().zip(end) {
                let [x, y] = sub(s, from);
                let [u, v] = sub(t, to);
                dot += x * u + y * v;
                cross += x * v - y * u;
                norm += x * x + y * y;
            }
            if norm < 1e-6 {
                return Err("Choose points separated at the reference.".into());
            }
            motion.a = dot / norm;
            motion.b = cross / norm;
            if motion.scale() < 1e-6 {
                return Err("The tracked points collapse. Check their positions.".into());
            }
        }
        Ok(motion)
    }
    fn scale(self) -> f64 {
        self.a.hypot(self.b)
    }
    fn inverse(self) -> Self {
        let d = self.a * self.a + self.b * self.b;
        Self { a: self.a / d, b: -self.b / d, from: self.to, to: self.from }
    }
    fn vector(self, [x, y]: P) -> P {
        [self.a * x - self.b * y, self.b * x + self.a * y]
    }
    fn apply(self, p: P) -> P {
        add(self.vector(sub(p, self.from)), self.to)
    }
    fn shape(self, s: &Shape) -> Plain {
        let mut out = s.clone();
        for p in &mut out.points {
            p.at = self.apply(p.at);
        }
        for p in &mut out.feather_points {
            p.at = self.vector(p.at);
        }
        for p in out.points.iter_mut().chain(&mut out.feather_points) {
            p.tangent_in = self.vector(p.tangent_in);
            p.tangent_out = self.vector(p.tangent_out);
        }
        out.feather *= self.scale();
        out.to_plain()
    }
}

fn key(frame: i64, value: impl serde::Serialize) -> Json {
    json!({"frame":frame,"value":value})
}

impl<'a> Motion<'a> {
    pub fn new(data: &'a Tracks) -> Result<Self, String> {
        let points: Vec<_> = data.points.iter().filter(|p| p.enabled).collect();
        let first = points.iter().filter_map(|p| p.keys.first()).map(|s| s.frame).max().ok_or("Enable a point.")?;
        let last = points.iter().filter_map(|p| p.keys.last()).map(|s| s.frame).min().unwrap_or(first);
        if first >= last {
            return Err("Track at least two frames in common to export.".into());
        }
        if !(first..=last).contains(&data.reference) {
            return Err(format!("Set the reference within {first}–{last}."));
        }
        for p in &points {
            let a = p.keys.partition_point(|s| s.frame < first);
            let b = p.keys.partition_point(|s| s.frame <= last);
            if b - a != (last - first + 1) as usize {
                return Err(format!("Fill gaps in {} between {first} and {last}.", p.name));
            }
        }
        Ok(Self { points, first, last, reference: data.reference })
    }

    fn positions(&self, frame: i64) -> Vec<P> {
        // new() verifies complete coverage before indexing.
        self.points.iter().map(|p| p.sample(frame).expect("verified span").at).collect()
    }

    fn pin(&self) -> Result<Json, String> {
        if self.points.len() != 4 {
            return Err("Enable four points in clockwise order from top left.".into());
        }
        let mut params = json!({});
        for f in self.first..=self.last {
            let p = self.positions(f);
            for i in 0..4 {
                let [x, y] = sub(p[(i + 1) % 4], p[i]);
                let [u, v] = sub(p[(i + 2) % 4], p[(i + 1) % 4]);
                if x * v - y * u <= 1e-6 {
                    return Err(format!("Check corner order or crossed edges at {f}."));
                }
            }
        }
        for (p, name) in self.points.iter().zip(["top_left", "top_right", "bottom_right", "bottom_left"]) {
            let keys: Vec<_> = p
                .keys
                .iter()
                .filter(|s| (self.first..=self.last).contains(&s.frame))
                .map(|s| key(s.frame, s.at))
                .collect();
            params[name] = json!({"keys":keys});
        }
        Ok(params)
    }

    fn steady_pin(&self, [w, h]: P) -> Result<Json, String> {
        use protostar_nodes::planar::{Projection, Quad};
        let pose = |f| -> Result<Quad, String> {
            self.positions(f).try_into().map_err(|_| "A surface requires four corners.".into())
        };
        let reference = pose(self.reference)?;
        let format = [[0., 0.], [w, 0.], [w, h], [0., h]];
        let mut corners: [Vec<Json>; 4] = std::array::from_fn(|_| vec![]);
        for frame in self.first..=self.last {
            let dest =
                Projection::between(pose(frame)?, reference).and_then(|warp| warp.quad(format)).ok_or_else(|| {
                    format!("Cannot stabilize the whole image at {frame}. Check the surface and reference.")
                })?;
            for (keys, p) in corners.iter_mut().zip(dest) {
                keys.push(key(frame, p));
            }
        }
        let mut params = json!({});
        for (name, keys) in ["top_left", "top_right", "bottom_right", "bottom_left"].into_iter().zip(corners) {
            params[name] = json!({"keys":keys});
        }
        Ok(params)
    }

    fn transform(&self, size: P, stabilize: bool) -> Result<Json, String> {
        let mut translate = vec![];
        let mut scale = vec![];
        let mut rotate = vec![];
        let mut angle = 0.;
        let base = self.positions(self.reference);
        let centre = size.map(|x| x / 2.);
        for frame in self.first..=self.last {
            let m = Similarity::fit(&base, &self.positions(frame))?;
            let m = if stabilize { m.inverse() } else { m };
            translate.push(key(frame, sub(m.apply(centre), centre)));
            if self.points.len() > 1 {
                scale.push(key(frame, [m.scale(); 2]));
                let raw = -m.b.atan2(m.a).to_degrees();
                // Unwrap around the previous angle for fractional frames.
                angle += (raw - angle + 180.).rem_euclid(360.) - 180.;
                rotate.push(key(frame, angle));
            }
        }
        let mut params = json!({"translate":{"keys":translate}});
        if !scale.is_empty() {
            params["rotate"] = json!({"keys":rotate});
            params["scale"] = json!({"keys":scale});
        }
        Ok(params)
    }

    fn paint(&self, planar: bool) -> Result<Json, String> {
        use protostar_graph::paint::{MAX_POSES, Paint, Pose};
        if (self.last - self.first + 1) as usize > MAX_POSES {
            return Err("Trim the track before exporting paint.".into());
        }
        let reference = self.positions(self.reference);
        let mut data = Paint::default();
        for frame in self.first..=self.last {
            let current = self.positions(frame);
            let corners = if planar {
                current.try_into().map_err(|_| "A surface needs four tracked corners.".to_string())?
            } else {
                let motion = Similarity::fit(&reference, &current)?;
                // A fixed basis encodes the point fit without inferring
                // perspective from four independently tracked features.
                [[0., 0.], [1024., 0.], [1024., 1024.], [0., 1024.]].map(|p| motion.apply(p))
            };
            data.motion.push(Pose { frame, corners });
        }
        data.validate()?;
        Ok(json!({"paint":{"const":data}}))
    }

    fn roto(&self, comp: &Comp, source: Id) -> Result<Json, String> {
        let plain = comp
            .node(source)
            .filter(|n| n.ty.is("protostar.roto"))
            .and_then(|n| n.params.get("shapes"))
            .and_then(|v| v.at(self.reference as f64))
            .ok_or("Choose a Roto with shapes at the reference.")?;
        let shapes = shapes_at(&plain)?;
        if shapes.is_empty() {
            return Err("Draw a shape in the source Roto at the reference first.".into());
        }
        let vertices: usize = shapes.iter().map(|s| s.points.len() + s.feather_points.len()).sum();
        if vertices.saturating_mul((self.last - self.first + 1) as usize) > 100_000 {
            return Err("Shorten the track or simplify the shapes before baking this many points.".into());
        }
        let base = self.positions(self.reference);
        let mut keys = vec![];
        for frame in self.first..=self.last {
            let m = Similarity::fit(&base, &self.positions(frame))?;
            keys.push(key(frame, shapes.iter().map(|s| m.shape(s)).collect::<Vec<_>>()));
        }
        Ok(json!({"shapes":{"keys":keys}}))
    }

    pub fn request(&self, comp: &Comp, id: Id, output: Output, insert: Option<Id>, size: P) -> Result<Json, String> {
        let level = comp.level_of(id).ok_or("Missing tracker.")?;
        let graph = comp.graph_at(level).map_err(|e| e.to_string())?;
        let dest = match level {
            Level::Root => None,
            Level::In(g) => Some(g),
        };
        let (ty, source, params) = match output {
            Output::Paint => ("clone-paint", Some(id), self.paint(graph.nodes[&id].ty.is("protostar.planar-tracker"))?),
            Output::StabilizePlane => ("corner-pin", Some(id), self.steady_pin(size)?),
            Output::Stabilize => ("transform", Some(id), self.transform(size, true)?),
            Output::Match => ("transform", insert, self.transform(size, false)?),
            Output::Pin => ("corner-pin", insert, self.pin()?),
            Output::Roto(roto) => ("roto", Some(id), self.roto(comp, roto)?),
        };
        let inputs = source.map_or_else(|| json!({}), |src| json!({"in":{"node":src}}));
        let [x, y] = graph.nodes[&source.unwrap_or(id)].pos;
        let pos = crate::graph::free_spot(graph, [x, y + 165.]);
        Ok(
            json!({"cmd":"node.add","type":format!("protostar.{ty}@1"),"graph":dest,"params":params,"inputs":inputs,"pos":pos}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protostar_graph::tracking::Sample;
    use protostar_nodes::transform::TransformParams;

    fn data() -> Tracks {
        let mut t = Tracks { version: 1, reference: 1001, points: vec![] };
        for xy in [[10., 10.], [30., 10.], [30., 55.], [10., 55.]] {
            let i = t.add(1001, xy).unwrap();
            t.points[i].put(Sample { frame: 1002, at: [200. - 2. * xy[1], 50. + 2. * xy[0]], score: Some(0.98) });
        }
        t
    }

    #[test]
    fn exported_keys_drive_real_transform_forward_and_inverse() {
        let t = data();
        let m = Motion::new(&t).unwrap();
        for stabilize in [false, true] {
            let params = m.transform([960., 540.], stabilize).unwrap();
            let v = |k: &str| params[k]["keys"][1]["value"].clone();
            let settings = TransformParams {
                translate: serde_json::from_value(v("translate")).unwrap(),
                rotate: v("rotate").as_f64().unwrap(),
                scale: serde_json::from_value(v("scale")).unwrap(),
                ..Default::default()
            };
            let matrix = settings.matrix(960., 540.);
            for p in &t.points {
                let [a, b] = if stabilize { [1, 0] } else { [0, 1] };
                let actual = matrix.apply(p.keys[a].at);
                let delta = sub(actual, p.keys[b].at);
                assert!(delta[0].hypot(delta[1]) < 1e-6, "{delta:?}");
            }
        }
    }

    #[test]
    fn pin_respects_order_rejects_crossed_edges_and_holes() {
        let mut t = data();
        let out = Motion::new(&t).unwrap().pin().unwrap();
        assert_eq!(out["bottom_right"]["keys"][1]["value"], json!([90., 110.]));
        t.points.swap(2, 3);
        assert!(Motion::new(&t).unwrap().pin().is_err());
        for p in &mut t.points {
            p.keys[1].frame = 1003;
        }
        assert!(Motion::new(&t).is_err());
    }

    #[test]
    fn tracked_roto_moves_handles_and_feather_as_vectors() {
        let t = data();
        let m = Motion::new(&t).unwrap();
        let fit = Similarity::fit(&m.positions(1001), &m.positions(1002)).unwrap();
        let v: Plain = serde_json::from_value(json!([{
            "points":[[10,10,1,0,0,1],[30,10],[30,55]],
            "feather_points":[[2,3,4,5,6,7],[0,2],[2,0]],
            "feather":4
        }]))
        .unwrap();
        let original = shapes_at(&v).unwrap();
        let moved = shapes_at(&Plain::List(vec![fit.shape(&original[0])])).unwrap();
        let s = &moved[0];
        assert_eq!(s.points[0].at, [180., 70.]);
        assert_eq!(s.points[0].tangent_in, [0., 2.]);
        assert_eq!(s.feather_points[0].at, [-6., 4.]);
        assert_eq!(s.feather_points[0].tangent_out, [-14., 12.]);
        assert_eq!(s.feather, 8.);
        assert_eq!(original[0].points[0].at, [10., 10.]);
    }
}
