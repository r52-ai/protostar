// EdgeBlur's kernel: reference.rs, in two passes. Pass 0 blurs `in`
// across; pass 1 blurs that down (`read_pass`) and mixes the matte towards
// it by the edge amount. Past the input's data window its edge pixels
// repeat. sys.extra[0] is (reach across, reach down, 1 / the sum of the
// weights across, the same down), sys.extra[1].x is 1 / edge width.

// The weight before scaling of the pixel i from the centre, for a blur
// `size` wide: crate::blur's Filter::raw, by params.filter_ (box,
// triangle, quadratic, gaussian).
fn raw_weight(i: i32, size: f32) -> f32 {
    let fi = f32(i);
    let t = fi / size;
    if (params.filter_ == 0u) {
        let half = size * 0.5;
        return max(min(fi + 0.5, half) - max(fi - 0.5, -half), 0.0);
    }
    if (params.filter_ == 1u) {
        return max(1.0 - t, 0.0);
    }
    if (params.filter_ == 2u) {
        if (t < 0.5) {
            return 0.75 - t * t;
        }
        let u = max(1.5 - t, 0.0);
        return 0.5 * u * u;
    }
    let u = t * 2.3548200450309493;
    return exp(-0.5 * u * u);
}

fn weight(i: i32, size: f32, reach: i32, inv_total: f32) -> f32 {
    if (reach == 0) {
        return 1.0;
    }
    return raw_weight(abs(i), size) * inv_total;
}

// `in` at p, its edge pixels repeated past its data window.
fn at(p: vec2<i32>) -> vec4<f32> {
    let w = window_in();
    if (w.z <= w.x || w.w <= w.y) {
        return vec4<f32>(0.0);
    }
    return read_in(clamp(p, w.xy, w.zw - vec2<i32>(1)));
}

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    let e = sys.extra[0];
    if (sys.pass_index == 0u) {
        let r = i32(e.x);
        var row = vec4<f32>(0.0);
        for (var dx = -r; dx <= r; dx = dx + 1) {
            row = row + weight(dx, params.size.x, r, e.z) * at(p + vec2<i32>(dx, 0));
        }
        return row;
    }
    let r = i32(e.y);
    var b = vec4<f32>(0.0);
    for (var dy = -r; dy <= r; dy = dy + 1) {
        b = b + weight(dy, params.size.y, r, e.w) * read_pass(p + vec2<i32>(0, dy));
    }
    let a = at(p);
    let c = clamp(b, vec4<f32>(0.0), vec4<f32>(1.0));
    let amount = pow(4.0 * c * (vec4<f32>(1.0) - c), vec4<f32>(sys.extra[1].x));
    return a + amount * (b - a);
}
