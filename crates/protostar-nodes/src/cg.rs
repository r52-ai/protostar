// SPDX-License-Identifier: MIT OR Apache-2.0
//! The generated example media of shots 2 and 3 (ADR 0050): a simple car
//! ray traced as a renderer would give it, the road plate it goes on, and a
//! night street with bright lights. 960×540, ten frames each, scene-linear
//! ACEScg, made from the frame number alone, so every run makes the same
//! pixels.
//!
//! The car's frames are numbered from 1 and the plates' from 1001, as a
//! render and its plate often are, so the recipe's slip has something to do.
//! [`car`] gives the passes of one frame: the beauty, its three light
//! groups (which add up to it), depth, the shadow on the ground and a
//! Cryptomatte of the objects.
//!
//! Changing anything here changes the media, so expected results made from
//! it must be made again (ADR 0027).

use std::collections::BTreeMap;

use crate::cryptomatte::{id_of, murmur3};
use crate::plate::{HEIGHT, WIDTH, cover, gauss, hash, segment_distance};

/// The car's frames, and the plates'.
pub const CAR_FRAMES: [i64; 2] = [1, 10];
pub const PLATE_FRAMES: [i64; 2] = [1001, 1010];
/// The Cryptomatte's name in the car's files.
pub const CRYPTO: &str = "CryptoObject";

type V3 = [f32; 3];

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn along(o: V3, d: V3, t: f32) -> V3 {
    [o[0] + d[0] * t, o[1] + d[1] * t, o[2] + d[2] * t]
}

fn unit(v: V3) -> V3 {
    let l = dot(v, v).sqrt();
    v.map(|c| c / l)
}

/// The camera: x right, y up, z into the picture, metres.
const EYE: V3 = [0.0, 1.7, 0.0];
const PITCH: f32 = -0.09;
const FOCAL: f32 = 950.0;

/// The ray through a point of the picture. Its z before turning down is 1,
/// so a hit's `t` is its depth along the view.
fn ray(x: f32, y: f32) -> V3 {
    let (u, v) = ((x - WIDTH as f32 / 2.0) / FOCAL, (HEIGHT as f32 / 2.0 - y) / FOCAL);
    let (s, c) = PITCH.sin_cos();
    [u, v * c + s, c - v * s]
}

/// The car is turned this far from side on.
const YAW: f32 = 0.45;

#[derive(Clone, Copy, Debug)]
enum Shape {
    /// Half sizes.
    Box(V3),
    /// A cylinder about an axis (1 is y, 2 is z): radius and half length.
    Tube(usize, f32, f32),
}

/// One object: a shape in the car's own space, or the world's.
#[derive(Clone, Copy, Debug)]
struct Thing {
    name: &'static str,
    on_car: bool,
    at: V3,
    shape: Shape,
    colour: V3,
    shine: f32,
}

const THINGS: [Thing; 8] = [
    Thing {
        name: "body",
        on_car: true,
        at: [0.0, 0.66, 0.0],
        shape: Shape::Box([2.1, 0.32, 0.85]),
        colour: [0.42, 0.05, 0.035],
        shine: 0.5,
    },
    Thing {
        name: "glass",
        on_car: true,
        at: [-0.15, 1.22, 0.0],
        shape: Shape::Box([1.0, 0.26, 0.72]),
        colour: [0.03, 0.04, 0.05],
        shine: 1.2,
    },
    wheel("wheel_front_near", 1.3, -0.8),
    wheel("wheel_rear_near", -1.3, -0.8),
    wheel("wheel_front_far", 1.3, 0.8),
    wheel("wheel_rear_far", -1.3, 0.8),
    Thing {
        name: "post_near",
        on_car: false,
        at: [1.75, 0.5, 5.2],
        shape: Shape::Tube(1, 0.09, 0.5),
        colour: [0.65, 0.5, 0.08],
        shine: 0.2,
    },
    Thing {
        name: "post_far",
        on_car: false,
        at: [-5.5, 0.75, 24.0],
        shape: Shape::Tube(1, 0.16, 0.75),
        colour: [0.65, 0.5, 0.08],
        shine: 0.2,
    },
];

const fn wheel(name: &'static str, x: f32, z: f32) -> Thing {
    Thing {
        name,
        on_car: true,
        at: [x, 0.37, z],
        shape: Shape::Tube(2, 0.37, 0.12),
        colour: [0.025, 0.025, 0.027],
        shine: 0.1,
    }
}

/// Every object's name.
#[must_use]
pub fn names() -> Vec<&'static str> {
    THINGS.iter().map(|t| t.name).collect()
}

/// Where the car stands at `frame` (1 to 10): it rolls to the right.
fn place(frame: i64) -> V3 {
    [-0.9 + 0.09 * frame as f32, 0.0, 9.5]
}

fn turn(v: V3, by: f32) -> V3 {
    let (s, c) = by.sin_cos();
    [v[0] * c - v[2] * s, v[1], v[0] * s + v[2] * c]
}

impl Thing {
    /// Where a ray first meets this, after `t = 1e-3`: the distance along
    /// it, and the way the surface faces.
    fn hit(&self, car: V3, o: V3, d: V3) -> Option<(f32, V3)> {
        let (mut p, mut v) = (o, d);
        if self.on_car {
            p = turn([o[0] - car[0], o[1] - car[1], o[2] - car[2]], -YAW);
            v = turn(d, -YAW);
        }
        let p: V3 = std::array::from_fn(|i| p[i] - self.at[i]);
        let (t, n) = match self.shape {
            Shape::Box(half) => box_hit(p, v, half)?,
            Shape::Tube(axis, r, half) => tube_hit(p, v, axis, r, half)?,
        };
        Some((t, if self.on_car { turn(n, YAW) } else { n }))
    }
}

fn box_hit(p: V3, v: V3, half: V3) -> Option<(f32, V3)> {
    let (mut near, mut far, mut n) = (1e-3f32, f32::MAX, [0.0; 3]);
    for i in 0..3 {
        if v[i].abs() < 1e-9 {
            if p[i].abs() > half[i] {
                return None;
            }
            continue;
        }
        let (a, b) = ((-half[i] - p[i]) / v[i], (half[i] - p[i]) / v[i]);
        if a.min(b) > near {
            near = a.min(b);
            n = [0.0; 3];
            n[i] = -v[i].signum();
        }
        far = far.min(a.max(b));
    }
    (near < far && n != [0.0; 3]).then_some((near, n))
}

fn tube_hit(p: V3, v: V3, axis: usize, r: f32, half: f32) -> Option<(f32, V3)> {
    let (i, j) = if axis == 1 { (0, 2) } else { (0, 1) };
    let mut best: Option<(f32, V3)> = None;
    let mut keep = |t: f32, n: V3| {
        if t > 1e-3 && best.is_none_or(|(b, _)| t < b) {
            best = Some((t, n));
        }
    };
    let a = v[i] * v[i] + v[j] * v[j];
    let b = p[i] * v[i] + p[j] * v[j];
    let disc = b * b - a * (p[i] * p[i] + p[j] * p[j] - r * r);
    if a > 1e-12 && disc > 0.0 {
        let t = (-b - disc.sqrt()) / a;
        let q = along(p, v, t);
        if q[axis].abs() <= half {
            let mut n = [0.0; 3];
            (n[i], n[j]) = (q[i] / r, q[j] / r);
            keep(t, n);
        }
    }
    if v[axis].abs() > 1e-9 {
        let t = (-half * v[axis].signum() - p[axis]) / v[axis];
        let q = along(p, v, t);
        if q[i] * q[i] + q[j] * q[j] <= r * r {
            let mut n = [0.0; 3];
            n[axis] = -v[axis].signum();
            keep(t, n);
        }
    }
    best
}

/// The nearest object along a ray.
fn nearest(car: V3, o: V3, d: V3) -> Option<(usize, f32, V3)> {
    let hits = THINGS.iter().enumerate().filter_map(|(i, t)| t.hit(car, o, d).map(|(t, n)| (i, t, n)));
    hits.min_by(|a, b| a.1.total_cmp(&b.1))
}

/// The lights' directions (towards them) and colours.
const SUN: V3 = [-0.55, 0.75, -0.45];
const SUN_COLOUR: V3 = [2.6, 2.4, 2.1];
const SKY_COLOUR: V3 = [0.30, 0.38, 0.52];
const RIM: V3 = [0.6, 0.35, 0.75];
const RIM_COLOUR: V3 = [1.1, 1.0, 0.8];

/// One frame of the car's passes, rows top first.
#[derive(Clone, Debug)]
pub struct Car {
    /// The beauty, premultiplied: the three lights' sum.
    pub rgba: Vec<[f32; 4]>,
    /// The sun, the sky and the light from behind, alone, in r, g and b.
    pub key: Vec<[f32; 4]>,
    pub fill: Vec<[f32; 4]>,
    pub rim: Vec<[f32; 4]>,
    /// The nearest thing's distance in metres, in the first slot; 0 where
    /// there is nothing.
    pub depth: Vec<[f32; 4]>,
    /// How far the ground is in shadow, 0 to 1, in the first slot; behind
    /// the car too.
    pub shadow: Vec<[f32; 4]>,
    /// The Cryptomatte's two levels: ID, coverage, ID, coverage.
    pub crypto: [Vec<[f32; 4]>; 2],
}

/// Samples across and down each pixel.
const GRID: usize = 4;

/// One pixel of every pass: rgba, key, fill, rim, depth, shadow, crypto.
type Texels = [[f32; 4]; 8];

fn shade(car: V3, x: usize, y: usize) -> Texels {
    let mut lights = [[0.0f32; 3]; 3];
    let mut covers = [0u32; THINGS.len()];
    let (mut depth, mut shadow) = (0.0f32, 0.0f32);
    for s in 0..GRID * GRID {
        let (i, j) = ((s % GRID) as f32, (s / GRID) as f32);
        let d = ray(x as f32 + (i + 0.5) / GRID as f32, y as f32 + (j + 0.5) / GRID as f32);
        // The sun is a small disc; each sample sees another part of it.
        let (a, r) =
            (hash(x as u64, y as u64, s as u64, 31) * std::f32::consts::TAU, ((s as f32 + 0.5) / 16.0).sqrt() * 0.05);
        let sun = unit([SUN[0] + r * a.cos(), SUN[1], SUN[2] + r * a.sin()]);
        if d[1] < -1e-4 {
            let g = along(EYE, d, -EYE[1] / d[1]);
            shadow += f32::from(u8::from(nearest(car, g, sun).is_some()));
        }
        let Some((k, t, n)) = nearest(car, EYE, d) else { continue };
        covers[k] += 1;
        depth = if depth == 0.0 { t } else { depth.min(t) };
        let p = along(EYE, d, t);
        let thing = &THINGS[k];
        let view = unit(d.map(|c| -c));
        let lit = |to: V3, colour: V3| -> V3 {
            let facing = dot(n, to);
            if facing <= 0.0 || nearest(car, along(p, n, 2e-3), to).is_some() {
                return [0.0; 3];
            }
            let half = unit([view[0] + to[0], view[1] + to[1], view[2] + to[2]]);
            let spec = thing.shine * dot(n, half).max(0.0).powf(60.0);
            std::array::from_fn(|c| colour[c] * (thing.colour[c] * facing + spec))
        };
        let sky = 0.35 + 0.65 * (0.5 + 0.5 * n[1]);
        let glance = 0.15 * thing.shine * (1.0 - dot(n, view).clamp(0.0, 1.0)).powi(3);
        let (direct, behind) = (lit(sun, SUN_COLOUR), lit(unit(RIM), RIM_COLOUR));
        for c in 0..3 {
            lights[0][c] += direct[c];
            lights[1][c] += SKY_COLOUR[c] * sky * (thing.colour[c] + glance);
            lights[2][c] += behind[c];
        }
    }
    let n = (GRID * GRID) as f32;
    let [key, fill, rim] = lights.map(|l| [l[0] / n, l[1] / n, l[2] / n, 0.0]);
    let alpha = covers.iter().sum::<u32>() as f32 / n;
    let mut ranked: Vec<(usize, u32)> = covers.iter().copied().enumerate().filter(|(_, c)| *c > 0).collect();
    ranked.sort_by_key(|(i, c)| (std::cmp::Reverse(*c), *i));
    let mut crypto = [[0.0f32; 4]; 2];
    for (rank, (i, c)) in ranked.into_iter().take(4).enumerate() {
        crypto[rank / 2][rank % 2 * 2] = f32::from_bits(id_of(THINGS[i].name));
        crypto[rank / 2][rank % 2 * 2 + 1] = c as f32 / n;
    }
    let mut rgba = [0.0, 0.0, 0.0, alpha];
    for c in 0..3 {
        rgba[c] = key[c] + fill[c] + rim[c];
    }
    [rgba, key, fill, rim, [depth, 0.0, 0.0, 0.0], [shadow / n, 0.0, 0.0, 0.0], crypto[0], crypto[1]]
}

/// The car at `frame`, 1 to 10.
#[must_use]
pub fn car(frame: i64) -> Car {
    let at = place(frame);
    let mut px = vec![[[0.0f32; 4]; 8]; WIDTH * HEIGHT];
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    let rows = HEIGHT.div_ceil(threads);
    std::thread::scope(|s| {
        for (k, part) in px.chunks_mut(rows * WIDTH).enumerate() {
            s.spawn(move || {
                for (i, p) in part.iter_mut().enumerate() {
                    *p = shade(at, i % WIDTH, k * rows + i / WIDTH);
                }
            });
        }
    });
    let pass = |k: usize| px.iter().map(|p| p[k]).collect::<Vec<_>>();
    Car {
        rgba: pass(0),
        key: pass(1),
        fill: pass(2),
        rim: pass(3),
        depth: pass(4),
        shadow: pass(5),
        crypto: [pass(6), pass(7)],
    }
}

/// The header of the car's files: the Cryptomatte's name, hash and manifest.
#[must_use]
pub fn crypto_header() -> Vec<(String, String)> {
    let manifest: BTreeMap<&str, String> = THINGS.iter().map(|t| (t.name, format!("{:08x}", id_of(t.name)))).collect();
    let key = format!("{:08x}", murmur3(CRYPTO.as_bytes()));
    let field = |f: &str, v: String| (format!("cryptomatte/{}/{f}", &key[..7]), v);
    vec![
        field("name", CRYPTO.into()),
        field("hash", "MurmurHash3_32".into()),
        field("conversion", "uint32_to_float32".into()),
        field("manifest", serde_json::to_string(&manifest).expect("names")),
    ]
}

/// What the camera does to a clean picture: its black isn't 0, and it has
/// noise.
fn shot(clean: impl Fn(usize, usize) -> V3, frame: i64, black: f32, noise: f32) -> Vec<[f32; 4]> {
    let mut out = Vec::with_capacity(WIDTH * HEIGHT);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let c = clean(x, y);
            let [r, g, b]: V3 = std::array::from_fn(|ch| {
                let v = c[ch] + black;
                (v + (0.015 * v + noise) * gauss(x, y, frame, ch as u64)).max(0.0)
            });
            out.push([r, g, b, 1.0]);
        }
    }
    out
}

/// `a` towards `b` by `t`.
fn blend(a: V3, b: V3, t: f32) -> V3 {
    std::array::from_fn(|c| a[c] + (b[c] - a[c]) * t)
}

/// The road, empty: asphalt with a kerb line and lane marks, a hedge and a
/// bright sky, from the car's camera, which stands still.
#[must_use]
pub fn road(frame: i64) -> Vec<[f32; 4]> {
    let clean = |x: usize, y: usize| -> V3 {
        let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
        let d = ray(fx, fy);
        let up = d[1] / (d[0] * d[0] + d[2] * d[2]).sqrt();
        let sky = blend([1.15, 1.1, 1.0], [0.35, 0.55, 0.95], (up * 4.0).clamp(0.0, 1.0));
        let top = 0.055 + 0.012 * (fx / 37.0).sin() + 0.006 * (fx / 9.0).sin() + 0.004 * (fx / 3.1).sin();
        let leaf = hash(x as u64 / 2, y as u64 / 2, 5, 0);
        let hedge = [0.02, 0.035, 0.012].map(|c| c * (0.1 + 1.6 * leaf * leaf));
        if up >= 0.0 {
            return blend(sky, hedge, cover((up - top) * FOCAL));
        }
        let g = along(EYE, d, -EYE[1] / d[1]);
        if g[2] > 60.0 {
            return hedge;
        }
        let grit = 0.9 + 0.2 * hash((g[0] * 40.0 + 4000.0) as u64, (g[2] * 25.0) as u64, 6, 0);
        let patch = 1.0 + 0.08 * (g[0] * 0.7 + (g[2] * 0.35).sin()).sin();
        let mut c = [0.17, 0.165, 0.155].map(|c| c * grit * patch);
        let line = |from: f32, to: f32| g[2] > from && g[2] < to;
        if line(13.6, 13.85) || (line(6.4, 6.55) && (g[0] + 40.0).rem_euclid(3.0) < 1.6) {
            c = [0.6, 0.58, 0.52].map(|c| c * grit);
        }
        blend(c, hedge, cover((30.0 - g[2]) * 4.0))
    };
    shot(clean, frame, 0.012, 0.004)
}

/// One light of the night street: where, how wide, how bright.
struct Lamp {
    at: [f32; 2],
    radius: f32,
    colour: V3,
}

/// A street at night: lit windows, street lamps, signs and an oncoming
/// car's headlights, far above 1, and their reflections on a wet road.
#[must_use]
pub fn night(frame: i64) -> Vec<[f32; 4]> {
    let t = (frame - PLATE_FRAMES[0]) as f32;
    let horizon = 330.0;
    let mut lamps: Vec<Lamp> = [(120.0, 90.0, 9.0), (292.0, 170.0, 6.0), (380.0, 215.0, 4.0), (425.0, 240.0, 2.8)]
        .iter()
        .map(|&(x, y, radius)| Lamp { at: [x, y], radius, colour: [26.0, 15.0, 6.0] })
        .collect();
    for side in [-1.0, 1.0] {
        let near = 22.0 + 0.6 * t;
        lamps.push(Lamp {
            at: [560.0 + 1.2 * t + side * near, 352.0 + 0.5 * t],
            radius: 5.0,
            colour: [34.0, 36.0, 42.0],
        });
        lamps.push(Lamp { at: [478.0 + side * 9.0, 336.0], radius: 2.0, colour: [9.0, 0.5, 0.35] });
    }
    let signs: [([f32; 2], [f32; 2], V3); 4] = [
        ([700.0, 120.0], [700.0, 230.0], [7.0, 0.6, 4.5]),
        ([722.0, 120.0], [722.0, 230.0], [7.0, 0.6, 4.5]),
        ([780.0, 250.0], [900.0, 236.0], [0.5, 4.5, 6.5]),
        ([205.0, 255.0], [255.0, 262.0], [1.2, 6.0, 1.4]),
    ];
    let street = |fx: f32, fy: f32| -> V3 {
        let mut c = blend([0.012, 0.014, 0.03], [0.05, 0.035, 0.03], (fy / horizon).clamp(0.0, 1.0));
        // The buildings step down to the end of the street.
        let far = ((fx - 480.0).abs() / 480.0).min(1.0);
        let block = (fx / 60.0).floor();
        let roof = horizon - 60.0 - 250.0 * far + 24.0 * hash(block as u64, 2, 0, 0);
        if fy > roof {
            c = [0.010, 0.010, 0.013];
            let (cell, line) = (fx / 15.0, fy / 20.0);
            let pane = cell.fract() > 0.25 && cell.fract() < 0.8 && line.fract() > 0.3 && line.fract() < 0.8;
            let on = hash(cell as u64, line as u64, 3, 0);
            if pane && on > 0.62 && fy < horizon - 12.0 {
                c = blend([0.9, 0.55, 0.22], [0.5, 0.62, 0.8], hash(cell as u64, line as u64, 4, 0)).map(|v| v * on);
            }
        }
        for l in &lamps {
            let d = ((fx - l.at[0]).powi(2) + (fy - l.at[1]).powi(2)).sqrt();
            c = blend(c, l.colour, cover(d - l.radius));
        }
        for (a, b, colour) in &signs {
            c = blend(c, *colour, cover(segment_distance([fx, fy], *a, *b) - 2.5));
        }
        c
    };
    let clean = |x: usize, y: usize| -> V3 {
        let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
        if fy < horizon + 30.0
            && (fy < horizon || lamps.iter().any(|l| (fy - l.at[1]).abs() < 8.0 && (fx - l.at[0]).abs() < 8.0))
        {
            return street(fx, fy);
        }
        // The wet road: the street upside down, stretched and broken up.
        let down = (fy - horizon).max(0.0);
        let ripple = (hash(x as u64 / 14, y as u64 / 2, 8, 0) - 0.5) * (2.0 + down * 0.09);
        let mut c = [0.014, 0.014, 0.017];
        for k in 0..5 {
            let seen = street(fx + ripple + (k as f32 - 2.0) * 1.5, horizon - down * 1.35 - ripple * 2.0);
            for ch in 0..3 {
                c[ch] += seen[ch].min(8.0) * 0.035;
            }
        }
        c
    };
    shot(clean, frame, 0.002, 0.0015)
}
