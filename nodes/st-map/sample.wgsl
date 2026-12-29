// Coordinates are in pixel units with half-integer centres.
fn weights(t: f32) -> vec4<f32> {
    let s = 1.0-t;
    return vec4<f32>(-0.5*t*s*s, 1.0+t*t*(1.5*t-2.5),
                     1.0+s*s*(1.5*s-2.5), -0.5*s*t*t);
}

fn filtered(q: vec2<f32>) -> vec4<f32> {
    if (!all(abs(q) < vec2<f32>(1e8))) { return vec4<f32>(0.0); }
    if (params.filter_ == 2u) { return read_in(vec2<i32>(floor(q))); }
    let c = q - 0.5;
    let i = vec2<i32>(floor(c));
    let t = fract(c);
    if (all(t == vec2<f32>(0.0))) { return read_in(i); }
    if (params.filter_ == 0u) {
        let top = mix(read_in(i), read_in(i + vec2<i32>(1,0)), t.x);
        let low = mix(read_in(i + vec2<i32>(0,1)), read_in(i + vec2<i32>(1,1)), t.x);
        return mix(top, low, t.y);
    }
    let wx = weights(t.x);
    let wy = weights(t.y);
    var sum = vec4<f32>(0.0);
    for (var y=0; y<4; y++) {
        for (var x=0; x<4; x++) {
            sum += read_in(i + vec2<i32>(x-1,y-1)) * wx[x] * wy[y];
        }
    }
    return sum;
}
