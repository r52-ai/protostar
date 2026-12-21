// Shuffle's kernel: reference.rs. sys.extra[0..4] is where each output
// channel comes from: (0 keep, 1 in, 2 copy, 3 a constant; the slot; the
// constant); [4].x is 1 for the matte output. Slots are picked with a dot product, since D3D's FXC handles
// indexing a vector at run time badly.

fn pick(e: vec4<f32>, keep: f32, a: vec4<f32>, b: vec4<f32>) -> f32 {
    let hot = select(vec4<f32>(0.0), vec4<f32>(1.0), vec4<f32>(0.0, 1.0, 2.0, 3.0) == vec4<f32>(e.y));
    if (e.x == 1.0) {
        return dot(a, hot);
    }
    if (e.x == 2.0) {
        return dot(b, hot);
    }
    return select(keep, e.z, e.x == 3.0);
}

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    let a = read_in(p);
    let b = read_copy(p);
    let k = read_before(p);
    let alpha = pick(sys.extra[3], k.w, a, b);
    if (sys.extra[4].x == 1.0) {
        return vec4<f32>(alpha);
    }
    return vec4<f32>(
        pick(sys.extra[0], k.x, a, b),
        pick(sys.extra[1], k.y, a, b),
        pick(sys.extra[2], k.z, a, b),
        alpha,
    );
}
