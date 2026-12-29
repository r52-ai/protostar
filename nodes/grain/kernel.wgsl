// Grain's kernel: reference.rs, after noise.wgsl, the same Perlin noise in f32. The CPU
// works out each channel's settings; the kernel only turns the pixel into
// noise and adds it.
//
// sys.extra: [0] (amount, alpha's slot, 1 when Through alpha is on, 0);
// [1] 1 in each slot that takes grain; then for red, green and blue in
// turn, [2 + 3i] (size, cos, sin, octaves), [3 + 3i] (the origin, 0) and
// [4 + 3i] (intensity, black, minimum, 0). Written without indexing vectors at run time, which
// D3D's FXC compiler handles badly. [11].xy mixes own and shared noise.

fn field(p: vec2<i32>, i: i32) -> f32 {
    let a = sys.extra[2 + 3 * i];
    let o = sys.extra[3 + 3 * i];
    var n = 0.0;
    if (a.x > 0.0) {
        // Divided by the size, then turned about y and about x.
        let px = f32(p.x) / a.x;
        let py = f32(p.y) / a.x;
        let c = a.y;
        let s = a.z;
        let q = vec3<f32>(px * c + o.x, py * c + px * s * s + o.y, px * s * c - py * s + o.z);
        var scale = 1.0;
        for (var k = 0; k < i32(a.w); k += 1) {
            n += noise(q * scale) / scale;
            scale *= 2.0;
        }
        n *= 0.885;
    }
    return n;
}

fn grain(c: f32, n: f32, i: i32, amount: f32) -> f32 {
    let b = sys.extra[4 + 3 * i];
    let value = select(0.0, n, sys.extra[2 + 3 * i].x > 0.0);
    return max(c + amount * value * (c * b.x + b.y), b.z);
}

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    let c = read_in(p);
    let e = sys.extra[0];
    let take = sys.extra[1];
    var a = 1.0;
    if (e.z == 1.0) {
        let hot = vec4<f32>(0.0, 1.0, 2.0, 3.0) == vec4<f32>(e.y);
        a = clamp(dot(read_alpha(p), select(vec4<f32>(0.0), vec4<f32>(1.0), hot)), 0.0, 1.0);
    }
    var n = vec3<f32>(field(p, 0), field(p, 1), field(p, 2));
    let weights = sys.extra[11].xy;
    if (weights.y > 0.0) {
        n = weights.x * n + vec3<f32>(weights.y * (n.x + n.y + n.z));
    }
    let g = vec4<f32>(grain(c.x, n.x, 0, e.x), grain(c.y, n.y, 1, e.x), grain(c.z, n.z, 2, e.x), c.w);
    return select(c, c + (g - c) * a, take == vec4<f32>(1.0));
}
