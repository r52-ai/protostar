// Cryptomatte's kernel: reference.rs. job_data holds the IDs asked for,
// one float each; sys.extra[0] is (how many, the slot of the colour's alpha
// or -1, 1 for the matte output, how many levels are read). An ID is never
// a denormal, an infinity or not a number, so equal floats are equal bits.

fn wanted(id: f32) -> f32 {
    let n = i32(sys.extra[0].x);
    for (var i = 0; i < n; i = i + 1) {
        if (job_data[i].x == id) {
            return 1.0;
        }
    }
    return 0.0;
}

fn pair_sum(v: vec4<f32>) -> f32 {
    var sum = 0.0;
    if (v.y > 0.0) {
        sum = sum + wanted(v.x) * v.y;
    }
    if (v.w > 0.0) {
        sum = sum + wanted(v.z) * v.w;
    }
    return sum;
}

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    let e = sys.extra[0];
    var m = pair_sum(read_l0(p));
    if (e.w > 1.0) { m = m + pair_sum(read_l1(p)); }
    if (e.w > 2.0) { m = m + pair_sum(read_l2(p)); }
    if (e.w > 3.0) { m = m + pair_sum(read_l3(p)); }
    if (e.w > 4.0) { m = m + pair_sum(read_l4(p)); }
    if (e.w > 5.0) { m = m + pair_sum(read_l5(p)); }
    if (e.w > 6.0) { m = m + pair_sum(read_l6(p)); }
    if (e.w > 7.0) { m = m + pair_sum(read_l7(p)); }
    m = clamp(m, 0.0, 1.0);
    if (e.z == 1.0) {
        return vec4<f32>(m);
    }
    let c = read_in(p);
    var share = m;
    if (e.y >= 0.0) {
        let hot = vec4<f32>(0.0, 1.0, 2.0, 3.0) == vec4<f32>(e.y);
        let a = dot(c, select(vec4<f32>(0.0), vec4<f32>(1.0), hot));
        if (a > m) {
            share = m / a;
        } else if (m > 0.0) {
            share = 1.0;
        }
    }
    return vec4<f32>(c.rgb * share, m);
}
