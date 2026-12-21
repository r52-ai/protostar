// CopyMatte's kernel: reference.rs. The prelude gives `read_in` and
// `read_matte`. sys.extra[0] is (the alpha's slot in the output's rgba,
// the matte's alpha slot, 0, 0); params.premultiply is 1 to premultiply.

// Channel s of v, without indexing a vector at run time.
fn slot_of(v: vec4<f32>, s: f32) -> f32 {
    let hot = vec4<f32>(0.0, 1.0, 2.0, 3.0) == vec4<f32>(s);
    return dot(v, select(vec4<f32>(0.0), vec4<f32>(1.0), hot));
}

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    let e = sys.extra[0];
    let m = slot_of(read_matte(p), e.y);
    var c = read_in(p);
    if (params.premultiply == 1u) {
        c = c * clamp(m, 0.0, 1.0);
    }
    let is_alpha = vec4<f32>(0.0, 1.0, 2.0, 3.0) == vec4<f32>(e.x);
    return select(c, vec4<f32>(m), is_alpha);
}
