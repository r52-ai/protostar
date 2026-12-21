// InvertAlpha's kernel: reference.rs. The prelude gives `read_in`, which is
// 0 past the input's data window. sys.extra[0].x is the alpha's slot.

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    // The alpha, without indexing a vector at run time.
    let hot = vec4<f32>(0.0, 1.0, 2.0, 3.0) == vec4<f32>(sys.extra[0].x);
    let alpha = dot(read_in(p), select(vec4<f32>(0.0), vec4<f32>(1.0), hot));
    return vec4<f32>(1.0 - alpha);
}
