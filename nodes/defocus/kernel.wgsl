// Defocus's kernel: reference.rs, gathering every pixel in reach.
// sys.extra[0] is (reach, 1 by depth, the depth's slot, 0) and [1] (size,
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
    let reach = i32(sys.extra[0].x);
    let zp = distance_at(p, dwin, hot);
    let rp = radius(zp);
    var sum = vec4<f32>(0.0);
    var total = 0.0;
    for (var dy = -reach; dy <= reach; dy = dy + 1) {
        for (var dx = -reach; dx <= reach; dx = dx + 1) {
            let o = vec2<i32>(dx, dy);
            let zq = distance_at(p + o, dwin, hot);
            var r = radius(zq);
            if (zq > zp) {
                r = min(r, rp);
            }
            let d = sqrt(f32(dx * dx + dy * dy));
            if (d < r + 0.5) {
                let v = clamp(r - d + 0.5, 0.0, 1.0) / max(r + 0.5, 3.14159265 * (r * r + 1.0 / 12.0));
                sum = sum + v * read_in(rep(p + o, win));
                total = total + v;
            }
        }
    }
    return sum / total;
}
