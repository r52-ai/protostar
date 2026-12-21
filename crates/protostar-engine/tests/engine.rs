// SPDX-License-Identifier: MIT OR Apache-2.0
//! The engine's passes, cache and pass-throughs, with small test node types:
//! a ramp source, gain, an integer shift, a box blur and a frame hold.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use protostar_color::Colour;
use protostar_engine::{Ctx, Engine, ImageInfo, Input, Op, Plane, Rect, Request, Result, Stop, Tile, TileId};
use protostar_graph::{Comp, Id, IdKind, Key, Level, ParamValue, Registry, Source, TimeRange, TypeRef};

const MANIFESTS: [&str; 5] = [
    r#"
[node]
id = "test.ramp"
version = 1
category = "source"
label = "Ramp"
[ports.outputs]
out = "image"
[params.window]
type = "vec4"
default = [0.0, 0.0, 1920.0, 1080.0]
"#,
    r#"
[node]
id = "test.gain"
version = 1
category = "colour"
label = "Gain"
[ports.inputs]
in = "image"
[ports.outputs]
out = "image"
[params.gain]
type = "float"
default = 1.0
[shared]
scope = true
"#,
    r#"
[node]
id = "test.shift"
version = 1
category = "transform"
label = "Shift"
[ports.inputs]
in = "image"
[ports.outputs]
out = "image"
[params.by]
type = "vec2"
default = [0.0, 0.0]
"#,
    r#"
[node]
id = "test.blur"
version = 1
category = "filter"
label = "Blur"
[ports.inputs]
in = "image"
[ports.outputs]
out = "image"
[params.radius]
type = "int"
default = 1
"#,
    r#"
[node]
id = "test.hold"
version = 1
category = "time"
label = "Hold"
[ports.inputs]
in = "image"
[ports.outputs]
out = "image"
[params.frame]
type = "float"
default = 1001.0
"#,
];

/// Every tile it renders is counted, so tests can see the cache work.
struct Ramp(AtomicUsize);

/// r = x, g = y, b = the frame read, a = 1, over `window`.
impl Op for Ramp {
    fn info(&self, ctx: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let w = ctx.numbers("window")?;
        let mut info = ImageInfo::empty(*ctx.format, ctx.working);
        info.data_window = Rect::new(w[0] as i32, w[1] as i32, w[2] as i32, w[3] as i32);
        Ok(info)
    }
    fn key(&self, ctx: &Ctx<'_>, h: &mut dyn std::hash::Hasher) -> Result<()> {
        h.write_u64(ctx.source_frame.to_bits());
        Ok(())
    }
    fn render(&self, ctx: &Ctx<'_>, _: &ImageInfo, tile: TileId, _: &[Option<Input>]) -> Result<Tile> {
        self.0.fetch_add(1, Ordering::Relaxed);
        let mut p = Plane::zero();
        let r = tile.rect();
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                p.px[Plane::index(tile, x, y)] = [x as f32, y as f32, ctx.source_frame as f32, 1.0];
            }
        }
        Ok(one_layer(p))
    }
}

fn one_layer(p: Plane) -> Tile {
    let mut t = Tile::default();
    t.layers.insert("rgba".into(), Arc::new(p));
    t
}

fn same(_: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> ImageInfo {
    inputs[0].cloned().expect("connected")
}

struct Gain;
impl Op for Gain {
    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        Ok(same(ctx, inputs))
    }
    fn render(&self, ctx: &Ctx<'_>, _: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let g = ctx.f32("gain")?;
        let mut p = (*inputs[0].as_ref().unwrap().plane("rgba", tile)).clone();
        for px in &mut p.px {
            px.iter_mut().for_each(|c| *c *= g);
        }
        Ok(one_layer(p))
    }
}

struct Shift;
impl Shift {
    fn by(ctx: &Ctx<'_>) -> Result<(i32, i32)> {
        let b = ctx.numbers("by")?;
        Ok((b[0] as i32, b[1] as i32))
    }
}
impl Op for Shift {
    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let (dx, dy) = Self::by(ctx)?;
        let mut info = same(ctx, inputs);
        info.data_window = info.data_window.offset(dx, dy);
        Ok(info)
    }
    fn request(&self, ctx: &Ctx<'_>, region: Rect, _: usize, _: &ImageInfo) -> Rect {
        let (dx, dy) = Self::by(ctx).unwrap_or_default();
        region.offset(-dx, -dy)
    }
    fn render(&self, ctx: &Ctx<'_>, _: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let (dx, dy) = Self::by(ctx)?;
        let input = inputs[0].as_ref().unwrap();
        let mut p = Plane::zero();
        let r = tile.rect();
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                p.px[Plane::index(tile, x, y)] = input.pixel("rgba", x - dx, y - dy);
            }
        }
        Ok(one_layer(p))
    }
}

struct Blur;
impl Op for Blur {
    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let r = ctx.f64("radius")? as i32;
        let mut info = same(ctx, inputs);
        info.data_window = info.data_window.expand(r, r);
        Ok(info)
    }
    fn request(&self, ctx: &Ctx<'_>, region: Rect, _: usize, _: &ImageInfo) -> Rect {
        let r = ctx.f64("radius").unwrap_or(0.0) as i32;
        region.expand(r, r)
    }
    fn render(&self, ctx: &Ctx<'_>, _: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        let rad = ctx.f64("radius")? as i32;
        let input = inputs[0].as_ref().unwrap();
        let n = ((2 * rad + 1) * (2 * rad + 1)) as f32;
        let mut p = Plane::zero();
        let r = tile.rect();
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                let mut sum = [0.0f32; 4];
                for j in -rad..=rad {
                    for i in -rad..=rad {
                        let v = input.pixel("rgba", x + i, y + j);
                        (0..4).for_each(|c| sum[c] += v[c]);
                    }
                }
                p.px[Plane::index(tile, x, y)] = sum.map(|s| s / n);
            }
        }
        Ok(one_layer(p))
    }
}

struct Hold;
impl Op for Hold {
    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        Ok(same(ctx, inputs))
    }
    fn input_frame(&self, ctx: &Ctx<'_>, _: usize) -> f64 {
        ctx.f64("frame").unwrap_or(ctx.source_frame)
    }
    fn render(&self, _: &Ctx<'_>, _: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        Ok(one_layer((*inputs[0].as_ref().unwrap().plane("rgba", tile)).clone()))
    }
}

struct Bed {
    comp: Comp,
    reg: Registry,
    colour: Colour,
    engine: Engine,
    ramp: Arc<Ramp>,
}

impl Bed {
    fn new() -> Self {
        let mut reg = Registry::new();
        for m in MANIFESTS {
            reg.register_toml(m).unwrap();
        }
        let ramp = Arc::new(Ramp(AtomicUsize::new(0)));
        let mut engine = Engine::new();
        engine.register("test.ramp@1", ramp.clone());
        engine.register("test.gain@1", Arc::new(Gain));
        engine.register("test.shift@1", Arc::new(Shift));
        engine.register("test.blur@1", Arc::new(Blur));
        engine.register("test.hold@1", Arc::new(Hold));
        Self { comp: Comp::with_seed(7), reg, colour: Colour::load("builtin:aces-cg").unwrap(), engine, ramp }
    }

    fn add(&mut self, ty: &str, input: Option<Id>) -> Id {
        self.add_at(Level::Root, ty, input)
    }

    fn add_at(&mut self, level: Level, ty: &str, input: Option<Id>) -> Id {
        let t: TypeRef = ty.parse().unwrap();
        let id = self.comp.add_node(&self.reg, level, &t, None).unwrap();
        if let Some(i) = input {
            self.comp.connect(&self.reg, id, "in", Source::out(i)).unwrap();
        }
        id
    }

    fn set(&mut self, id: Id, param: &str, v: impl Into<protostar_graph::Plain>) {
        self.comp.set_param(&self.reg, id, param, ParamValue::constant(v)).unwrap();
    }

    fn req(&self, node: Id, frame: f64, region: Option<Rect>) -> Request<'_> {
        Request {
            comp: &self.comp,
            registry: &self.reg,
            colour: &self.colour,
            node,
            output: "out",
            frame,
            region,
            layers: None,
            stop: None,
            proxy: protostar_engine::Proxy::Full,
        }
    }

    fn render(&self, node: Id, frame: f64, region: Option<Rect>) -> protostar_engine::Rendered {
        self.engine.render(&self.req(node, frame, region)).unwrap()
    }

    fn px(&self, node: Id, frame: f64, x: i32, y: i32) -> [f32; 4] {
        let r = Rect::new(x, y, x + 1, y + 1);
        self.render(node, frame, Some(r)).pixels("rgba", r)[0]
    }

    fn rendered_by_ramp(&self) -> usize {
        self.ramp.0.load(Ordering::Relaxed)
    }
}

fn list(v: &[f64]) -> protostar_graph::Plain {
    protostar_graph::Plain::floats(v.iter().copied())
}

#[test]
fn tiles_agree_with_the_full_frame() {
    let mut bed = Bed::new();
    let ramp = bed.add("test.ramp@1", None);
    let shift = bed.add("test.shift@1", Some(ramp));
    bed.set(shift, "by", list(&[37.0, -300.0]));
    let blur = bed.add("test.blur@1", Some(shift));
    bed.set(blur, "radius", 3);
    let full_rect = Rect::size(1920, 1080);
    let full = bed.render(blur, 1001.0, None).pixels("rgba", full_rect);
    for region in [Rect::new(250, 250, 262, 262), Rect::new(0, 700, 1920, 790), Rect::new(1500, 0, 1920, 3)] {
        let fresh = bed_like(&bed);
        let part = fresh.render(blur, 1001.0, Some(region)).pixels("rgba", region);
        for (i, p) in part.iter().enumerate() {
            let (x, y) =
                (region.x0 + (i as i32) % region.width() as i32, region.y0 + (i as i32) / region.width() as i32);
            assert_eq!(*p, full[(y * 1920 + x) as usize], "{region:?} at {x},{y}");
        }
    }
}

/// A bed with the same comp and fresh engine state.
fn bed_like(bed: &Bed) -> Bed {
    let mut b = Bed::new();
    b.comp = bed.comp.clone();
    b
}

#[test]
fn pixels_outside_the_format_survive() {
    let mut bed = Bed::new();
    let ramp = bed.add("test.ramp@1", None);
    bed.set(ramp, "window", list(&[-400.0, 0.0, 1920.0, 1080.0]));
    let shift = bed.add("test.shift@1", Some(ramp));
    bed.set(shift, "by", list(&[300.0, 0.0]));
    // Off-frame pixels of the ramp are moved into frame, not lost.
    assert_eq!(bed.px(shift, 1001.0, 0, 5), [-300.0, 5.0, 1001.0, 1.0]);
    // Nothing outside the data window reads as anything but zero.
    let back = bed.add("test.shift@1", Some(shift));
    bed.set(back, "by", list(&[-2000.0, 0.0]));
    assert_eq!(bed.px(back, 1001.0, 219, 5), [1919.0, 5.0, 1001.0, 1.0]);
    assert_eq!(bed.px(back, 1001.0, 220, 5), [0.0; 4]);
    let info = bed.engine.info(&bed.req(shift, 1001.0, None)).unwrap();
    assert_eq!(info.data_window, Rect::new(-100, 0, 2220, 1080));
}

#[test]
fn the_cache_keeps_what_did_not_change() {
    let mut bed = Bed::new();
    let ramp = bed.add("test.ramp@1", None);
    let gain = bed.add("test.gain@1", Some(ramp));
    bed.set(gain, "gain", 2.0);
    let first = bed.render(gain, 1001.0, None);
    assert_eq!(first.stats.tiles_rendered, 80);
    assert_eq!(bed.rendered_by_ramp(), 40);
    let again = bed.render(gain, 1001.0, None);
    assert_eq!((again.stats.tiles_rendered, again.stats.tiles_cached), (0, 40));
    bed.set(gain, "gain", 3.0);
    let changed = bed.render(gain, 1001.0, None);
    assert_eq!(changed.stats.tiles_rendered, 40, "only the gain renders again");
    assert_eq!(bed.rendered_by_ramp(), 40);
    assert_eq!(bed.px(gain, 1001.0, 10, 20), [30.0, 60.0, 3003.0, 1.0]);
    // The ramp's frame is in its key: a new frame renders again.
    bed.render(gain, 1002.0, None);
    assert_eq!(bed.rendered_by_ramp(), 80);
}

#[test]
fn animated_parameters_change_the_key() {
    let mut bed = Bed::new();
    let ramp = bed.add("test.ramp@1", None);
    let gain = bed.add("test.gain@1", Some(ramp));
    let hold = bed.add("test.hold@1", Some(ramp));
    bed.set(hold, "frame", 1001.0);
    let g2 = bed.add("test.gain@1", Some(hold));
    let keys =
        vec![Key::new(bed.comp.new_id(IdKind::Key), 1001.0, 1.0), Key::new(bed.comp.new_id(IdKind::Key), 1011.0, 2.0)];
    bed.comp.set_param(&bed.reg, g2, "gain", ParamValue::Keys(keys)).unwrap();
    assert_eq!(bed.px(g2, 1001.0, 1, 1), [1.0, 1.0, 1001.0, 1.0]);
    let at_1006 = bed.px(g2, 1006.0, 1, 1);
    assert_eq!(at_1006, [1.5, 1.5, 1501.5, 1.0], "the hold reads 1001; the gain is halfway");
    let _ = gain;
}

#[test]
fn shared_controls_mix_mask_and_alpha() {
    let mut bed = Bed::new();
    let ramp = bed.add("test.ramp@1", None);
    let gain = bed.add("test.gain@1", Some(ramp));
    bed.set(gain, "gain", 3.0);
    // Colour only by default: alpha stays as it was.
    assert_eq!(bed.px(gain, 1001.0, 2, 4), [6.0, 12.0, 3003.0, 1.0]);
    bed.set(gain, "channels", "alpha");
    assert_eq!(bed.px(gain, 1001.0, 2, 4), [2.0, 4.0, 1001.0, 3.0], "alpha alone");
    bed.set(gain, "channels", "colour_alpha");
    assert_eq!(bed.px(gain, 1001.0, 2, 4)[3], 3.0);
    bed.set(gain, "mix", 0.5);
    assert_eq!(bed.px(gain, 1001.0, 2, 4), [4.0, 8.0, 2002.0, 2.0]);
    bed.set(gain, "mix", 0.0);
    assert_eq!(bed.px(gain, 1001.0, 2, 4), [2.0, 4.0, 1001.0, 1.0]);
    // A mask from a ramp's red channel, scaled to 0..1 by a gain.
    bed.set(gain, "mix", 1.0);
    let m = bed.add("test.ramp@1", None);
    let scaled = bed.add("test.gain@1", Some(m));
    bed.set(scaled, "gain", 0.25);
    bed.set(scaled, "channels", "colour_alpha");
    bed.comp.connect(&bed.reg, gain, "mask", Source::out(scaled)).unwrap();
    bed.set(gain, "mask_channel", "red");
    // At x = 2 the mask is 0.5.
    assert_eq!(bed.px(gain, 1001.0, 2, 4), [4.0, 8.0, 2002.0, 2.0]);
    bed.set(gain, "mask_invert", true);
    assert_eq!(bed.px(gain, 1001.0, 2, 4), [4.0, 8.0, 2002.0, 2.0]);
    assert_eq!(bed.px(gain, 1001.0, 0, 4), [0.0, 12.0, 3003.0, 3.0], "the inverted mask is 1 at x = 0");
}

#[test]
fn disabled_and_out_of_range_nodes_pass_through() {
    let mut bed = Bed::new();
    let ramp = bed.add("test.ramp@1", None);
    let gain = bed.add("test.gain@1", Some(ramp));
    bed.set(gain, "gain", 2.0);
    bed.comp.set_disabled(gain, true).unwrap();
    assert_eq!(bed.px(gain, 1001.0, 3, 0), [3.0, 0.0, 1001.0, 1.0]);
    bed.comp.set_disabled(gain, false).unwrap();
    bed.comp.set_time(gain, Some(TimeRange { first: 1010, last: 1020, offset: 0 })).unwrap();
    assert_eq!(bed.px(gain, 1001.0, 3, 0)[0], 3.0);
    assert_eq!(bed.px(gain, 1010.0, 3, 0)[0], 6.0);
    // A source's offset changes the frame it reads; outside its range it is empty.
    bed.comp.set_time(ramp, Some(TimeRange { first: 1001, last: 1100, offset: 5 })).unwrap();
    assert_eq!(bed.px(ramp, 1010.0, 0, 0)[2], 1005.0);
    assert_eq!(bed.px(ramp, 1200.0, 0, 0), [0.0; 4]);
}

#[test]
fn groups_resolve_through_their_inputs_and_output() {
    let mut bed = Bed::new();
    let ramp = bed.add("test.ramp@1", None);
    let group: TypeRef = "protostar.group@1".parse().unwrap();
    let g = bed.comp.add_node(&bed.reg, Level::Root, &group, None).unwrap();
    let input: TypeRef = "protostar.input@1".parse().unwrap();
    let output: TypeRef = "protostar.output@1".parse().unwrap();
    let inside = Level::In(g);
    let i = bed.comp.add_node(&bed.reg, inside, &input, Some("plate")).unwrap();
    let gain = bed.add_at(inside, "test.gain@1", Some(i));
    bed.set(gain, "gain", 10.0);
    let o = bed.comp.add_node(&bed.reg, inside, &output, None).unwrap();
    bed.comp.connect(&bed.reg, o, "in", Source::out(gain)).unwrap();
    bed.comp.connect(&bed.reg, g, "plate", Source::out(ramp)).unwrap();
    assert_eq!(bed.px(g, 1001.0, 1, 2), [10.0, 20.0, 10010.0, 1.0]);
    let r = bed.render(g, 1001.0, None);
    assert_eq!(r.stats.nodes, 2, "only the ramp and the gain do work");
}

#[test]
fn errors_name_the_node() {
    let mut bed = Bed::new();
    let gain = bed.add("test.gain@1", None);
    let err = bed.engine.render(&bed.req(gain, 1001.0, None)).unwrap_err();
    assert_eq!(err.to_string(), "Gain1 needs its in input connected");
    let ramp = bed.add("test.ramp@1", None);
    bed.comp.connect(&bed.reg, gain, "in", Source::out(ramp)).unwrap();
    bed.comp.set_param(&bed.reg, gain, "gain", ParamValue::Expr("Ramp1.window.x * 2".into())).unwrap();
    assert_eq!(bed.px(gain, 1001.0, 1, 2), [0.0, 0.0, 0.0, 1.0], "a gain of 0 by an expression");
    bed.comp.set_param(&bed.reg, gain, "gain", ParamValue::Expr("Ramp2.window.x * 2".into())).unwrap();
    let err = bed.engine.render(&bed.req(gain, 1001.0, None)).unwrap_err();
    assert!(err.to_string().starts_with("Gain1 gain: there is no node called Ramp2"), "{err}");
    let mut bare = Engine::new();
    bare.set_threads(1);
    let err = bare.render(&bed.req(ramp, 1001.0, None)).unwrap_err();
    assert_eq!(err.to_string(), "Ramp1 is a test.ramp@1, which has no code in this build");
}

/// What an expression reads is in the cache key: changing it, or the frame,
/// renders again, and nothing else does.
#[test]
fn an_expression_renders_and_keys_the_cache() {
    let mut bed = Bed::new();
    let ramp = bed.add("test.ramp@1", None);
    let other = bed.add("test.gain@1", Some(ramp));
    let gain = bed.add("test.gain@1", Some(ramp));
    bed.set(other, "gain", 3.0);
    bed.comp.set_param(&bed.reg, gain, "gain", ParamValue::Expr("Gain1.gain + frame - 1001".into())).unwrap();
    assert_eq!(bed.px(gain, 1001.0, 2, 1)[..2], [6.0, 3.0]);
    assert_eq!(bed.px(gain, 1002.0, 2, 1)[..2], [8.0, 4.0]);
    bed.render(gain, 1001.0, None);
    assert_eq!(bed.render(gain, 1001.0, None).stats.tiles_rendered, 0);
    bed.set(other, "gain", 5.0);
    assert!(bed.render(gain, 1001.0, None).stats.tiles_rendered > 0);
    assert_eq!(bed.px(gain, 1001.0, 2, 1)[..2], [10.0, 5.0]);
}

#[test]
fn a_small_cache_still_renders() {
    let mut bed = Bed::new();
    bed.engine = Engine::with_cache(3 * 256 * 256 * 16);
    bed.engine.register("test.ramp@1", bed.ramp.clone());
    bed.engine.register("test.blur@1", Arc::new(Blur));
    let ramp = bed.add("test.ramp@1", None);
    let blur = bed.add("test.blur@1", Some(ramp));
    let a = bed.render(blur, 1001.0, None).pixels("rgba", Rect::size(1920, 1080));
    let b = bed.render(blur, 1001.0, None).pixels("rgba", Rect::size(1920, 1080));
    assert_eq!(a, b);
    assert!(bed.engine.cache_stats().tiles <= 3);
}

/// A gain that asks the render it is in to stop as it renders a tile.
struct Trip(Stop);
impl Op for Trip {
    fn info(&self, ctx: &Ctx<'_>, inputs: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        Gain.info(ctx, inputs)
    }
    fn render(&self, ctx: &Ctx<'_>, info: &ImageInfo, tile: TileId, inputs: &[Option<Input>]) -> Result<Tile> {
        self.0.stop();
        Gain.render(ctx, info, tile, inputs)
    }
}

#[test]
fn a_stopped_render_keeps_the_steps_it_finished() {
    let mut bed = Bed::new();
    bed.engine.set_threads(1);
    let ramp = bed.add("test.ramp@1", None);
    let gain = bed.add("test.gain@1", Some(ramp));
    bed.set(gain, "gain", 2.0);

    // Stopped before it began: nothing renders.
    let stop = Stop::new();
    stop.stop();
    let err = bed.engine.render(&Request { stop: Some(&stop), ..bed.req(gain, 1001.0, None) }).unwrap_err();
    assert!(err.stopped, "{err}");
    assert_eq!(bed.rendered_by_ramp(), 0);

    // Stopped in the gain's first tile: the ramp finished, the gain didn't.
    let stop = Stop::new();
    bed.engine.register("test.gain@1", Arc::new(Trip(stop.clone())));
    let err = bed.engine.render(&Request { stop: Some(&stop), ..bed.req(gain, 1001.0, None) }).unwrap_err();
    assert!(err.stopped, "{err}");
    assert_eq!(bed.rendered_by_ramp(), 40);

    // The next render takes the ramp from the cache and renders the gain.
    bed.engine.register("test.gain@1", Arc::new(Gain));
    let again = bed.render(gain, 1001.0, None);
    assert_eq!((again.stats.tiles_rendered, again.stats.tiles_cached), (40, 40));
    assert_eq!(bed.rendered_by_ramp(), 40);
    assert_eq!(bed.px(gain, 1001.0, 10, 20), [20.0, 40.0, 2002.0, 1.0]);
    // A stop never set changes nothing.
    let unset = Stop::new();
    assert!(bed.engine.render(&Request { stop: Some(&unset), ..bed.req(gain, 1001.0, None) }).is_ok());
}
