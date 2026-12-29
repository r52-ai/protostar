// The host bounds the monotone radial branch and passes the input window
// even when the output only needs geometry and never reads the plate.
fn radial(r: f32) -> f32 {
    return 1.0 + r*r*(params.k1+r*r*params.k2);
}

fn inverse_scale(rd: f32, limit: f32) -> f32 {
    if (rd == 0.0) { return 1.0; }
    if (rd > limit*radial(limit)) { return -1.0; }
    var lo = 0.0;
    var hi = limit;
    var r = min(rd,hi);
    for (var j=0; j<24; j++) {
        let err = r * radial(r) - rd;
        if (abs(err) < 0.00000006) { break; }
        if (err < 0.0) { lo = r; } else { hi = r; }
        let slope = 1.0+r*r*(3.0*params.k1+5.0*r*r*params.k2);
        let candidate = r - err/slope;
        r = select(0.5*(lo+hi), candidate, candidate > lo && candidate < hi);
    }
    return r/rd;
}

fn supported(q: vec2<f32>) -> bool {
    let w = sys.extra[2];
    if (params.filter_ == 2u) { return all(q >= w.xy) && all(q < w.zw); }
    let c = q-0.5;
    var pad = vec2<f32>(0.0);
    if (params.filter_ == 1u) {
        pad = select(pad, vec2<f32>(1.0), fract(c) != vec2<f32>(0.0));
    }
    return all(floor(c)>=w.xy+pad) && all(ceil(c)<w.zw-pad);
}

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    let center = sys.extra[0].xy;
    let pos = vec2<f32>(p)+0.5;
    let d = pos-center;
    let r = length(d*sys.extra[0].zw);
    let limit = sys.extra[1].z;
    var scale = 1.0;
    if (params.k1 != 0.0 || params.k2 != 0.0) {
        if (params.direction == 1u) {
            scale = inverse_scale(r,limit);
        } else {
            scale = select(-1.0,radial(r),r<=limit);
        }
    }
    let q = select(center+d*scale, pos, scale==1.0);
    if (params.output == 2u) {
        let m = select(0.0,1.0,scale>0.0 && supported(q));
        return vec4<f32>(m,m,m,1.0);
    }
    if (scale <= 0.0) { return vec4<f32>(0.0); }
    if (params.output == 1u) {
        let uv = q/sys.extra[1].xy;
        return vec4<f32>(uv.x,1.0-uv.y,0.0,1.0);
    }
    return filtered(q);
}
