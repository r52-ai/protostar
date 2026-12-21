// LightWrap's kernel: reference.rs, in four passes, each a blur one way.
// Pass 0 blurs the matte (alpha) and the keyed background (rgb) across;
// pass 1 blurs them down and makes L × e; pass 2 blurs that across, the
// spread; pass 3 blurs it down and adds the wrap to `in`. Each blur
// repeats its image's edge pixels past its data window: passes 0 and 2
// clamp both ways, so passes 1 and 3 need only read rows in reach.
//
// sys.extra: [0] (spread reach, edge reach, background reach, matte's
// alpha slot); [1] 1 / each blur's weight sum, as [0]; [2] the window of
// L × e; [3] the wrap's window; [4] (luma r, g, b, 0); [5] the
// background's r, g, b slots; [6] the output's r, g, b slots in rgba.

// Channel s of v, without indexing a vector at run time.
fn slot_of(v: vec4<f32>, s: f32) -> f32 {
    let hot = vec4<f32>(0.0, 1.0, 2.0, 3.0) == vec4<f32>(s);
    return dot(v, select(vec4<f32>(0.0), vec4<f32>(1.0), hot));
}

// The gaussian weight of the pixel i from the centre: crate::blur.
fn weight(i: i32, size: f32, reach: i32, inv_total: f32) -> f32 {
    if (reach == 0) {
        return 1.0;
    }
    let t = f32(abs(i)) / size;
    if (t > 1.5) {
        return 0.0;
    }
    let u = t * 2.3548200450309493;
    return exp(-0.5 * u * u) * inv_total;
}

fn inside(w: vec4<i32>) -> bool {
    return w.z > w.x && w.w > w.y;
}

fn clamp_to(p: vec2<i32>, w: vec4<i32>) -> vec2<i32> {
    return clamp(p, w.xy, w.zw - vec2<i32>(1));
}

// The matte's alpha at p, its edge repeated past its window.
fn matte_rep(p: vec2<i32>) -> f32 {
    let w = window_matte();
    if (!inside(w)) {
        return 0.0;
    }
    return slot_of(read_matte(clamp_to(p, w)), sys.extra[0].w);
}

fn background_rgb(p: vec2<i32>) -> vec3<f32> {
    let c = read_background(p);
    let s = sys.extra[5];
    return vec3<f32>(slot_of(c, s.x), slot_of(c, s.y), slot_of(c, s.z));
}

// The background's bright parts at p, its edge repeated.
fn keyed_rep(p: vec2<i32>) -> vec3<f32> {
    let w = window_background();
    if (!inside(w)) {
        return vec3<f32>(0.0);
    }
    let c = background_rgb(clamp_to(p, w));
    let l = dot(c, sys.extra[4].xyz);
    let k = clamp((l - params.threshold) / max(1.0 - params.threshold, 1e-6), 0.0, 1.0);
    return c * k;
}

fn window_of(e: vec4<f32>) -> vec4<i32> {
    return vec4<i32>(e);
}

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    let r = sys.extra[0];
    let inv = sys.extra[1];
    let rd = i32(r.x);
    let rf = i32(r.y);
    let rb = i32(r.z);
    if (sys.pass_index == 0u) {
        var light = vec3<f32>(0.0);
        var a = 0.0;
        for (var dx = -max(rf, rb); dx <= max(rf, rb); dx = dx + 1) {
            let q = p + vec2<i32>(dx, 0);
            if (abs(dx) <= rf) {
                a = a + weight(dx, params.edge_width, rf, inv.y) * matte_rep(q);
            }
            if (params.bright_only == 1u && abs(dx) <= rb) {
                light = light + weight(dx, params.background_blur, rb, inv.z) * keyed_rep(q);
            }
        }
        return vec4<f32>(light, a);
    }
    if (sys.pass_index == 1u) {
        var light = vec3<f32>(0.0);
        var blurred = 0.0;
        for (var dy = -max(rf, rb); dy <= max(rf, rb); dy = dy + 1) {
            let v = read_pass(p + vec2<i32>(0, dy));
            if (abs(dy) <= rf) {
                blurred = blurred + weight(dy, params.edge_width, rf, inv.y) * v.w;
            }
            if (abs(dy) <= rb) {
                light = light + weight(dy, params.background_blur, rb, inv.z) * v.xyz;
            }
        }
        if (params.bright_only != 1u) {
            light = background_rgb(p);
        }
        let e = slot_of(read_matte(p), r.w) * (1.0 - blurred);
        return vec4<f32>(light * e, 0.0);
    }
    let m = window_of(sys.extra[2]);
    if (sys.pass_index == 2u) {
        if (!inside(m)) {
            return vec4<f32>(0.0);
        }
        var sum = vec4<f32>(0.0);
        for (var dx = -rd; dx <= rd; dx = dx + 1) {
            sum = sum + weight(dx, params.spread, rd, inv.x) * read_pass(clamp_to(p + vec2<i32>(dx, 0), m));
        }
        return sum;
    }
    let c = read_in(p);
    var base = c;
    if (params.wrap_only == 1u) {
        base = vec4<f32>(0.0);
    }
    let wrap_win = window_of(sys.extra[3]);
    if (!inside(m) || any(p < wrap_win.xy) || any(p >= wrap_win.zw)) {
        return base;
    }
    var d = vec4<f32>(0.0);
    for (var dy = -rd; dy <= rd; dy = dy + 1) {
        let q = vec2<i32>(p.x, clamp(p.y + dy, m.y, m.w - 1));
        d = d + weight(dy, params.spread, rd, inv.x) * read_pass(q);
    }
    var w = d.xyz * params.amount;
    let l = dot(w, sys.extra[4].xyz);
    w = vec3<f32>(l) + params.saturation * (w - vec3<f32>(l));
    if (params.glow != 1u) {
        w = w * slot_of(read_matte(p), r.w);
    }
    let o = sys.extra[6];
    let hot = vec4<f32>(0.0, 1.0, 2.0, 3.0);
    let add = w.x * select(vec4<f32>(0.0), vec4<f32>(1.0), hot == vec4<f32>(o.x))
        + w.y * select(vec4<f32>(0.0), vec4<f32>(1.0), hot == vec4<f32>(o.y))
        + w.z * select(vec4<f32>(0.0), vec4<f32>(1.0), hot == vec4<f32>(o.z));
    return base + add;
}
