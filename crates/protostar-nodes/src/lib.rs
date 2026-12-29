// SPDX-License-Identifier: MIT OR Apache-2.0
//! ProtoStar's built-in nodes. Each lives in a folder of `ProtoStar/nodes`
//! (ADR 0013): its manifest, its CPU reference, its lesson and its tests.
//! This crate compiles the references and registers every node with a
//! [`Registry`] and an [`Engine`].

use std::sync::Arc;

use protostar_engine::{Ctx, Engine, ImageInfo, Input, Op, Plane, Result, Tile, TileId};
use protostar_graph::{Manifest, Registry};

#[path = "../../../nodes/blur/reference.rs"]
pub mod blur_node;
#[path = "../../../nodes/clone-paint/reference.rs"]
pub mod clone_paint;
#[path = "../../../nodes/colour-space/reference.rs"]
pub mod colour_space;
#[path = "../../../nodes/constant/reference.rs"]
pub mod constant;
#[path = "../../../nodes/copy-matte/reference.rs"]
pub mod copy_matte;
#[path = "../../../nodes/corner-pin/reference.rs"]
pub mod corner_pin;
#[path = "../../../nodes/crop/reference.rs"]
pub mod crop;
#[path = "../../../nodes/cryptomatte/reference.rs"]
pub mod cryptomatte;
#[path = "../../../nodes/curves/reference.rs"]
pub mod curves;
#[path = "../../../nodes/defocus/reference.rs"]
pub mod defocus;
#[path = "../../../nodes/despill/reference.rs"]
pub mod despill;
#[path = "../../../nodes/dissolve/reference.rs"]
pub mod dissolve;
#[path = "../../../nodes/edge-blur/reference.rs"]
pub mod edge_blur;
#[path = "../../../nodes/erode/reference.rs"]
pub mod erode;
#[path = "../../../nodes/frame-hold/reference.rs"]
pub mod frame_hold;
#[path = "../../../nodes/glow/reference.rs"]
pub mod glow;
#[path = "../../../nodes/grade/reference.rs"]
pub mod grade;
#[path = "../../../nodes/grain/reference.rs"]
pub mod grain;
#[path = "../../../nodes/hue-correct/reference.rs"]
pub mod hue_correct;
#[path = "../../../nodes/invert-alpha/reference.rs"]
pub mod invert_alpha;
#[path = "../../../nodes/keyer/reference.rs"]
pub mod keyer;
#[path = "../../../nodes/lens-distortion/reference.rs"]
pub mod lens_distortion;
#[path = "../../../nodes/light-wrap/reference.rs"]
pub mod light_wrap;
#[path = "../../../nodes/matte-grade/reference.rs"]
pub mod matte_grade;
#[path = "../../../nodes/matte-op/reference.rs"]
pub mod matte_op;
#[path = "../../../nodes/merge/reference.rs"]
pub mod merge;
#[path = "../../../nodes/multiply/reference.rs"]
pub mod multiply;
#[path = "../../../nodes/noise/reference.rs"]
pub mod noise;
#[path = "../../../nodes/planar-tracker/reference.rs"]
pub mod planar;
#[path = "../../../nodes/premult/reference.rs"]
pub mod premult;
pub mod proxy_store;
#[path = "../../../nodes/ramp/reference.rs"]
pub mod ramp;
#[path = "../../../nodes/read/reference.rs"]
pub mod read;
#[path = "../../../nodes/reformat/reference.rs"]
pub mod reformat;
#[path = "../../../nodes/transform/resample.rs"]
pub mod resample;
#[path = "../../../nodes/roto/reference.rs"]
pub mod roto;
#[path = "../../../nodes/saturation/reference.rs"]
pub mod saturation;
#[path = "../../../nodes/shape/reference.rs"]
pub mod shape;
#[path = "../../../nodes/shuffle/reference.rs"]
pub mod shuffle;
#[path = "../../../nodes/st-map/reference.rs"]
pub mod st_map;
#[path = "../../../nodes/text/reference.rs"]
pub mod text;
#[path = "../../../nodes/time-offset/reference.rs"]
pub mod time_offset;
#[path = "../../../nodes/time-warp/reference.rs"]
pub mod time_warp;
#[path = "../../../nodes/tracker-2d/reference.rs"]
pub mod tracker;
#[path = "../../../nodes/transform/reference.rs"]
pub mod transform;
#[path = "../../../nodes/write/reference.rs"]
pub mod write;

pub mod blur;
pub mod cg;
pub mod gpu;
pub mod plate;
pub mod testing;

/// One built-in node: its folder name, manifest and code.
pub struct Builtin {
    pub folder: &'static str,
    pub manifest: &'static str,
    /// Its `lesson.md`, what `guide.get` serves.
    pub lesson: &'static str,
    pub op: fn() -> Arc<dyn Op>,
}

impl std::fmt::Debug for Builtin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Builtin").field("folder", &self.folder).finish_non_exhaustive()
    }
}

/// Every built-in node, by folder name.
pub const BUILTINS: &[Builtin] = &[
    Builtin {
        folder: "blur",
        manifest: include_str!("../../../nodes/blur/node.toml"),
        lesson: include_str!("../../../nodes/blur/lesson.md"),
        op: || Arc::new(blur_node::Blur),
    },
    Builtin {
        folder: "clone-paint",
        manifest: include_str!("../../../nodes/clone-paint/node.toml"),
        lesson: include_str!("../../../nodes/clone-paint/lesson.md"),
        op: || Arc::new(clone_paint::ClonePaint::default()),
    },
    Builtin {
        folder: "colour-space",
        manifest: include_str!("../../../nodes/colour-space/node.toml"),
        lesson: include_str!("../../../nodes/colour-space/lesson.md"),
        op: || Arc::new(colour_space::ColourSpace),
    },
    Builtin {
        folder: "constant",
        manifest: include_str!("../../../nodes/constant/node.toml"),
        lesson: include_str!("../../../nodes/constant/lesson.md"),
        op: || Arc::new(constant::Constant),
    },
    Builtin {
        folder: "copy-matte",
        manifest: include_str!("../../../nodes/copy-matte/node.toml"),
        lesson: include_str!("../../../nodes/copy-matte/lesson.md"),
        op: || Arc::new(copy_matte::CopyMatte),
    },
    Builtin {
        folder: "corner-pin",
        manifest: include_str!("../../../nodes/corner-pin/node.toml"),
        lesson: include_str!("../../../nodes/corner-pin/lesson.md"),
        op: || Arc::new(corner_pin::CornerPin),
    },
    Builtin {
        folder: "crop",
        manifest: include_str!("../../../nodes/crop/node.toml"),
        lesson: include_str!("../../../nodes/crop/lesson.md"),
        op: || Arc::new(crop::Crop),
    },
    Builtin {
        folder: "cryptomatte",
        manifest: include_str!("../../../nodes/cryptomatte/node.toml"),
        lesson: include_str!("../../../nodes/cryptomatte/lesson.md"),
        op: || Arc::new(cryptomatte::Cryptomatte),
    },
    Builtin {
        folder: "curves",
        manifest: include_str!("../../../nodes/curves/node.toml"),
        lesson: include_str!("../../../nodes/curves/lesson.md"),
        op: || Arc::new(curves::Curves),
    },
    Builtin {
        folder: "defocus",
        manifest: include_str!("../../../nodes/defocus/node.toml"),
        lesson: include_str!("../../../nodes/defocus/lesson.md"),
        op: || Arc::new(defocus::Defocus::default()),
    },
    Builtin {
        folder: "despill",
        manifest: include_str!("../../../nodes/despill/node.toml"),
        lesson: include_str!("../../../nodes/despill/lesson.md"),
        op: || Arc::new(despill::Despill),
    },
    Builtin {
        folder: "dissolve",
        manifest: include_str!("../../../nodes/dissolve/node.toml"),
        lesson: include_str!("../../../nodes/dissolve/lesson.md"),
        op: || Arc::new(dissolve::Dissolve),
    },
    Builtin {
        folder: "edge-blur",
        manifest: include_str!("../../../nodes/edge-blur/node.toml"),
        lesson: include_str!("../../../nodes/edge-blur/lesson.md"),
        op: || Arc::new(edge_blur::EdgeBlur),
    },
    Builtin {
        folder: "erode",
        manifest: include_str!("../../../nodes/erode/node.toml"),
        lesson: include_str!("../../../nodes/erode/lesson.md"),
        op: || Arc::new(erode::Erode),
    },
    Builtin {
        folder: "frame-hold",
        manifest: include_str!("../../../nodes/frame-hold/node.toml"),
        lesson: include_str!("../../../nodes/frame-hold/lesson.md"),
        op: || Arc::new(frame_hold::FrameHold),
    },
    Builtin {
        folder: "glow",
        manifest: include_str!("../../../nodes/glow/node.toml"),
        lesson: include_str!("../../../nodes/glow/lesson.md"),
        op: || Arc::new(glow::Glow),
    },
    Builtin {
        folder: "grade",
        manifest: include_str!("../../../nodes/grade/node.toml"),
        lesson: include_str!("../../../nodes/grade/lesson.md"),
        op: || Arc::new(grade::Grade),
    },
    Builtin {
        folder: "grain",
        manifest: include_str!("../../../nodes/grain/node.toml"),
        lesson: include_str!("../../../nodes/grain/lesson.md"),
        op: || Arc::new(grain::Grain),
    },
    Builtin {
        folder: "hue-correct",
        manifest: include_str!("../../../nodes/hue-correct/node.toml"),
        lesson: include_str!("../../../nodes/hue-correct/lesson.md"),
        op: || Arc::new(hue_correct::HueCorrect),
    },
    Builtin {
        folder: "invert-alpha",
        manifest: include_str!("../../../nodes/invert-alpha/node.toml"),
        lesson: include_str!("../../../nodes/invert-alpha/lesson.md"),
        op: || Arc::new(invert_alpha::InvertAlpha),
    },
    Builtin {
        folder: "keyer",
        manifest: include_str!("../../../nodes/keyer/node.toml"),
        lesson: include_str!("../../../nodes/keyer/lesson.md"),
        op: || Arc::new(keyer::Keyer),
    },
    Builtin {
        folder: "lens-distortion",
        manifest: include_str!("../../../nodes/lens-distortion/node.toml"),
        lesson: include_str!("../../../nodes/lens-distortion/lesson.md"),
        op: || Arc::new(lens_distortion::LensDistortion),
    },
    Builtin {
        folder: "light-wrap",
        manifest: include_str!("../../../nodes/light-wrap/node.toml"),
        lesson: include_str!("../../../nodes/light-wrap/lesson.md"),
        op: || Arc::new(light_wrap::LightWrap),
    },
    Builtin {
        folder: "matte-grade",
        manifest: include_str!("../../../nodes/matte-grade/node.toml"),
        lesson: include_str!("../../../nodes/matte-grade/lesson.md"),
        op: || Arc::new(matte_grade::MatteGrade),
    },
    Builtin {
        folder: "matte-op",
        manifest: include_str!("../../../nodes/matte-op/node.toml"),
        lesson: include_str!("../../../nodes/matte-op/lesson.md"),
        op: || Arc::new(matte_op::MatteOp),
    },
    Builtin {
        folder: "merge",
        manifest: include_str!("../../../nodes/merge/node.toml"),
        lesson: include_str!("../../../nodes/merge/lesson.md"),
        op: || Arc::new(merge::Merge),
    },
    Builtin {
        folder: "multiply",
        manifest: include_str!("../../../nodes/multiply/node.toml"),
        lesson: include_str!("../../../nodes/multiply/lesson.md"),
        op: || Arc::new(multiply::Multiply),
    },
    Builtin {
        folder: "noise",
        manifest: include_str!("../../../nodes/noise/node.toml"),
        lesson: include_str!("../../../nodes/noise/lesson.md"),
        op: || Arc::new(noise::Noise),
    },
    Builtin {
        folder: "planar-tracker",
        manifest: include_str!("../../../nodes/planar-tracker/node.toml"),
        lesson: include_str!("../../../nodes/planar-tracker/lesson.md"),
        op: || Arc::new(planar::PlanarTracker),
    },
    Builtin {
        folder: "premult",
        manifest: include_str!("../../../nodes/premult/node.toml"),
        lesson: include_str!("../../../nodes/premult/lesson.md"),
        op: || Arc::new(premult::Premult),
    },
    Builtin {
        folder: "ramp",
        manifest: include_str!("../../../nodes/ramp/node.toml"),
        lesson: include_str!("../../../nodes/ramp/lesson.md"),
        op: || Arc::new(ramp::Ramp),
    },
    Builtin {
        folder: "read",
        manifest: include_str!("../../../nodes/read/node.toml"),
        lesson: include_str!("../../../nodes/read/lesson.md"),
        op: || Arc::new(read::Read::default()),
    },
    Builtin {
        folder: "reformat",
        manifest: include_str!("../../../nodes/reformat/node.toml"),
        lesson: include_str!("../../../nodes/reformat/lesson.md"),
        op: || Arc::new(reformat::Reformat),
    },
    Builtin {
        folder: "roto",
        manifest: include_str!("../../../nodes/roto/node.toml"),
        lesson: include_str!("../../../nodes/roto/lesson.md"),
        op: || Arc::new(roto::Roto),
    },
    Builtin {
        folder: "saturation",
        manifest: include_str!("../../../nodes/saturation/node.toml"),
        lesson: include_str!("../../../nodes/saturation/lesson.md"),
        op: || Arc::new(saturation::Saturation),
    },
    Builtin {
        folder: "shape",
        manifest: include_str!("../../../nodes/shape/node.toml"),
        lesson: include_str!("../../../nodes/shape/lesson.md"),
        op: || Arc::new(shape::Shape),
    },
    Builtin {
        folder: "shuffle",
        manifest: include_str!("../../../nodes/shuffle/node.toml"),
        lesson: include_str!("../../../nodes/shuffle/lesson.md"),
        op: || Arc::new(shuffle::Shuffle),
    },
    Builtin {
        folder: "st-map",
        manifest: include_str!("../../../nodes/st-map/node.toml"),
        lesson: include_str!("../../../nodes/st-map/lesson.md"),
        op: || Arc::new(st_map::STMap),
    },
    Builtin {
        folder: "text",
        manifest: include_str!("../../../nodes/text/node.toml"),
        lesson: include_str!("../../../nodes/text/lesson.md"),
        op: || Arc::new(text::Text),
    },
    Builtin {
        folder: "time-offset",
        manifest: include_str!("../../../nodes/time-offset/node.toml"),
        lesson: include_str!("../../../nodes/time-offset/lesson.md"),
        op: || Arc::new(time_offset::TimeOffset),
    },
    Builtin {
        folder: "time-warp",
        manifest: include_str!("../../../nodes/time-warp/node.toml"),
        lesson: include_str!("../../../nodes/time-warp/lesson.md"),
        op: || Arc::new(time_warp::TimeWarp),
    },
    Builtin {
        folder: "tracker-2d",
        manifest: include_str!("../../../nodes/tracker-2d/node.toml"),
        lesson: include_str!("../../../nodes/tracker-2d/lesson.md"),
        op: || Arc::new(tracker::Tracker2D),
    },
    Builtin {
        folder: "transform",
        manifest: include_str!("../../../nodes/transform/node.toml"),
        lesson: include_str!("../../../nodes/transform/lesson.md"),
        op: || Arc::new(transform::Transform),
    },
    Builtin {
        folder: "write",
        manifest: include_str!("../../../nodes/write/node.toml"),
        lesson: include_str!("../../../nodes/write/lesson.md"),
        op: || Arc::new(write::Write),
    },
];

/// Adds every built-in to `registry` and `engine`.
///
/// # Panics
/// When a built-in's manifest doesn't read, which the tests rule out.
pub fn register(registry: &mut Registry, engine: &mut Engine) {
    for b in BUILTINS {
        let m = registry.register_toml(b.manifest).unwrap_or_else(|e| panic!("nodes/{}: {e}", b.folder));
        engine.register(&m.type_ref().to_string(), (b.op)());
    }
}

/// A registry with the group types and every built-in, and an engine that
/// runs them.
#[must_use]
pub fn standard() -> (Registry, Engine) {
    let mut registry = Registry::new();
    let mut engine = Engine::new();
    register(&mut registry, &mut engine);
    (registry, engine)
}

/// [`standard`]'s registry with the node types in `dirs` and on
/// `PROTOSTAR_NODE_PATH`, each a folder of node folders. A folder holding
/// the built-ins again (`ProtoStar/nodes`) adds nothing.
///
/// # Errors
/// When a folder or a manifest can't be read.
pub fn registry_with(dirs: &[std::path::PathBuf]) -> std::result::Result<Registry, String> {
    let (mut reg, _) = standard();
    let from_env = std::env::var_os("PROTOSTAR_NODE_PATH").map(|v| std::env::split_paths(&v).collect::<Vec<_>>());
    for dir in dirs.iter().chain(from_env.iter().flatten()) {
        let entries = std::fs::read_dir(dir).map_err(|e| format!("can't read {}: {e}", dir.display()))?;
        let mut paths: Vec<_> = entries.flatten().map(|e| e.path().join("node.toml")).filter(|p| p.is_file()).collect();
        paths.sort();
        for path in paths {
            let text = std::fs::read_to_string(&path).map_err(|e| format!("can't read {}: {e}", path.display()))?;
            let m = Manifest::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
            let builtin = m.id.starts_with("protostar.") && reg.get(&m.type_ref()).is_some();
            if !builtin {
                reg.register(m).map_err(|e| format!("{}: {e}", path.display()))?;
            }
        }
    }
    Ok(reg)
}

/// What a node says when its input hasn't the layer it was set to: the
/// layers that are there.
#[must_use]
pub(crate) fn no_layer(info: &ImageInfo, name: &str) -> String {
    let there: Vec<&str> = info.layers.iter().map(|l| l.name.as_str()).collect();
    format!("has no layer {name} in its input, whose layers are {}", there.join(", "))
}

/// The main input's description, which must hold `layer`.
pub(crate) fn with_layer(ctx: &Ctx<'_>, input: Option<&ImageInfo>, layer: &str) -> Result<ImageInfo> {
    let info = input.ok_or_else(|| ctx.error("needs its in input connected"))?;
    if info.layer(layer).is_none() {
        return Err(ctx.error(no_layer(info, layer)));
    }
    Ok(info.clone())
}

/// That `layer` is colour: r, g and b in its first three slots.
pub(crate) fn needs_rgb(ctx: &Ctx<'_>, info: &ImageInfo, layer: &str) -> Result<()> {
    match info.layer(layer) {
        Some(l) if l.channels.len() >= 3 && l.channels[..3] == ["r", "g", "b"] => Ok(()),
        Some(l) => Err(ctx.error(format!("works on colour, and {layer} holds {}", l.channels.join(", ")))),
        None => Err(ctx.error(no_layer(info, layer))),
    }
}

/// Every layer of `info`, straight from the main input.
pub(crate) fn pass_through(ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
    let input = inputs[0].as_ref().ok_or_else(|| ctx.error("needs its in input connected"))?;
    let mut out = Tile::default();
    for l in &info.layers {
        out.layers.insert(l.name.clone(), input.plane(&l.name, tile));
    }
    Ok(out)
}

/// The description of an image made from nothing: `rgba` over the comp's
/// format.
pub(crate) fn generated(ctx: &Ctx<'_>) -> ImageInfo {
    let mut info = ImageInfo::empty(*ctx.format, ctx.working);
    info.data_window = info.format_rect();
    info
}

/// A plane whose pixel `(x, y)` is `at(x, y)`.
pub(crate) fn painted(tile: TileId, at: impl Fn(i32, i32) -> [f32; 4]) -> Plane {
    let mut plane = Plane::zero();
    let r = tile.rect();
    for y in r.y0..r.y1 {
        for x in r.x0..r.x1 {
            plane.px[Plane::index(tile, x, y)] = at(x, y);
        }
    }
    plane
}
