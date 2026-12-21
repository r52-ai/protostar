// Keyer's kernel: reference.rs. The prelude gives `params`, `read_in`,
// `read_clean_plate` and `has_clean_plate`. sys.extra[0] is (1 to write
// the matte output, 1 for a green screen, 0, 0).

const TINY: f32 = 1e-6;
const LUMA: vec3<f32> = vec3<f32>(0.2125, 0.7154, 0.0721);

// How far `px` leans to the screen's colour.
fn lean(px: vec3<f32>, green: bool) -> f32 {
    let screen = select(px.b, px.g, green);
    let other = select(px.g, px.b, green);
    return screen - params.red_weight * px.r - params.other_weight * other;
}

// reference.rs's clip: black and below to 0, white and above to 1.
fn clip(m: f32, black: f32, white: f32) -> f32 {
    if (white > black) {
        return clamp((m - black) / (white - black), 0.0, 1.0);
    }
    return select(0.0, 1.0, m >= black);
}

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    let e = sys.extra[0];
    let green = e.y == 1.0;
    let fg = read_in(p).rgb;
    var c = params.screen_colour.rgb;
    if (has_clean_plate()) {
        c = read_clean_plate(p).rgb;
    }
    let ds = lean(c, green);
    var a = 1.0;
    if (ds > TINY) {
        a = 1.0 - lean(fg, green) / ds;
    }
    let sub = max(fg - c * (1.0 - min(a, 1.0)), vec3<f32>(0.0));
    let initial = clamp(max(a, dot(sub, LUMA)), 0.0, 1.0);
    let matte = clip(initial, params.clip_black, params.clip_white);
    if (e.x == 1.0) {
        return vec4<f32>(matte);
    }
    var rgb = fg * matte;
    if (params.subtract == 1u) {
        rgb = vec3<f32>(0.0);
        if (initial > 0.0 && matte > 0.0) {
            rgb = sub * (matte / initial);
        }
    }
    return vec4<f32>(rgb, matte);
}
