// Map channels are data. Do not divide coordinates by alpha or clamp UV.
fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    let map_value = read_map(p);
    let ports = vec3<i32>(sys.extra[0].xyz);
    var a = 1.0;
    if (ports.z >= 0) {
        a = clamp(map_value[ports.z], 0.0, 1.0);
        if (!(a > 0.0)) { return vec4<f32>(0.0); }
    }
    let uv = vec2<f32>(map_value[ports.x], map_value[ports.y]);
    let scale = sys.extra[1].xy;
    let q = uv * scale + sys.extra[1].zw;
    let centre = floor(q) + 0.5;
    let snap = abs(q - centre) <= abs(scale) * 1.1920929e-7;
    return filtered(select(q, centre, snap)) * a;
}
