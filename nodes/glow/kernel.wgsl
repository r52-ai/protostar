// Glow's kernel: reference.rs, in three passes. Pass 0 blurs what glows
// across by the small blur, pass 1 by the wide one, and pass 2 blurs both
// down, mixes them and adds the light. Passes 0 and 1 repeat the emitter's
// edge pixels both ways, so pass 2 need only read the rows in reach.
//
// job_data holds the weights from the centre out, each channel's in its
// slot. sys.extra: [0] the reaches (small across, wide across, small down,
// wide down); [1] where each starts in job_data; [2] the window with light;
// [3] the threshold's weights, and 1 to use them; [4] (threshold, knee,
// falloff, gain); [5] (tint, tint amount); [6] (view, screen, 0, 0).

// What glows at p, the emitter's edge repeated past its window.
fn glows(p: vec2<i32>) -> vec4<f32> {
    let w = window_emitter();
    if (w.z <= w.x || w.w <= w.y) {
        return vec4<f32>(0.0);
    }
    let e = read_emitter(clamp(p, w.xy, w.zw - vec2<i32>(1)));
    let key = sys.extra[3];
    var level = max(max(e.r, e.g), e.b);
    if (key.w == 1.0) {
        level = dot(e.rgb, key.xyz);
    }
    level = max(level, 0.0);
    let threshold = sys.extra[4].x;
    var k = 1.0;
    if (threshold > 0.0) {
        let half = min(max(sys.extra[4].y, 0.0), threshold);
        let ramp = clamp(level - threshold + half, 0.0, 2.0 * half);
        k = max(max(level - threshold, 0.0), ramp * ramp / max(4.0 * half, 1e-8)) / max(level, 1e-8);
    }
    return vec4<f32>(max(e.rgb, vec3<f32>(0.0)) * k, 0.0);
}

fn across(p: vec2<i32>, reach: i32, start: i32) -> vec4<f32> {
    var sum = vec4<f32>(0.0);
    for (var d = -reach; d <= reach; d = d + 1) {
        sum = sum + job_data[start + abs(d)] * glows(p + vec2<i32>(d, 0));
    }
    return sum;
}

fn inside(p: vec2<i32>, w: vec4<i32>) -> bool {
    return p.x >= w.x && p.y >= w.y && p.x < w.z && p.y < w.w;
}

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    let reach = vec4<i32>(sys.extra[0]);
    let start = vec4<i32>(sys.extra[1]);
    if (sys.pass_index == 0u) {
        return across(p, reach.x, start.x);
    }
    if (sys.pass_index == 1u) {
        return across(p, reach.y, start.y);
    }
    let before = read_in(p);
    let view = sys.extra[6].x;
    if (view == 2.0) {
        return vec4<f32>(select(vec3<f32>(0.0), glows(p).rgb, inside(p, window_emitter())), before.a);
    }
    var light = vec3<f32>(0.0);
    if (inside(p, vec4<i32>(sys.extra[2]))) {
        var small = vec3<f32>(0.0);
        for (var d = -reach.z; d <= reach.z; d = d + 1) {
            small = small + job_data[start.z + abs(d)].rgb * read_pass_before(p + vec2<i32>(0, d)).rgb;
        }
        var wide = vec3<f32>(0.0);
        for (var d = -reach.w; d <= reach.w; d = d + 1) {
            wide = wide + job_data[start.w + abs(d)].rgb * read_pass(p + vec2<i32>(0, d)).rgb;
        }
        let falloff = sys.extra[4].z;
        let b = (1.0 - falloff) * small + falloff * wide;
        let peak = max(max(b.r, b.g), b.b);
        let tint = sys.extra[5];
        light = sys.extra[4].w * (b * (1.0 - tint.w) + peak * tint.rgb * tint.w);
    }
    if (view == 1.0) {
        return vec4<f32>(light, before.a);
    }
    if (sys.extra[6].y == 1.0) {
        let one = vec3<f32>(1.0);
        let both = (light > one) & (before.rgb > one);
        return vec4<f32>(select(light + before.rgb - light * before.rgb, max(light, before.rgb), both), before.a);
    }
    return vec4<f32>(before.rgb + light, before.a);
}
