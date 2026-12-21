// SPDX-License-Identifier: MIT OR Apache-2.0
//! Shot 1's generated example plate (learning plan, Sample plates): a
//! subject shot on a green screen and a background of sky and hills,
//! 960×540, frames 1001 to 1024, scene-linear ACEScg, made here so the
//! example can ship in the repo and CI can check the key against the truth.
//!
//! The subject is a gold star with a ball behind it, fine strands of hair
//! off its top and a see-through veil across its right arm, moving slowly to
//! the right. The screen is lit unevenly (about ±8%), and every pixel has
//! noise. The subject picks up green spill near its edges, and the plate has
//! what a key alone can't remove: tracking markers on the screen and a
//! stand coming in at the bottom right. Everything is computed from the
//! frame number, so every run makes the same pixels.
//!
//! [`Frame`] holds the truth beside the plate: the subject's alpha and its
//! colour without spill, so a key can be measured against what it should
//! give.
//!
//! Changing anything here changes the plate, so expected results made from
//! it must be made again (ADR 0027).

/// The format's width and height.
pub const WIDTH: usize = 960;
pub const HEIGHT: usize = 540;
/// The plate's frame range.
pub const FIRST: i64 = 1001;
pub const LAST: i64 = 1024;

/// The screen's colour where its light is even.
pub const SCREEN: [f32; 3] = [0.045, 0.30, 0.075];

/// One frame of the plate and its truth, rows top first.
#[derive(Clone, Debug)]
pub struct Frame {
    /// What the camera saw: subject, spill, screen, markers, stand and
    /// noise, with alpha 1.
    pub plate: Vec<[f32; 4]>,
    /// The subject's coverage alone.
    pub alpha: Vec<f32>,
    /// The subject's colour without spill, premultiplied by `alpha`.
    pub fg: Vec<[f32; 3]>,
}

impl Frame {
    /// The subject over `background` as it should come out: `fg + bg (1 − alpha)`.
    #[must_use]
    pub fn over(&self, background: &[[f32; 4]]) -> Vec<[f32; 4]> {
        (0..WIDTH * HEIGHT)
            .map(|i| {
                let (f, a, b) = (self.fg[i], self.alpha[i], background[i]);
                [f[0] + b[0] * (1.0 - a), f[1] + b[1] * (1.0 - a), f[2] + b[2] * (1.0 - a), a + b[3] * (1.0 - a)]
            })
            .collect()
    }
}

/// How far the subject has moved by `frame`, in pixels.
fn offset(frame: i64) -> (f32, f32) {
    let t = (frame - FIRST) as f32;
    (1.5 * t, 4.0 * (t / 24.0 * std::f32::consts::TAU).sin())
}

/// A shape's coverage of a pixel from its signed distance (negative inside).
pub(crate) fn cover(d: f32) -> f32 {
    (0.5 - d).clamp(0.0, 1.0)
}

/// Signed distance to a closed polygon, negative inside.
fn polygon_distance(p: [f32; 2], poly: &[[f32; 2]]) -> f32 {
    let mut best = f32::MAX;
    let mut inside = false;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        best = best.min(segment_distance(p, a, b));
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
            inside = !inside;
        }
    }
    if inside { -best } else { best }
}

pub(crate) fn segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let (ex, ey) = (p[0] - a[0] - t * dx, p[1] - a[1] - t * dy);
    (ex * ex + ey * ey).sqrt()
}

/// The star's ten corners, its top point up.
fn star(centre: [f32; 2], outer: f32, inner: f32) -> Vec<[f32; 2]> {
    (0..10)
        .map(|k| {
            let r = if k % 2 == 0 { outer } else { inner };
            let t = -std::f32::consts::FRAC_PI_2 + k as f32 * std::f32::consts::PI / 5.0;
            [centre[0] + r * t.cos(), centre[1] + r * t.sin()]
        })
        .collect()
}

/// A hash of up to four integers to 0..1.
pub(crate) fn hash(a: u64, b: u64, c: u64, d: u64) -> f32 {
    let mut h = a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b.wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h ^= c.wrapping_mul(0x1656_67B1_9E37_79F9) ^ d.wrapping_mul(0x27D4_EB2F_1656_67C5);
    h ^= h >> 31;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= h >> 31;
    (h >> 40) as f32 / (1u64 << 24) as f32
}

/// Noise of standard deviation 1, from three uniform draws.
pub(crate) fn gauss(x: usize, y: usize, frame: i64, channel: u64) -> f32 {
    let (x, y, f) = (x as u64, y as u64, frame as u64);
    let s = hash(x, y, f, channel) + hash(x, y, f, channel + 8) + hash(x, y, f, channel + 16);
    (s - 1.5) * 2.0
}

/// One layer of the subject: coverage and premultiplied colour per pixel.
struct Layer {
    a: Vec<f32>,
    c: Vec<[f32; 3]>,
}

impl Layer {
    fn new() -> Self {
        Self { a: vec![0.0; WIDTH * HEIGHT], c: vec![[0.0; 3]; WIDTH * HEIGHT] }
    }

    /// Puts this layer over `under`.
    fn over(&self, under: &mut Self) {
        for i in 0..WIDTH * HEIGHT {
            let k = 1.0 - self.a[i];
            under.a[i] = self.a[i] + under.a[i] * k;
            for ch in 0..3 {
                under.c[i][ch] = self.c[i][ch] + under.c[i][ch] * k;
            }
        }
    }
}

/// Calls `f` with the index and centre of each pixel in a box.
fn each_pixel(x0: f32, y0: f32, x1: f32, y1: f32, mut f: impl FnMut(usize, [f32; 2])) {
    let xs = (x0.floor().max(0.0) as usize)..(x1.ceil().clamp(0.0, WIDTH as f32) as usize);
    let ys = (y0.floor().max(0.0) as usize)..(y1.ceil().clamp(0.0, HEIGHT as f32) as usize);
    for y in ys {
        for x in xs.clone() {
            f(y * WIDTH + x, [x as f32 + 0.5, y as f32 + 0.5]);
        }
    }
}

/// Fills `layer` over a box of pixels from a function of the pixel centre
/// giving coverage and straight colour.
fn paint(layer: &mut Layer, x0: f32, y0: f32, x1: f32, y1: f32, f: impl Fn([f32; 2]) -> (f32, [f32; 3])) {
    each_pixel(x0, y0, x1, y1, |i, p| {
        let (a, c) = f(p);
        if a > 0.0 {
            layer.a[i] = a;
            layer.c[i] = c.map(|v| v * a);
        }
    });
}

/// The subject at `frame`, without spill.
fn subject(frame: i64) -> Layer {
    let (dx, dy) = offset(frame);
    let mut out = Layer::new();

    // The ball, behind, lit from the top left.
    let ball = [300.0 + dx, 400.0 + dy];
    let mut layer = Layer::new();
    paint(&mut layer, ball[0] - 62.0, ball[1] - 62.0, ball[0] + 62.0, ball[1] + 62.0, |p| {
        let (u, v) = ((p[0] - ball[0]) / 60.0, (p[1] - ball[1]) / 60.0);
        let r = (u * u + v * v).sqrt();
        let lit = 0.35 + 0.65 * (1.0 - (u + 0.5).powi(2) * 0.4 - (v + 0.5).powi(2) * 0.4).max(0.0);
        (cover((r - 1.0) * 60.0), [0.55 * lit, 0.32 * lit, 0.22 * lit])
    });
    layer.over(&mut out);

    // The star.
    let centre = [450.0 + dx, 290.0 + dy];
    let corners = star(centre, 150.0, 62.0);
    let mut layer = Layer::new();
    paint(&mut layer, centre[0] - 152.0, centre[1] - 152.0, centre[0] + 152.0, centre[1] + 152.0, |p| {
        let shade = 0.85 + 0.15 * ((p[1] - centre[1]) / -150.0);
        (cover(polygon_distance(p, &corners)), [0.75 * shade, 0.45 * shade, 0.12 * shade])
    });
    layer.over(&mut out);

    // Strands of hair off the star's top, about a pixel wide.
    let mut hair = Layer::new();
    for s in 0..60u64 {
        let u = hash(s, 1, 0, 0);
        let root = [centre[0] - 40.0 + 80.0 * u, centre[1] - 150.0 + 110.0 * (u - 0.5).abs() * 2.0 + 10.0];
        let lean = (u - 0.5) * 1.6 + (hash(s, 2, 0, 0) - 0.5) * 0.5;
        let length = 50.0 + 70.0 * hash(s, 3, 0, 0);
        let width = 0.5 + 0.7 * hash(s, 4, 0, 0);
        let sway = 0.15 * ((frame - FIRST) as f32 * 0.4 + s as f32).sin();
        let points: Vec<[f32; 2]> = (0..=12)
            .map(|k| {
                let t = k as f32 / 12.0;
                let bend = (lean + sway) * t;
                [root[0] + length * t * bend.sin(), root[1] - length * t * bend.cos()]
            })
            .collect();
        for w in points.windows(2) {
            let (a, b) = (w[0], w[1]);
            let pad = width + 2.0;
            each_pixel(
                a[0].min(b[0]) - pad,
                a[1].min(b[1]) - pad,
                a[0].max(b[0]) + pad,
                a[1].max(b[1]) + pad,
                |i, p| {
                    let c = cover(segment_distance(p, a, b) - width * 0.5) * 0.9;
                    if c > hair.a[i] {
                        hair.a[i] = c;
                        hair.c[i] = [0.12 * c, 0.07 * c, 0.04 * c];
                    }
                },
            );
        }
    }
    hair.over(&mut out);

    // The veil, see-through, in front of the star's right arm.
    let veil = [600.0 + dx, 250.0 + dy];
    let mut layer = Layer::new();
    paint(&mut layer, veil[0] - 92.0, veil[1] - 52.0, veil[0] + 92.0, veil[1] + 52.0, |p| {
        let (u, v) = ((p[0] - veil[0]) / 90.0, (p[1] - veil[1]) / 50.0);
        let r = (u * u + v * v).sqrt();
        (0.35 * cover((r - 1.0) * 50.0), [0.6, 0.65, 0.7])
    });
    layer.over(&mut out);
    out
}

/// How bright the screen's light is at a pixel: brightest above the centre.
fn light(x: f32, y: f32) -> f32 {
    let (u, v) = ((x - 0.45 * WIDTH as f32) / (0.5 * WIDTH as f32), (y - 0.35 * HEIGHT as f32) / (0.6 * HEIGHT as f32));
    0.92 + 0.16 * (-(u * u + v * v)).exp()
}

/// A box blur of `v`, `r` pixels each way, across then down.
fn box_blur(v: &[f32], r: usize) -> Vec<f32> {
    let mut across = vec![0.0; v.len()];
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let (x0, x1) = (x.saturating_sub(r), (x + r).min(WIDTH - 1));
            across[y * WIDTH + x] = (x0..=x1).map(|x| v[y * WIDTH + x]).sum::<f32>() / (x1 - x0 + 1) as f32;
        }
    }
    let mut out = vec![0.0; v.len()];
    for y in 0..HEIGHT {
        let (y0, y1) = (y.saturating_sub(r), (y + r).min(HEIGHT - 1));
        for x in 0..WIDTH {
            out[y * WIDTH + x] = (y0..=y1).map(|y| across[y * WIDTH + x]).sum::<f32>() / (y1 - y0 + 1) as f32;
        }
    }
    out
}

/// The plate's frame `frame` and its truth.
#[must_use]
pub fn frame(frame: i64) -> Frame {
    let subject = subject(frame);

    // Spill: green bounced from the screen, strongest at the subject's edges.
    let screen_near = box_blur(&subject.a.iter().map(|a| 1.0 - a).collect::<Vec<_>>(), 12);

    // What's in front of the screen and not the subject: markers and a stand.
    let mut rig = Layer::new();
    for (k, m) in [[90.0, 90.0], [870.0, 80.0], [90.0, 470.0], [870.0, 250.0]].iter().enumerate() {
        let c = if k % 2 == 0 { [0.02, 0.12, 0.03] } else { [0.03, 0.03, 0.03] };
        paint(&mut rig, m[0] - 9.0, m[1] - 9.0, m[0] + 9.0, m[1] + 9.0, |p| {
            let d = segment_distance(p, [m[0] - 7.0, m[1]], [m[0] + 7.0, m[1]]).min(segment_distance(
                p,
                [m[0], m[1] - 7.0],
                [m[0], m[1] + 7.0],
            ));
            (cover(d - 1.0), c)
        });
    }
    paint(&mut rig, 820.0, 320.0, 960.0, 540.0, |p| {
        let d = segment_distance(p, [930.0, 330.0], [850.0, 560.0]) - 7.0;
        (cover(d), [0.16, 0.16, 0.17])
    });

    let mut plate = Vec::with_capacity(WIDTH * HEIGHT);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let i = y * WIDTH + x;
            let l = light(x as f32 + 0.5, y as f32 + 0.5);
            let a = subject.a[i];
            let spill = 0.2 * screen_near[i] * a;
            let fg = [subject.c[i][0], subject.c[i][1] + spill * SCREEN[1], subject.c[i][2] + spill * SCREEN[2] * 0.5];
            let mut c: [f32; 3] = std::array::from_fn(|ch| fg[ch] + SCREEN[ch] * l * (1.0 - a));
            let k = 1.0 - rig.a[i];
            for (ch, v) in c.iter_mut().enumerate() {
                *v = rig.c[i][ch] + *v * k;
                *v = (*v + (0.02 * *v + 0.0015) * gauss(x, y, frame, ch as u64)).max(0.0);
            }
            plate.push([c[0], c[1], c[2], 1.0]);
        }
    }
    Frame { plate, alpha: subject.a, fg: subject.c }
}

/// The background: a sky with a low, bright sun and two ranges of hills.
#[must_use]
pub fn background() -> Vec<[f32; 4]> {
    let mut out = Vec::with_capacity(WIDTH * HEIGHT);
    let sun = [700.0, 230.0];
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let t = fy / HEIGHT as f32;
            let mut c = [0.18 + 0.5 * t, 0.32 + 0.4 * t, 0.65 + 0.15 * t];
            let d = ((fx - sun[0]).powi(2) + (fy - sun[1]).powi(2)).sqrt();
            let glow = 6.0 * cover(d - 22.0) + 0.8 * (-d / 90.0).exp();
            c = [c[0] + glow, c[1] + glow * 0.85, c[2] + glow * 0.6];
            let far = 330.0 + 30.0 * (fx / 97.0).sin() + 14.0 * (fx / 31.0 + 1.0).sin();
            let near = 400.0 + 40.0 * (fx / 150.0 + 2.0).sin() + 10.0 * (fx / 23.0).sin();
            let a_far = cover(far - fy);
            let a_near = cover(near - fy);
            let texture = 1.0 + 0.15 * (hash(x as u64 / 3, y as u64 / 3, 7, 0) - 0.5);
            for (ch, v) in c.iter_mut().enumerate() {
                let hill_far = [0.16, 0.22, 0.20][ch];
                let hill_near = [0.10, 0.16, 0.06][ch] * texture;
                *v = *v * (1.0 - a_far) + hill_far * a_far;
                *v = *v * (1.0 - a_near) + hill_near * a_near;
            }
            out.push([c[0], c[1], c[2], 1.0]);
        }
    }
    out
}

/// A garbage shape for the plate: everything outside a loose box around
/// the subject, as Roto's `shapes` value (top-left origin, y down).
#[must_use]
pub fn garbage_shapes() -> &'static str {
    r#"[{"name": "Garbage", "points": [[190, 10], [790, 10], [790, 525], [190, 525]], "feather": 10, "invert": true}]"#
}
