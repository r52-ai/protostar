// Merge's kernel: reference.rs. For each output slot sys.extra gives where
// its channel sits in A's layer (extra[0]), B's layer (extra[1]) and B's
// own output layer (extra[2]), −1 for nowhere (and for slots past the
// layer's channels); extra[3] is (A's alpha slot, B's alpha slot, mix,
// whether the mask is connected).

// Channel s of v, 0 for nowhere (s < 0), without indexing a vector at run
// time, which D3D's FXC compiler can't unroll in loops.
fn slot_of(v: vec4<f32>, s: f32) -> f32 {
    let hot = vec4<f32>(0.0, 1.0, 2.0, 3.0) == vec4<f32>(s);
    return dot(v, select(vec4<f32>(0.0), vec4<f32>(1.0), hot));
}

// Each slot of `slots` looked up in v.
fn gather(v: vec4<f32>, slots: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(slot_of(v, slots.x), slot_of(v, slots.y), slot_of(v, slots.z), slot_of(v, slots.w));
}

fn merge(op: u32, a: vec4<f32>, b: vec4<f32>, aa: f32, ba: f32) -> vec4<f32> {
    switch op {
        case 0u: { return a + b * (1.0 - aa); }
        case 1u: { return a * (1.0 - ba) + b; }
        case 2u: { return a + b; }
        case 3u: { return a - b; }
        case 4u: { return b - a; }
        case 5u: { return a * b; }
        case 6u: {
            // Where both are above 1 (highlights), the larger.
            let both = (a > vec4<f32>(1.0)) & (b > vec4<f32>(1.0));
            return select(a + b - a * b, max(a, b), both);
        }
        case 7u: { return max(a, b); }
        case 8u: { return min(a, b); }
        case 9u: { return abs(a - b); }
        case 10u: { return a * ba + b * (1.0 - aa); }
        case 11u: { return a * (1.0 - ba) + b * (1.0 - aa); }
        case 12u: { return a * ba; }
        case 13u: { return a * (1.0 - ba); }
        case 14u: { return b * aa; }
        default: { return b * (1.0 - aa); }
    }
}

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    let e = sys.extra;
    let e3 = e[3];
    let aa = slot_of(read_a_alpha(p), e3.x);
    let ba = slot_of(read_b_alpha(p), e3.y);
    var m = e3.z;
    if (e3.w == 1.0) {
        m = m * clamp(read_mask(p).w, 0.0, 1.0);
    }
    let before = gather(read_before(p), e[2]);
    let v = merge(params.operation, gather(read_a(p), e[0]), gather(read_b(p), e[1]), aa, ba);
    let computed = (e[0] >= vec4<f32>(0.0)) | (e[1] >= vec4<f32>(0.0));
    let blended = select(before + (v - before) * m, v, m == 1.0);
    return select(before, blended, computed);
}
