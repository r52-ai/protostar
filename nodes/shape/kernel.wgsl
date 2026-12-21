// Shape's kernel: reference.rs. sys.extra: (centre, half size), (sine,
// cosine, corner, softness), (border, 1 for an ellipse, 0, 0), colour.

fn main_pixel(at: vec2<i32>) -> vec4<f32> {
    let size = sys.extra[0].zw;
    let e1 = sys.extra[1];
    let border = sys.extra[2].x;
    let colour = sys.extra[3];
    if (size.x <= 0.0 || size.y <= 0.0) {
        return vec4<f32>(0.0);
    }
    let q = vec2<f32>(at) + 0.5 - sys.extra[0].xy;
    let p = vec2<f32>(e1.y * q.x - e1.x * q.y, e1.x * q.x + e1.y * q.y);
    var d = 0.0;
    if (sys.extra[2].y == 1.0) {
        let a = p / size;
        let b = a / size;
        let n = sqrt(dot(a, a));
        let g = sqrt(dot(b, b));
        if (g > 1e-12) {
            d = n * (n - 1.0) / g;
        } else {
            d = -min(size.x, size.y);
        }
        let least = min(size.x, size.y);
        d = d + min(e1.w / least, 1.0) * ((n - 1.0) * least - d);
    } else {
        let e = abs(p) - size + e1.z;
        let o = max(e, vec2<f32>(0.0));
        d = sqrt(dot(o, o)) + min(max(e.x, e.y), 0.0) - e1.z;
    }
    if (border > 0.0) {
        d = abs(d + border / 2.0) - border / 2.0;
    }
    let c = clamp(0.5 - d / (1.0 + e1.w), 0.0, 1.0);
    let a = colour.a * (c + min(e1.w, 1.0) * (c * c * (3.0 - 2.0 * c) - c));
    return vec4<f32>(colour.rgb * a, a);
}
