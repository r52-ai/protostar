// Despill's kernel: reference.rs. The prelude gives `params`, `read_in` and
// the shared controls. sys.extra[0] is (1 for a green screen, 0, 0, 0);
// sys.extra[1] is the working space's luma weights (r, g, b, 0).

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    let px = read_in(p);
    let green = sys.extra[0].x == 1.0;
    let luma = sys.extra[1].xyz;
    let screen = select(px.b, px.g, green);
    let other = select(px.g, px.b, green);
    var limit = 0.5 * (px.r + other);
    if (params.limit == 1u) {
        limit = max(px.r, other);
    } else if (params.limit == 2u) {
        limit = min(px.r, other);
    }
    let spill = max(screen - limit, 0.0) * params.amount;
    var rgb = px.rgb - select(vec3<f32>(0.0, 0.0, spill), vec3<f32>(0.0, spill, 0.0), green);
    if (params.keep_brightness == 1u) {
        rgb = rgb + vec3<f32>(spill * select(luma.b, luma.g, green));
    }
    return vec4<f32>(rgb, px.a);
}
