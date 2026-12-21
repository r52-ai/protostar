// Multiply's kernel: reference.rs, four channels at once. The operations
// are in the manifest's order.

const BIG: f32 = 3.4028235e38;

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    let v = read_in(p);
    var out = v;
    if (params.operation == 0u) {
        out = v * params.value;
    } else if (params.operation == 1u) {
        out = v + params.value;
    } else if (params.operation == 2u) {
        let bent = pow(max(v, vec4<f32>(1e-30)), 1.0 / max(params.value, vec4<f32>(1e-6)));
        out = select(v, bent, v > vec4<f32>(0.0));
    } else if (params.operation == 3u) {
        out = min(max(v, params.minimum), params.maximum);
    } else {
        out = 1.0 - v;
    }
    return clamp(out, vec4<f32>(-BIG), vec4<f32>(BIG));
}
