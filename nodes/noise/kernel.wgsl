// Noise's kernel: reference.rs, after grain/noise.wgsl. sys.extra[0] is
// (octaves, 1 for billowy, contrast, 0); job_data holds two vec4s an
// octave: (where pixel (0, 0) lies, frequency) and (strength, 0, 0, 0).

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    let e = sys.extra[0];
    let q = vec2<f32>(p) + 0.5;
    var n = 0.0;
    for (var i = 0; i < i32(e.x); i = i + 1) {
        let o = job_data[2 * i];
        let v = noise(vec3<f32>(q * o.w + o.xy, o.z));
        n = n + job_data[2 * i + 1].x * select(v, abs(v), e.y == 1.0);
    }
    let t = clamp(select(0.5 + e.z * n, 2.0 * e.z * n, e.y == 1.0), 0.0, 1.0);
    return params.dark_colour + t * (params.bright_colour - params.dark_colour);
}
