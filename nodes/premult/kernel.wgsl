// Premult's kernel: reference.rs. `alpha` is the layer holding the alpha;
// sys.extra[0] is (alpha's slot in it, 1 when that is the layer itself,
// 1 to divide, 0). Written without loops over channels, which D3D's FXC
// compiler can't unroll.

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    let c = read_in(p);
    let e = sys.extra[0];
    let slot = u32(e.x);
    let one_hot = vec4<u32>(0u, 1u, 2u, 3u) == vec4<u32>(slot);
    let a = dot(read_alpha(p), select(vec4<f32>(0.0), vec4<f32>(1.0), one_hot));
    let divide = e.z == 1.0;
    // As Nuke: multiply by alpha held to 0..1; divide only where alpha is
    // between 0 and 1.
    if (divide && (a <= 0.0 || a >= 1.0)) {
        return c;
    }
    let scaled = select(c * clamp(a, 0.0, 1.0), c / a, divide);
    // The alpha itself stays when it is in this layer.
    return select(scaled, c, one_hot & vec4<bool>(e.y == 1.0));
}
