// Erode's kernel: reference.rs. The prelude gives `read_in`. sys.extra[0]
// is (n, the whole part of |size|; f, its fraction; r, the window's reach;
// 1 to erode, 0 to dilate). Past the input's data window its edge pixels
// repeat.

fn at(p: vec2<i32>) -> vec4<f32> {
    let w = window_in();
    if (w.z <= w.x || w.w <= w.y) {
        return vec4<f32>(0.0);
    }
    return read_in(clamp(p, w.xy, w.zw - vec2<i32>(1)));
}

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    let e = sys.extra[0];
    let n = i32(e.x);
    let f = e.y;
    let r = i32(e.z);
    let erode = e.w == 1.0;
    var out = select(vec4<f32>(-3.4028235e38), vec4<f32>(3.4028235e38), erode);
    for (var dy = -r; dy <= r; dy = dy + 1) {
        let wy = select(f, 1.0, abs(dy) <= n);
        for (var dx = -r; dx <= r; dx = dx + 1) {
            let w = select(f, 1.0, abs(dx) <= n) * wy;
            let v = at(p + vec2<i32>(dx, dy));
            if (erode) {
                out = min(out, vec4<f32>(1.0) - w * (vec4<f32>(1.0) - v));
            } else {
                out = max(out, w * v);
            }
        }
    }
    return out;
}
