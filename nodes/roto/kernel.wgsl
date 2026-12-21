// Roto's kernel: reference.rs, pixel by pixel. The CPU flattens every
// shape and builds its band (ADR 0025); the kernel reads them from
// job_data (ADR 0024).
//
// sys.extra[0].x: how many shapes. job_data: four vec4 per shape, then
// the points and quads they point to:
//   [4i]     (first point of the shape, its count, first feather point, count)
//   [4i + 1] (first quad, its count, opacity, 1 if inverted)
//   [4i + 2] (feather type 0..3, falloff, 0, 0)
//   [4i + 3] its bounds: x0, y0, x1, y1
// A point is one vec4 (x, y, 0, 0); a quad three: (m0, m1), (f0, f1),
// (the ramp at m0, at m1, 0, 0).

fn point_at(i: i32) -> vec2<f32> {
    return job_data[i].xy;
}

// The area of pixel `px` to the right of the edge a → b, within the rows
// it spans, signed by whether it runs down or up.
fn edge_area(a: vec2<f32>, b: vec2<f32>, px: vec2<f32>) -> f32 {
    if (a.y == b.y) {
        return 0.0;
    }
    var sign = 1.0;
    var top = a;
    var bottom = b;
    if (b.y < a.y) {
        sign = -1.0;
        top = b;
        bottom = a;
    }
    let y0 = max(top.y, px.y);
    let y1 = min(bottom.y, px.y + 1.0);
    if (y0 >= y1) {
        return 0.0;
    }
    let slope = (bottom.x - top.x) / (bottom.y - top.y);
    let xa = top.x + slope * (y0 - top.y) - px.x;
    let xb = top.x + slope * (y1 - top.y) - px.x;
    let lo = min(xa, xb);
    let hi = max(xa, xb);
    var right = 0.0;
    if (hi <= 0.0) {
        right = 1.0;
    } else if (lo >= 1.0) {
        right = 0.0;
    } else if (hi - lo < 1e-6) {
        right = 1.0 - clamp(0.5 * (lo + hi), 0.0, 1.0);
    } else {
        right = (share(hi) - share(lo)) / (hi - lo);
    }
    return sign * (y1 - y0) * right;
}

// The integral of the share of a pixel's width right of x.
fn share(x: f32) -> f32 {
    if (x <= 0.0) {
        return x;
    }
    if (x >= 1.0) {
        return 0.5;
    }
    return x - 0.5 * x * x;
}

// How much of pixel px the polygon of `count` points from `first` covers,
// and whether the pixel's centre is inside it (x: coverage, y: 1 inside).
fn cover_and_inside(first: i32, count: i32, px: vec2<f32>) -> vec2<f32> {
    var sum = 0.0;
    var winding = 0;
    let c = px + vec2<f32>(0.5);
    for (var i = 0; i < count; i += 1) {
        let a = point_at(first + i);
        let b = point_at(first + (i + 1) % count);
        sum += edge_area(a, b, px);
        if ((a.y <= c.y) != (b.y <= c.y)) {
            let x = a.x + (b.x - a.x) * (c.y - a.y) / (b.y - a.y);
            if (x > c.x) {
                winding += select(-1, 1, b.y > a.y);
            }
        }
    }
    return vec2<f32>(min(abs(sum), 1.0), select(0.0, 1.0, winding != 0));
}

fn cross2(a: vec2<f32>, b: vec2<f32>) -> f32 {
    return a.x * b.y - a.y * b.x;
}

// Where p lies in the quad a b c d, as (s, u), or (-1, -1) outside it.
fn inverse_bilinear(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>, c: vec2<f32>, d: vec2<f32>) -> vec2<f32> {
    let e = b - a;
    let f = d - a;
    let g = a - b + c - d;
    let h = p - a;
    let k2 = cross2(g, f);
    let k1 = cross2(e, f) + cross2(h, g);
    let k0 = cross2(h, e);
    let size = max(length(e) + length(f) + length(g), 1e-6);
    let none = vec2<f32>(-1.0);
    var vs = array<f32, 2>(0.0, 0.0);
    var n = 0;
    if (abs(k2) < 1e-5 * size * size) {
        if (abs(k1) < 1e-8 * size * size) {
            return none;
        }
        vs[0] = -k0 / k1;
        n = 1;
    } else {
        let w = k1 * k1 - 4.0 * k0 * k2;
        if (w < 0.0) {
            return none;
        }
        let r = sqrt(w);
        vs[0] = (-k1 - r) / (2.0 * k2);
        vs[1] = (-k1 + r) / (2.0 * k2);
        n = 2;
    }
    for (var i = 0; i < n; i += 1) {
        let v = vs[i];
        let dx = e.x + g.x * v;
        let dy = e.y + g.y * v;
        var u = 0.0;
        if (abs(dx) >= abs(dy)) {
            u = (h.x - f.x * v) / dx;
        } else {
            u = (h.y - f.y * v) / dy;
        }
        let eps = 1e-5;
        if (u >= -eps && u <= 1.0 + eps && v >= -eps && v <= 1.0 + eps) {
            return vec2<f32>(clamp(u, 0.0, 1.0), clamp(v, 0.0, 1.0));
        }
    }
    return none;
}

fn feather_curve(kind: f32, t: f32) -> f32 {
    if (kind == 1.0) {
        return t * t;
    }
    if (kind == 2.0) {
        return 1.0 - (1.0 - t) * (1.0 - t);
    }
    if (kind == 3.0) {
        return t * t * (3.0 - 2.0 * t);
    }
    return t;
}

// x to the power y as Rust's powf gives it at 0: 1 for y = 0, else 0.
fn power(x: f32, y: f32) -> f32 {
    if (y == 0.0) {
        return 1.0;
    }
    if (x <= 0.0) {
        return 0.0;
    }
    return pow(x, y);
}

// One shape's matte at pixel px, before opacity and invert.
fn shape_cover(s: i32, px: vec2<f32>) -> f32 {
    let h0 = job_data[4 * s];
    let h1 = job_data[4 * s + 1];
    let h2 = job_data[4 * s + 2];
    let b = job_data[4 * s + 3];
    if (px.x + 1.0 < b.x || px.y + 1.0 < b.y || px.x > b.z || px.y > b.w) {
        return 0.0;
    }
    let m = cover_and_inside(i32(h0.x), i32(h0.y), px);
    let f = cover_and_inside(i32(h0.z), i32(h0.w), px);
    let core = min(m.x, f.x);
    let c = px + vec2<f32>(0.5);
    var band = -1.0;
    var near = false;
    let q0 = i32(h1.x);
    for (var q = 0; q < i32(h1.y); q += 1) {
        let mm = job_data[q0 + 3 * q];
        let ff = job_data[q0 + 3 * q + 1];
        let aa = job_data[q0 + 3 * q + 2];
        let lo = min(min(mm.xy, mm.zw), min(ff.xy, ff.zw));
        let hi = max(max(mm.xy, mm.zw), max(ff.xy, ff.zw));
        if (lo.x <= px.x + 1.0 && hi.x >= px.x && lo.y <= px.y + 1.0 && hi.y >= px.y) {
            near = true;
            let su = inverse_bilinear(c, mm.xy, mm.zw, ff.zw, ff.xy);
            if (su.x >= 0.0) {
                let a0 = aa.x + (1.0 - 2.0 * aa.x) * su.y;
                let a1 = aa.y + (1.0 - 2.0 * aa.y) * su.y;
                band = max(band, a0 + (a1 - a0) * su.x);
            }
        }
    }
    var rest = 0.0;
    if (band >= 0.0) {
        rest = power(feather_curve(h2.x, clamp(band, 0.0, 1.0)), h2.y);
    } else if (core > 0.0 && m.y == 1.0 && f.y == 1.0 && near) {
        rest = 1.0;
    }
    return core + (1.0 - core) * rest;
}

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    let px = vec2<f32>(p);
    var out = 0.0;
    for (var s = 0; s < i32(sys.extra[0].x); s += 1) {
        let h1 = job_data[4 * s + 1];
        var a = shape_cover(s, px);
        if (h1.w == 1.0) {
            a = 1.0 - a;
        }
        a *= h1.z;
        out = out + a - out * a;
    }
    return vec4<f32>(out);
}
