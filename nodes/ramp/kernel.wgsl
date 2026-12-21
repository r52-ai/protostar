// Ramp's kernel: reference.rs. The options are in the manifest's order.

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    let d = params.end - params.start;
    let q = vec2<f32>(p) + 0.5 - params.start;
    let long = dot(d, d);
    var t = 1.0;
    if (long > 0.0) {
        if (params.shape == 1u) {
            t = sqrt(dot(q, q) / long);
        } else {
            t = dot(q, d) / long;
        }
    }
    t = clamp(t, 0.0, 1.0);
    if (params.ease == 1u) {
        t = t * t * (3.0 - 2.0 * t);
    }
    return params.start_colour + t * (params.end_colour - params.start_colour);
}
