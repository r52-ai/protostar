// The resampling kernel Transform and Reformat share: resample.rs's Warp,
// both passes worked out per output pixel. Pass one filters down the
// source's columns, pass two across the results.
//
// Filter offsets snap to 1/64 of a pixel, as the CPU's do, so a tap's
// weight jumps where the offset crosses a half step. To jump where the f64
// CPU reference does, positions and offsets are double-float (a pair of
// f32 adding up to the value). Each is a sum of whole numbers times
// coefficients worked out in f64 on the CPU, split into parts of 8
// significant bits so every product is exact; only the sums round, and
// two_sum keeps what they lose.
//
// sys.extra, pass two from 0, pass one from 6:
//   +0, +1  a, b: the position is a·n1 + b·n2 + c
//   +2      (c high, c low, c' high, c' low)
//   +3..+5  q, qa, qb: the offset of tap k, in 64ths, is
//           q·k + qa·n1 + qb·n2 + c'
//   (pass two: n1, n2 = the output pixel's x, y; pass one: n1 = output
//   row, n2 = source column)
//   12      (kind: 0 impulse, 1 cubic, 2 Lanczos; cubic B; cubic C; Lanczos a)
//   13      (support, wide_x, wide_y, 1 when x and y swap)
//   14      (mix, 1 when the mask is connected, 1 when nothing is left, 0)
//   15      (1, 0, 0, 0): see two_sum

const PI: f32 = 3.14159265358979;
// resample.rs's NEAR: within 2^-20 of a pixel of a boundary counts as on
// it, so ties go as the CPU's do.
const NEAR: f32 = 9.5367431640625e-7;

// a + b exactly, as (sum, error). GPU compilers may simplify floating
// point as if it were exact, which would make the error 0; multiplying by
// a 1 they can't see (sys.extra[15].x) stops them.
fn two_sum(a: f32, b: f32) -> vec2<f32> {
    let one = sys.extra[15].x;
    let s = (a + b) * one;
    let bb = (s - a) * one;
    return vec2<f32>(s, (a - (s - bb)) + (b - bb));
}

fn add(x: vec2<f32>, t: f32) -> vec2<f32> {
    let s = two_sum(x.x, t);
    return vec2<f32>(s.x, s.y + x.y);
}

// x + t, normalised.
fn plus(x: vec2<f32>, t: f32) -> vec2<f32> {
    let y = add(x, t);
    return two_sum(y.x, y.y);
}

// a·n1 + b·n2 + c, double-float.
fn position(n1: f32, a: vec4<f32>, n2: f32, b: vec4<f32>, c: vec2<f32>) -> vec2<f32> {
    var x = c;
    x = add(x, n1 * a.x);
    x = add(x, n2 * b.x);
    x = add(x, n1 * a.y);
    x = add(x, n2 * b.y);
    x = add(x, n1 * a.z);
    x = add(x, n2 * b.z);
    return two_sum(x.x, x.y);
}

// Tap k's offset from the position, snapped to 64ths, for the pass whose
// coefficients start at sys.extra[at].
fn offset(at: i32, k: i32, n1: f32, n2: f32) -> f32 {
    let e = sys.extra;
    let c = e[at + 2].zw;
    let t = position(n1, e[at + 4], n2, e[at + 5], c);
    let raw = position(f32(k), e[at + 3], 0.0, vec4<f32>(0.0), t);
    let v = plus(raw, sign(raw.x) * NEAR * 64.0);
    // Rust's round, half away from zero, of v.x + v.y: a tie in v.x goes
    // the way v.y leans.
    var r = round_away(v.x);
    if (abs(v.x - trunc(v.x)) == 0.5 && v.y * sign(v.x) < 0.0) {
        r = r - sign(v.x);
    }
    return r / 64.0;
}

fn floor_df(x: vec2<f32>) -> i32 {
    let f = floor(x.x);
    if (f == x.x) {
        return i32(f + floor(x.y));
    }
    return i32(f);
}

fn ceil_df(x: vec2<f32>) -> i32 {
    let c = ceil(x.x);
    if (c == x.x) {
        return i32(c + ceil(x.y));
    }
    return i32(c);
}

// Rust's f64::round: half away from zero.
fn round_away(x: f32) -> f32 {
    return sign(x) * floor(abs(x) + 0.5);
}

fn sinc(x: f32) -> f32 {
    if (x == 0.0) {
        return 1.0;
    }
    let px = PI * x;
    return sin(px) / px;
}

fn weight(x_: f32) -> f32 {
    let x = abs(x_);
    let f = sys.extra[12];
    if (f.x == 2.0) {
        if (x < f.w) {
            return sinc(x) * sinc(x / f.w);
        }
        return 0.0;
    }
    let b = f.y;
    let c = f.z;
    let x2 = x * x;
    let x3 = x2 * x;
    if (x < 1.0) {
        return ((12.0 - 9.0 * b - 6.0 * c) * x3 + (-18.0 + 12.0 * b + 6.0 * c) * x2 + (6.0 - 2.0 * b)) / 6.0;
    }
    if (x < 2.0) {
        return ((-b - 6.0 * c) * x3 + (6.0 * b + 30.0 * c) * x2 + (-12.0 * b - 48.0 * c) * x + (8.0 * b + 24.0 * c)) / 6.0;
    }
    return 0.0;
}

fn swapped() -> bool {
    return sys.extra[13].w == 1.0;
}

// Source pixel (i, j) in the pass's own axes.
fn source(i: i32, j: i32) -> vec4<f32> {
    if (swapped()) {
        return read_in(vec2<i32>(j, i));
    }
    return read_in(vec2<i32>(i, j));
}

// The nearest pixel: down the pass's y axis floor, across ceil − 1, as the
// CPU breaks ties.
fn nearest(pos: vec2<f32>, along_y: bool) -> i32 {
    if (along_y) {
        return floor_df(plus(pos, NEAR));
    }
    return ceil_df(plus(pos, -NEAR)) - 1;
}

// The first and last tap, and what each tap's offset is divided by.
fn taps(pos: vec2<f32>, widen: f32) -> vec2<i32> {
    let centre = pos.x - 0.5;
    let reach = sys.extra[13].x * widen;
    return vec2<i32>(i32(ceil(centre - reach)), i32(floor(centre + reach)));
}

// Pass one: column i of the source, filtered down to output row y.
fn column(i: i32, y: i32) -> vec4<f32> {
    let e = sys.extra;
    let pos = position(f32(y), e[6], f32(i), e[7], e[8].xy);
    let along_y = !swapped();
    if (e[12].x == 0.0) {
        return source(i, nearest(pos, along_y));
    }
    let widen = e[13].z;
    let k = taps(pos, widen);
    var sum = vec4<f32>(0.0);
    var total = 0.0;
    for (var j = k.x; j <= k.y; j++) {
        let w = weight(offset(6, j, f32(y), f32(i)));
        if (w == 0.0) {
            continue;
        }
        sum += w * source(i, j);
        total += w;
    }
    if (total == 0.0) {
        return vec4<f32>(0.0);
    }
    return sum / total;
}

// Pass two: the columns filtered across to output pixel p.
fn warp(p: vec2<i32>) -> vec4<f32> {
    let e = sys.extra;
    let pos = position(f32(p.x), e[0], f32(p.y), e[1], e[2].xy);
    let along_y = swapped();
    if (e[12].x == 0.0) {
        return column(nearest(pos, along_y), p.y);
    }
    let widen = e[13].y;
    let k = taps(pos, widen);
    var sum = vec4<f32>(0.0);
    var total = 0.0;
    for (var i = k.x; i <= k.y; i++) {
        let w = weight(offset(0, i, f32(p.x), f32(p.y)));
        if (w == 0.0) {
            continue;
        }
        sum += w * column(i, p.y);
        total += w;
    }
    if (total == 0.0) {
        return vec4<f32>(0.0);
    }
    return sum / total;
}

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    let e = sys.extra[14];
    var v = vec4<f32>(0.0);
    if (e.z == 0.0) {
        v = warp(p);
    }
    var m = e.x;
    if (e.y == 1.0) {
        m = m * clamp(read_mask(p).w, 0.0, 1.0);
    }
    if (m == 1.0) {
        return v;
    }
    let before = read_in(p);
    return before + (v - before) * m;
}
