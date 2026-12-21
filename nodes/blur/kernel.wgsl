// Blur's kernel: reference.rs, in two passes. Pass 0 blurs `in` across,
// its edge pixels repeated past its data window; pass 1 blurs that down.
// job_data holds the weights from the centre out, across and then down;
// sys.extra[0] is (reach across, reach down, where the down ones start).

fn at(p: vec2<i32>) -> vec4<f32> {
    let w = window_in();
    if (w.z <= w.x || w.w <= w.y) {
        return vec4<f32>(0.0);
    }
    return read_in(clamp(p, w.xy, w.zw - vec2<i32>(1)));
}

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    let e = sys.extra[0];
    var sum = vec4<f32>(0.0);
    if (sys.pass_index == 0u) {
        let r = i32(e.x);
        for (var d = -r; d <= r; d = d + 1) {
            sum = sum + job_data[abs(d)].x * at(p + vec2<i32>(d, 0));
        }
        return sum;
    }
    let r = i32(e.y);
    let start = i32(e.z);
    for (var d = -r; d <= r; d = d + 1) {
        sum = sum + job_data[start + abs(d)].x * read_pass(p + vec2<i32>(0, d));
    }
    return sum;
}
