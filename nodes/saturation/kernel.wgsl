// Saturation's kernel: reference.rs. sys.extra[0] is the luma weights.

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    let v = read_in(p);
    let luma = dot(v.rgb, sys.extra[0].xyz);
    return vec4<f32>(luma + (v.rgb - luma) * params.saturation, v.a);
}
