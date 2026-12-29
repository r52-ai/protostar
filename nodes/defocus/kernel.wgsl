// Defocus's kernel: reference.rs, gathering the precomputed aperture.
// sys.extra[0] is (tap count, 1 by depth, depth slot, unit iris area) and [1] (size,
// focus, maximum, 0).

const FAR: f32 = 1e30;

fn rep(p: vec2<i32>, w: vec4<i32>) -> vec2<i32> {
    return clamp(p, w.xy, w.zw - vec2<i32>(1));
}

fn empty(w: vec4<i32>) -> bool {
    return w.z <= w.x || w.w <= w.y;
}

// The distance at p, with "nothing here" made far away.
fn distance_at(p: vec2<i32>, w: vec4<i32>, hot: vec4<f32>) -> f32 {
    if (sys.extra[0].y == 0.0 || empty(w)) {
        return FAR;
    }
    let z = dot(read_depth(rep(p, w)), hot);
    if (z > 0.0 && z < FAR) {
        return z;
    }
    return FAR;
}

fn radius(z: f32) -> f32 {
    let e = sys.extra[1];
    if (sys.extra[0].y == 0.0) {
        return e.x;
    }
    return min(e.x * abs(1.0 - e.y / z), e.z);
}

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    let win = window_in();
    if (empty(win)) {
        return vec4<f32>(0.0);
    }
    let dwin = window_depth();
    let slot = vec4<f32>(0.0, 1.0, 2.0, 3.0) == vec4<f32>(sys.extra[0].z);
    let hot = select(vec4<f32>(0.0), vec4<f32>(1.0), slot);
    let count = i32(sys.extra[0].x);
    let zp = distance_at(p, dwin, hot);
    let rp = radius(zp);
    var sum = vec4<f32>(0.0);
    var total = 0.0;
    for (var i = 0; i < count; i += 1) {
        // Offset, distance to the centre in iris units, even-mode weight.
        let tap = job_data[i];
        let q = p + vec2<i32>(tap.xy);
        var v = tap.w;
        if (sys.extra[0].y != 0.0) {
            let zq = distance_at(q, dwin, hot);
            var r = radius(zq);
            if (zq > zp) {
                r = min(r, rp);
            }
            if (tap.z >= r + 0.5) { continue; }
            v = clamp(r - tap.z + 0.5, 0.0, 1.0) / max(r + 0.5, sys.extra[0].w * (r * r + 1.0 / 12.0));
        }
        sum = sum + v * read_in(rep(q, win));
        total = total + v;
    }
    return sum / total;
}
