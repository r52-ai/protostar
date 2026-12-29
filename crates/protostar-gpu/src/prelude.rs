// SPDX-License-Identifier: MIT OR Apache-2.0
//! The prelude the engine puts before every kernel (node style guide, The
//! kernel): `params` from the manifest, a `read_<input>` for each image
//! the kernel reads, the bindings, and the entry point that calls
//! `main_pixel` once per output pixel and applies the shared controls.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use protostar_graph::{Manifest, ParamType, Plain};

use crate::reserved::RESERVED;

/// The most images one kernel reads.
pub const MAX_READS: usize = 16;
/// `sys.extra`: vec4s a kernel's code fills, for what isn't a parameter.
pub const EXTRA: usize = 16;
/// The size of `Sys` in bytes.
pub const SYS_SIZE: usize = 112 + 16 * EXTRA;
/// Ints at the head of each read's tile table.
pub const TABLE_HEADER: usize = 9;

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    F32,
    I32,
    U32,
    Enum(Vec<String>),
    Vec2,
    Vec3,
    Vec4,
}

impl Kind {
    fn wgsl(&self) -> &'static str {
        match self {
            Kind::F32 => "f32",
            Kind::I32 => "i32",
            Kind::U32 | Kind::Enum(_) => "u32",
            Kind::Vec2 => "vec2<f32>",
            Kind::Vec3 => "vec3<f32>",
            Kind::Vec4 => "vec4<f32>",
        }
    }

    /// Alignment and size in a uniform buffer.
    fn layout(&self) -> (usize, usize) {
        match self {
            Kind::Vec4 => (16, 16),
            Kind::Vec3 => (16, 12),
            Kind::Vec2 => (8, 8),
            _ => (4, 4),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Field {
    name: String,
    ident: String,
    kind: Kind,
    offset: usize,
}

/// A manifest's parameters as a WGSL uniform struct: floats as `f32`, ints
/// as `i32`, bools and enums (the option's index) as `u32`, `vec*` and
/// `colour` as `vec*<f32>`. Strings and paths stay on the CPU. A name WGSL
/// reserves gets a trailing `_`: Transform's filter is `params.filter_`.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamsLayout {
    fields: Vec<Field>,
    size: usize,
}

/// `name` as a WGSL identifier.
#[must_use]
pub fn ident(name: &str) -> String {
    if RESERVED.contains(&name) { format!("{name}_") } else { name.to_owned() }
}

impl ParamsLayout {
    #[must_use]
    pub fn new(manifest: &Manifest) -> Self {
        let mut fields: Vec<Field> = manifest
            .params
            .iter()
            .filter_map(|(name, spec)| {
                let kind = match spec.ty {
                    ParamType::Float => Kind::F32,
                    ParamType::Int => Kind::I32,
                    ParamType::Bool => Kind::U32,
                    ParamType::Enum => Kind::Enum(spec.options.clone()),
                    ParamType::Vec2 => Kind::Vec2,
                    ParamType::Vec3 => Kind::Vec3,
                    ParamType::Vec4 | ParamType::Colour => Kind::Vec4,
                    ParamType::String
                    | ParamType::Path
                    | ParamType::Shapes
                    | ParamType::Curve
                    | ParamType::HueCurve
                    | ParamType::Tracks
                    | ParamType::Paint => return None,
                };
                Some(Field { name: name.clone(), ident: ident(name), kind, offset: 0 })
            })
            .collect();
        // Widest first, so nothing needs padding between fields.
        fields.sort_by_key(|f| std::cmp::Reverse(f.kind.layout().0));
        let mut offset: usize = 0;
        for f in &mut fields {
            let (align, size) = f.kind.layout();
            offset = offset.next_multiple_of(align);
            f.offset = offset;
            offset += size;
        }
        if fields.is_empty() {
            fields.push(Field { name: String::new(), ident: "unused".into(), kind: Kind::U32, offset: 0 });
            offset = 4;
        }
        Self { fields, size: offset.next_multiple_of(16) }
    }

    /// `struct Params { … }`.
    #[must_use]
    pub fn wgsl(&self) -> String {
        let mut s = String::from("struct Params {\n");
        for f in &self.fields {
            let _ = writeln!(s, "    {}: {},", f.ident, f.kind.wgsl());
        }
        s.push_str("}\n");
        s
    }

    /// The uniform buffer's bytes for these values.
    #[must_use]
    pub fn pack(&self, params: &BTreeMap<String, Plain>) -> Vec<u8> {
        let mut out = vec![0u8; self.size];
        for f in &self.fields {
            let Some(v) = params.get(&f.name) else { continue };
            let at = &mut out[f.offset..];
            let put = |at: &mut [u8], i: usize, b: [u8; 4]| at[i * 4..i * 4 + 4].copy_from_slice(&b);
            match &f.kind {
                Kind::F32 => put(at, 0, (v.as_f64().unwrap_or(0.0) as f32).to_le_bytes()),
                Kind::I32 => put(at, 0, (v.as_f64().unwrap_or(0.0) as i32).to_le_bytes()),
                Kind::U32 => put(at, 0, u32::from(v.as_bool().unwrap_or(false)).to_le_bytes()),
                Kind::Enum(options) => {
                    let i = v.as_str().and_then(|s| options.iter().position(|o| o == s)).unwrap_or(0);
                    put(at, 0, (i as u32).to_le_bytes());
                }
                Kind::Vec2 | Kind::Vec3 | Kind::Vec4 => {
                    let n = match f.kind {
                        Kind::Vec2 => 2,
                        Kind::Vec3 => 3,
                        _ => 4,
                    };
                    let nums = v.numbers().unwrap_or_default();
                    let vals: Vec<f64> = match nums[..] {
                        [x] => vec![x; n],
                        [r, g, b] if n == 4 => vec![r, g, b, 1.0],
                        _ => nums.clone(),
                    };
                    for i in 0..n {
                        put(at, i, (vals.get(i).copied().unwrap_or(0.0) as f32).to_le_bytes());
                    }
                }
            }
        }
        out
    }
}

/// The prelude for a kernel reading `reads`, writing `format`
/// (`rgba16float` or `rgba32float`).
#[must_use]
pub fn prelude(params: &ParamsLayout, reads: &[&str], format: &str) -> String {
    let mut s = String::new();
    s.push_str("// The prelude, generated from the manifest.\n");
    s.push_str(&params.wgsl());
    s.push_str(
        "struct Sys {
    out_count: u32,
    first_tile: u32,
    has_mask: u32,
    is_shared: u32,
    changes: vec4<u32>,
    mask_slot: u32,
    mask_invert: u32,
    mix: f32,
    pass_index: u32,
    tables: array<vec4<i32>, 4>,
    extra: array<vec4<f32>, 16>,
}
@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<uniform> sys: Sys;
@group(0) @binding(2) var<storage, read> tables: array<i32>;
@group(0) @binding(3) var<storage, read> out_tiles: array<vec2<i32>>;
",
    );
    let _ = writeln!(s, "@group(0) @binding(4) var out_img: texture_storage_2d_array<{format}, write>;");
    for (k, name) in reads.iter().enumerate() {
        let _ = writeln!(s, "@group(0) @binding({}) var img_{name}: texture_2d_array<f32>;", 5 + k);
    }
    // The job's own data (`Job::data`, ADR 0024), after the images.
    let _ = writeln!(s, "@group(0) @binding({}) var<storage, read> job_data: array<vec4<f32>>;", 5 + reads.len());
    s.push_str(
        "
// The array layer holding pixel p of the image whose tile table starts at
// `off`, or -1: outside its data window, or a tile it doesn't hold.
fn tile_layer(off: i32, p: vec2<i32>) -> i32 {
    if (p.x < tables[off + 4] || p.y < tables[off + 5] || p.x >= tables[off + 6] || p.y >= tables[off + 7]) {
        return -1;
    }
    let t = (p >> vec2<u32>(8u)) - vec2<i32>(tables[off], tables[off + 1]);
    if (t.x < 0 || t.y < 0 || t.x >= tables[off + 2] || t.y >= tables[off + 3]) {
        return -1;
    }
    return tables[off + 9 + t.y * tables[off + 2] + t.x];
}
",
    );
    for (k, name) in reads.iter().enumerate() {
        let _ = write!(
            s,
            "
// Pixel p of `{name}`, in format pixels; zero outside its data window.
fn read_{name}(p: vec2<i32>) -> vec4<f32> {{
    let l = tile_layer(sys.tables[{q}][{r}], p);
    if (l < 0) {{
        return vec4<f32>(0.0);
    }}
    return textureLoad(img_{name}, p & vec2<i32>(255), l, 0);
}}
// Whether `{name}` is connected.
fn has_{name}() -> bool {{
    return tables[sys.tables[{q}][{r}] + 8] != 0;
}}
// `{name}`'s data window: x0, y0, x1, y1, the last two past its end.
fn window_{name}() -> vec4<i32> {{
    let off = sys.tables[{q}][{r}];
    return vec4<i32>(tables[off + 4], tables[off + 5], tables[off + 6], tables[off + 7]);
}}
",
            q = k / 4,
            r = k % 4,
        );
    }
    s
}

/// The entry point: one invocation per pixel of each output tile, the
/// shared controls applied when the node has them. Into half floats
/// (`half`) it rounds to nearest, ties to even, itself: Vulkan and D3D let
/// a store, and WGSL's pack2x16float, round towards zero, a whole step of
/// half's precision.
#[must_use]
pub fn entry(shared: bool, half: bool) -> String {
    let mut s = String::from(
        "
// c rounded to the nearest half float, ties to even, as a value a store
// keeps exactly: scaled so half's last digit is the units, rounded,
// scaled back. Past half's largest, infinity.
fn to_half(c: vec4<f32>) -> vec4<f32> {
    let e = max(frexp(c).exp, vec4<i32>(-13)) - 11;
    let r = ldexp(round(ldexp(c, -e)), e);
    let inf = bitcast<vec4<f32>>(vec4<u32>(0x7f800000u)) * sign(c);
    return select(r, inf, abs(c) >= vec4<f32>(65520.0));
}

// The entry point, generated.
@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.z >= sys.out_count) {
        return;
    }
    let z = gid.z + sys.first_tile;
    let p = out_tiles[z] * 256 + vec2<i32>(gid.xy);
    var c = main_pixel(p);
",
    );
    if shared {
        // Only the last pass of a kernel of several applies them.
        s.push_str(
            "    if (sys.is_shared == 1u) {
    let before = read_in(p);
    var m = sys.mix;
    if (sys.has_mask == 1u) {
        let v = clamp(read_shared_mask(p)[sys.mask_slot], 0.0, 1.0);
        m = m * select(v, 1.0 - v, sys.mask_invert == 1u);
    }
    c = select(before, before + (c - before) * m, sys.changes == vec4<u32>(1u));
    }
",
        );
    }
    if half {
        s.push_str("    c = to_half(c);\n");
    }
    s.push_str("    textureStore(out_img, vec2<i32>(gid.xy), i32(z), c);\n}\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_pack_where_wgsl_puts_them() {
        let m = Manifest::parse(
            r#"
[node]
id = "t.k"
version = 1
category = "colour"
label = "K"
[ports.inputs]
in = "image"
[ports.outputs]
out = "image"
[params.amount]
type = "float"
default = 0.5
[params.tint]
type = "colour"
default = [1.0, 0.5, 0.25, 0.75]
[params.filter]
type = "enum"
options = ["a", "b"]
default = "b"
[params.offset]
type = "vec2"
default = [3.0, 4.0]
"#,
        )
        .unwrap();
        let l = ParamsLayout::new(&m);
        let w = l.wgsl();
        assert!(w.contains("tint: vec4<f32>") && w.contains("filter_: u32"), "{w}");
        let defaults: BTreeMap<String, Plain> = m.params.iter().map(|(n, p)| (n.clone(), p.default.clone())).collect();
        let b = l.pack(&defaults);
        let f = |o: usize| f32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        // tint at 0, offset at 16, then the scalars.
        assert_eq!([f(0), f(4), f(8), f(12)], [1.0, 0.5, 0.25, 0.75]);
        assert_eq!([f(16), f(20)], [3.0, 4.0]);
        assert_eq!(b.len() % 16, 0);
    }
}
