// MatteOp's kernel: reference.rs. The prelude gives `read_a`, `read_b` and
// `read_garbage`, and `has_b()` and `has_garbage()`; an absent B (or one
// without this layer, or an invert) reads as 0. params.op is the
// operation's place in the manifest's list.

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    let a = read_a(p);
    var b = vec4<f32>(0.0);
    if (has_b()) {
        b = read_b(p);
    }
    var v: vec4<f32>;
    switch params.op {
        case 0u: { v = max(a, b); }
        case 1u: { v = min(a, b); }
        case 2u: { v = a * b; }
        case 3u: { v = a - b; }
        default: { v = vec4<f32>(1.0) - a; }
    }
    if (has_garbage()) {
        v = v * (1.0 - clamp(read_garbage(p).w, 0.0, 1.0));
    }
    return v;
}
