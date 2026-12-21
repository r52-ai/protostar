// CornerPin's kernel: reference.rs. sys.extra holds H's three rows; after
// the first, how many reads across a pixel; after the second, 1 for Solid.

fn at(p: vec2<i32>) -> vec4<f32> {
    let w = window_in();
    if (p.x < w.x || p.y < w.y || p.x >= w.z || p.y >= w.w) {
        return vec4<f32>(0.0);
    }
    var v = read_in(p);
    if (sys.extra[1].w == 1.0) {
        v.a = 1.0;
    }
    return v;
}

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    let n = i32(sys.extra[0].w);
    var sum = vec4<f32>(0.0);
    for (var j = 0; j < n; j = j + 1) {
        for (var i = 0; i < n; i = i + 1) {
            let q = vec3<f32>(vec2<f32>(p) + (vec2<f32>(f32(i), f32(j)) + 0.5) / f32(n), 1.0);
            let w = dot(sys.extra[2].xyz, q);
            if (w <= 1e-9) {
                continue;
            }
            let uv = vec2<f32>(dot(sys.extra[0].xyz, q), dot(sys.extra[1].xyz, q)) / w;
            if (!(abs(uv.x) < 1e8 && abs(uv.y) < 1e8)) {
                continue;
            }
            let c = uv - 0.5;
            let f = floor(c);
            let t = c - f;
            let k = vec2<i32>(f);
            let top = mix(at(k), at(k + vec2<i32>(1, 0)), t.x);
            let low = mix(at(k + vec2<i32>(0, 1)), at(k + vec2<i32>(1, 1)), t.x);
            sum = sum + mix(top, low, t.y);
        }
    }
    return sum / f32(n * n);
}
