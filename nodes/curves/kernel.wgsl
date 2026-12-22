// Curve knots share the CPU's [input, output, tangent, padding] layout.
// Each header has the first knot index, count, smooth flag and tail mode.
fn transfer(x: f32, channel: u32) -> f32 {
    let h = sys.extra[channel];
    // Match the reference for infinities and NaNs, including held ends.
    if h.y == 0.0 || (bitcast<u32>(x) & 0x7f800000u) == 0x7f800000u { return x; }
    var lo = u32(h.x);
    var hi = lo + u32(h.y) - 1u;
    let first = job_data[lo];
    let last = job_data[hi];
    if x <= first.x || x >= last.x {
        let p = select(first, last, x >= last.x);
        let slope = select(select(1.0, p.z, h.w == 1.0), 0.0, h.w == 2.0);
        return p.y + (x - p.x) * slope;
    }
    while hi > lo + 1u {
        let mid = (lo + hi) / 2u;
        if job_data[mid].x <= x { lo = mid; } else { hi = mid; }
    }
    let a = job_data[lo];
    let b = job_data[hi];
    let width = b.x - a.x;
    let t = (x - a.x) / width;
    let dy = b.y - a.y;
    if h.z == 0.0 { return a.y + dy * t; }
    let m = width * a.z;
    let n = width * b.z;
    return a.y + t * (m + t * (3.0 * dy - 2.0 * m - n + t * (m + n - 2.0 * dy)));
}

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    let v = read_in(p);
    return vec4<f32>(transfer(transfer(v.r, 0u), 1u),
                     transfer(transfer(v.g, 0u), 2u),
                     transfer(transfer(v.b, 0u), 3u), v.a);
}
