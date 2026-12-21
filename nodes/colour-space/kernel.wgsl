// ColourSpace's kernel: OCIO's own WGSL for the conversion, generated from
// the config as `ocio_convert` (bind group 1), applied to each pixel.

fn main_pixel(p: vec2<i32>) -> vec4<f32> {
    return ocio_convert(read_in(p));
}
