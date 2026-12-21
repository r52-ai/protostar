// Grade's kernel: reference.rs, four channels at once. The prelude gives
// `params`, `read_in` and the shared controls.

const TINY: f32 = 1e-6;
const BIG: f32 = 3.4028235e38;

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    var v = read_in(p);

    // Contrast about the pivot; below 0 a straight line, as Nuke's
    // ColorCorrect does.
    let bend = (params.contrast != vec4<f32>(1.0)) & (v != vec4<f32>(0.0));
    if (any(bend)) {
        let pivot = max(params.pivot, TINY);
        let c = max(params.contrast, vec4<f32>(0.0));
        let up = min(pivot * pow(max(v, vec4<f32>(1e-30)) / pivot, c), vec4<f32>(BIG));
        let down = max(v * min(pow(vec4<f32>(pivot), 1.0 - c), vec4<f32>(BIG)), vec4<f32>(-BIG));
        v = select(v, select(down, up, v > vec4<f32>(0.0)), bend);
    }

    // Black and white point to lift and gain, never dividing by zero; the
    // gap keeps its sign, as Rust's copysign does.
    var span = params.whitepoint - params.blackpoint;
    let negative = (bitcast<vec4<u32>>(span) & vec4<u32>(0x80000000u)) != vec4<u32>(0u);
    span = select(span, select(vec4<f32>(TINY), vec4<f32>(-TINY), negative), abs(span) < vec4<f32>(TINY));
    let a = params.multiply * (params.gain - params.lift) / span;
    let b = params.offset + params.lift - a * params.blackpoint;
    var out = a * v + b;

    // Gamma: a curve up to 1, a straight line above, negatives untouched.
    let g = max(params.gamma, vec4<f32>(TINY));
    let curve = pow(max(out, vec4<f32>(1e-30)), 1.0 / g);
    let line = 1.0 + (out - 1.0) / g;
    let bent = select(select(out, curve, out > vec4<f32>(0.0)), line, out > vec4<f32>(1.0));
    out = select(bent, out, g == vec4<f32>(1.0));

    if (params.black_clamp != 0u) {
        out = max(out, vec4<f32>(0.0));
    }
    if (params.white_clamp != 0u) {
        out = min(out, vec4<f32>(1.0));
    }
    return clamp(out, vec4<f32>(-BIG), vec4<f32>(BIG));
}
