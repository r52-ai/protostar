// SPDX-License-Identifier: MIT OR Apache-2.0
//! The test bench every node's tests use: the built-in test images of the
//! node style guide (`ramp`, `constant`, `checker`, `point`), a comp to wire
//! a node into, and the runner for a node folder's `tests/cases.toml`.

use std::sync::Arc;

use protostar_color::Colour;
use protostar_engine::{
    Ctx, Engine, ImageInfo, Input, LayerInfo, Op, Precision, Rect, Rendered, Request, Result, Tile, TileId,
};
use protostar_graph::comp::Format;
use protostar_graph::{Comp, Id, Level, ParamValue, Plain, PortType, Registry, Source, TypeRef};

const PATTERN: &str = r#"
[node]
id = "test.pattern"
version = 1
category = "generate"
label = "Pattern"
[ports.outputs]
out = "image"
[params.spec]
type = "string"
default = "ramp:64x64"
[params.window]
type = "vec4"
default = [0.0, 0.0, 0.0, 0.0]
"#;

/// The same test images, as a matte, for nodes whose main input is one.
const MATTE_PATTERN: &str = r#"
[node]
id = "test.matte-pattern"
version = 1
category = "generate"
label = "Matte pattern"
[ports.outputs]
out = "matte"
[params.spec]
type = "string"
default = "ramp:64x64"
[params.window]
type = "vec4"
default = [0.0, 0.0, 0.0, 0.0]
"#;

/// A test image from its spec: `ramp:WxH` (r = x, g = y across 0..1, b =
/// 1 − r, a = 1, at pixel centres), `constant:WxH:r,g,b,a`, `checker:WxH`
/// (8-pixel squares of 0.1 and 0.9, alpha 1), `point:WxH:x,y` (one pixel
/// of 1 on black) or `crypto:WxH` (a render with a Cryptomatte: nothing in
/// the top quarter, below it "left" and "right" sharing the middle column,
/// 0.25 and 0.75).
#[derive(Clone, Debug, PartialEq)]
pub struct Pattern {
    pub kind: String,
    pub width: u32,
    pub height: u32,
    pub args: Vec<f32>,
}

impl Pattern {
    pub fn parse(spec: &str) -> std::result::Result<Self, String> {
        let mut bits = spec.split(':');
        let kind = bits.next().unwrap_or_default().to_owned();
        let size = bits.next().ok_or_else(|| format!("{spec}: no size"))?;
        let (w, h) = size.split_once('x').ok_or_else(|| format!("{spec}: size isn't WxH"))?;
        let num = |s: &str| s.trim().parse::<u32>().map_err(|e| format!("{spec}: {e}"));
        let args = match bits.next() {
            Some(a) => a
                .split(',')
                .map(|v| v.trim().parse::<f32>().map_err(|e| format!("{spec}: {e}")))
                .collect::<std::result::Result<_, _>>()?,
            None => Vec::new(),
        };
        if !matches!(kind.as_str(), "ramp" | "constant" | "checker" | "point" | "crypto") {
            return Err(format!("{spec}: {kind} isn't a test image"));
        }
        Ok(Self { kind, width: num(w)?, height: num(h)?, args })
    }

    #[must_use]
    pub fn pixel(&self, x: i32, y: i32) -> [f32; 4] {
        let (w, h) = (self.width as f32, self.height as f32);
        match self.kind.as_str() {
            "ramp" => {
                let r = (x as f32 + 0.5) / w;
                [r, (y as f32 + 0.5) / h, 1.0 - r, 1.0]
            }
            "constant" => std::array::from_fn(|i| self.args.get(i).copied().unwrap_or(if i == 3 { 1.0 } else { 0.0 })),
            "checker" => {
                let v = if ((x / 8) + (y / 8)) % 2 == 0 { 0.1 } else { 0.9 };
                [v, v, v, 1.0]
            }
            "crypto" if y < self.height as i32 / 4 => [0.0; 4],
            "crypto" => [0.5, 0.4, 0.3, 1.0],
            _ => {
                let hit = self.args.len() >= 2 && x == self.args[0] as i32 && y == self.args[1] as i32;
                if hit { [1.0; 4] } else { [0.0; 4] }
            }
        }
    }

    /// The pairs of a `crypto` image's one level.
    #[must_use]
    pub fn pairs(&self, x: i32, y: i32) -> [f32; 4] {
        let [left, right] = ["left", "right"].map(|n| f32::from_bits(crate::cryptomatte::id_of(n)));
        let middle = self.width as i32 / 2;
        match x.cmp(&middle) {
            _ if y < self.height as i32 / 4 => [0.0; 4],
            std::cmp::Ordering::Less => [left, 1.0, 0.0, 0.0],
            std::cmp::Ordering::Equal => [right, 0.75, left, 0.25],
            std::cmp::Ordering::Greater => [right, 1.0, 0.0, 0.0],
        }
    }

    #[must_use]
    pub fn rect(&self) -> Rect {
        Rect::size(self.width, self.height)
    }
}

/// The pattern's data window: `window` (x0, y0, x1, y1), which may reach
/// past its format, or the whole format when `window` is all zeros.
fn window(ctx: &Ctx<'_>, format: Rect) -> Result<Rect> {
    let w = ctx.numbers("window")?;
    if w.iter().all(|v| *v == 0.0) {
        return Ok(format);
    }
    Ok(Rect::new(w[0] as i32, w[1] as i32, w[2] as i32, w[3] as i32))
}

struct PatternOp;

impl Op for PatternOp {
    fn info(&self, ctx: &Ctx<'_>, _: &[Option<&ImageInfo>]) -> Result<ImageInfo> {
        let p = Pattern::parse(ctx.str("spec")?).map_err(|e| ctx.error(e))?;
        let format = Format { width: p.width, height: p.height, aspect: 1.0 };
        let mut info = ImageInfo::empty(format, ctx.working);
        info.data_window = window(ctx, p.rect())?;
        if p.kind == "crypto" {
            info.layers.push(LayerInfo {
                name: "CryptoObject00".into(),
                channels: ["r", "g", "b", "a"].map(String::from).to_vec(),
                precision: Precision::Float,
            });
            let [l, r] = ["left", "right"].map(crate::cryptomatte::id_of);
            let manifest = format!(r#"{{"left":"{l:08x}","right":"{r:08x}"}}"#);
            info.attributes = Arc::new(
                [("name", "CryptoObject".to_owned()), ("manifest", manifest)]
                    .map(|(k, v)| (format!("cryptomatte/0123456/{k}"), v))
                    .into(),
            );
        }
        Ok(info)
    }

    fn render(&self, ctx: &Ctx<'_>, _: &ImageInfo, tile: TileId, _: &[Option<Input>]) -> Result<Tile> {
        let p = Pattern::parse(ctx.str("spec")?).map_err(|e| ctx.error(e))?;
        let mut t = Tile::default();
        t.layers.insert("rgba".into(), Arc::new(crate::painted(tile, |x, y| p.pixel(x, y))));
        if p.kind == "crypto" {
            t.layers.insert("CryptoObject00".into(), Arc::new(crate::painted(tile, |x, y| p.pairs(x, y))));
        }
        Ok(t)
    }
}

/// A comp, the built-in nodes and the test pattern, ready to wire.
pub struct Bench {
    pub comp: Comp,
    pub registry: Registry,
    pub engine: Engine,
    pub colour: Colour,
}

impl std::fmt::Debug for Bench {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bench").finish_non_exhaustive()
    }
}

impl Default for Bench {
    fn default() -> Self {
        Self::new()
    }
}

impl Bench {
    /// # Panics
    /// When the built-in ACES config doesn't load.
    #[must_use]
    pub fn new() -> Self {
        let (mut registry, mut engine) = crate::standard();
        let m = registry.register_toml(PATTERN).expect("the pattern manifest reads");
        engine.register(&m.type_ref().to_string(), Arc::new(PatternOp));
        let m = registry.register_toml(MATTE_PATTERN).expect("the matte pattern manifest reads");
        engine.register(&m.type_ref().to_string(), Arc::new(PatternOp));
        Self {
            comp: Comp::with_seed(52),
            registry,
            engine,
            colour: Colour::load("builtin:aces-cg").expect("built-in config"),
        }
    }

    /// A test image node.
    ///
    /// # Panics
    /// On a bad spec.
    pub fn pattern(&mut self, spec: &str) -> Id {
        self.pattern_of("test.pattern@1", spec)
    }

    /// A test matte node.
    ///
    /// # Panics
    /// On a bad spec.
    pub fn matte_pattern(&mut self, spec: &str) -> Id {
        self.pattern_of("test.matte-pattern@1", spec)
    }

    /// A test matte node whose data window is only `window` of its format.
    ///
    /// # Panics
    /// On a bad spec.
    pub fn matte_pattern_in(&mut self, spec: &str, window: Rect) -> Id {
        let id = self.matte_pattern(spec);
        let w = [window.x0, window.y0, window.x1, window.y1].map(f64::from);
        self.set(id, "window", Plain::floats(w.to_vec())).expect("window");
        id
    }

    /// A test image or matte, whichever input `port` of node type `ty`
    /// takes; `port` `None` is the main input.
    ///
    /// # Panics
    /// On a bad spec or type.
    pub fn source(&mut self, ty: &str, port: Option<&str>, spec: &str) -> Id {
        let t: TypeRef = ty.parse().unwrap_or_else(|e| panic!("{ty}: {e:?}"));
        let port = port.map(String::from).or_else(|| main_input(&self.registry, &t));
        let matte = port.and_then(|p| self.registry.get(&t)?.inputs.iter().find(|(n, _)| *n == p).map(|(_, s)| s.ty))
            == Some(PortType::Matte);
        if matte { self.matte_pattern(spec) } else { self.pattern(spec) }
    }

    /// Wires every input of `node` (of type `ty`) that must be connected,
    /// besides its main input, to a test image or matte of `spec`, so a node
    /// with several required inputs renders.
    ///
    /// # Panics
    /// On a bad spec or type.
    pub fn feed_required(&mut self, node: Id, ty: &str, spec: &str) {
        let t: TypeRef = ty.parse().unwrap_or_else(|e| panic!("{ty}: {e:?}"));
        let main = main_input(&self.registry, &t);
        let ports: Vec<String> = self
            .registry
            .get(&t)
            .map(|m| m.inputs.iter().filter(|(n, s)| !s.optional && Some(n) != main.as_ref()).map(|(n, _)| n.clone()))
            .into_iter()
            .flatten()
            .collect();
        for port in ports {
            let src = self.source(ty, Some(&port), spec);
            self.connect(node, &port, src);
        }
    }

    fn pattern_of(&mut self, ty: &str, spec: &str) -> Id {
        Pattern::parse(spec).unwrap_or_else(|e| panic!("{e}"));
        let id = self.add(ty, None);
        self.set(id, "spec", Plain::from(spec)).expect("spec");
        id
    }

    /// A node of type `ty`, its main input wired to `input`.
    ///
    /// # Panics
    /// When the type is unknown or the input won't connect.
    pub fn add(&mut self, ty: &str, input: Option<Id>) -> Id {
        let t: TypeRef = ty.parse().unwrap_or_else(|e| panic!("{ty}: {e:?}"));
        let id = self.comp.add_node(&self.registry, Level::Root, &t, None).unwrap_or_else(|e| panic!("{ty}: {e:?}"));
        if let Some(i) = input {
            let port = main_input(&self.registry, &t).unwrap_or_else(|| panic!("{ty} has no image or matte input"));
            self.connect(id, &port, i);
        }
        id
    }

    /// Wires `from`'s output to input `port` of `node`.
    ///
    /// # Panics
    /// When the input won't connect.
    pub fn connect(&mut self, node: Id, port: &str, from: Id) {
        self.comp.connect(&self.registry, node, port, Source::out(from)).unwrap_or_else(|e| panic!("{port}: {e:?}"));
    }

    pub fn set(&mut self, id: Id, param: &str, value: Plain) -> std::result::Result<(), String> {
        self.comp.set_param(&self.registry, id, param, ParamValue::Const(value)).map_err(|e| format!("{param}: {e:?}"))
    }

    #[must_use]
    pub fn request(&self, node: Id, frame: f64, region: Option<Rect>) -> Request<'_> {
        self.request_output(node, "out", frame, region)
    }

    /// As [`Bench::request`], for one of the node's other outputs.
    #[must_use]
    pub fn request_output<'a>(&'a self, node: Id, output: &'a str, frame: f64, region: Option<Rect>) -> Request<'a> {
        Request {
            comp: &self.comp,
            registry: &self.registry,
            colour: &self.colour,
            node,
            output,
            frame,
            region,
            layers: None,
            stop: None,
            proxy: protostar_engine::Proxy::Full,
        }
    }

    pub fn render(&self, node: Id, region: Option<Rect>) -> Result<Rendered> {
        self.engine.render(&self.request(node, 1001.0, region))
    }
}

/// The test image of `size`, such as `64x64`, that node folder `folder`
/// takes: a ramp, or a render with a Cryptomatte where it needs one.
#[must_use]
pub fn source_for(folder: &str, size: &str) -> String {
    let kind = if folder == "cryptomatte" { "crypto" } else { "ramp" };
    format!("{kind}:{size}")
}

/// A TOML value as a parameter value.
#[must_use]
pub fn plain(v: &toml::Value) -> Plain {
    match v {
        toml::Value::Integer(i) => Plain::Int(*i),
        toml::Value::Float(f) => Plain::Float(*f),
        toml::Value::Boolean(b) => Plain::Bool(*b),
        toml::Value::String(s) => Plain::Str(s.clone()),
        toml::Value::Array(items) => Plain::List(items.iter().map(plain).collect()),
        toml::Value::Table(t) => Plain::Map(t.iter().map(|(k, v)| (k.clone(), plain(v))).collect()),
        other => Plain::Str(other.to_string()),
    }
}

/// Runs `tests/cases.toml` of node folder `folder` against node type `ty`;
/// returns one line per failure.
///
/// # Panics
/// When the file doesn't read; a node without one has nothing to run.
#[must_use]
pub fn run_cases(folder: &str, ty: &str) -> Vec<String> {
    let mut fails = Vec::new();
    for case in case_table(folder) {
        let name = case.get("name").and_then(toml::Value::as_str).unwrap_or("?").to_owned();
        if let Err(e) = run_case(&case, ty) {
            fails.push(format!("{folder} {name}: {e}"));
        }
    }
    fails
}

/// The node's main input: its first image or matte input that isn't the
/// mask.
#[must_use]
pub fn main_input(registry: &Registry, ty: &TypeRef) -> Option<String> {
    let m = registry.get(ty)?;
    m.inputs
        .iter()
        .find(|(name, spec)| name != "mask" && matches!(spec.ty, PortType::Image | PortType::Matte))
        .map(|(name, _)| name.clone())
}

/// One case of a `tests/cases.toml`, wired up and ready to render.
#[derive(Debug)]
pub struct Case {
    pub name: String,
    pub bench: Bench,
    /// The main input's test image.
    pub source: Id,
    pub node: Id,
    /// The output the case looks at: `out` unless it says `output`.
    pub output: String,
    pub region: Rect,
}

/// Every case of node folder `folder`'s `tests/cases.toml`, built for node
/// type `ty`. A case gives its main input as `input`, other inputs as
/// `inputs = { name = "spec" }`, and its settings as `params`.
///
/// # Panics
/// When the file doesn't read or a case is malformed.
#[must_use]
pub fn cases(folder: &str, ty: &str) -> Vec<(toml::Value, Case)> {
    cases_at(folder, ty, None)
}

/// [`cases`], with every test image made `size` instead, so a case spans
/// several tiles.
///
/// # Panics
/// As [`cases`].
#[must_use]
pub fn cases_at(folder: &str, ty: &str, size: Option<(u32, u32)>) -> Vec<(toml::Value, Case)> {
    case_table(folder)
        .into_iter()
        .map(|case| {
            let built = build_case(&case, ty, size).unwrap_or_else(|e| panic!("{folder}: {e}"));
            (case, built)
        })
        .collect()
}

/// `spec` at another size.
fn resized(spec: &str, size: Option<(u32, u32)>) -> String {
    let Some((w, h)) = size else { return spec.to_owned() };
    let mut bits: Vec<String> = spec.split(':').map(String::from).collect();
    if bits.len() > 1 {
        bits[1] = format!("{w}x{h}");
    }
    bits.join(":")
}

fn case_table(folder: &str) -> Vec<toml::Value> {
    let path = format!("{}/../../nodes/{folder}/tests/cases.toml", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let doc: toml::Table = toml::from_str(&text).unwrap_or_else(|e| panic!("{path}: {e}"));
    doc.get("case").and_then(toml::Value::as_array).cloned().unwrap_or_default()
}

fn build_case(case: &toml::Value, ty: &str, size: Option<(u32, u32)>) -> std::result::Result<Case, String> {
    let name = case.get("name").and_then(toml::Value::as_str).unwrap_or("?").to_owned();
    let spec = case.get("input").and_then(toml::Value::as_str).ok_or_else(|| format!("{name}: no input"))?;
    let mut bench = Bench::new();
    let spec = resized(spec, size);
    let source = bench.source(ty, None, &spec);
    let node = bench.add(ty, Some(source));
    if let Some(inputs) = case.get("inputs").and_then(toml::Value::as_table) {
        for (port, v) in inputs {
            let other = v.as_str().ok_or_else(|| format!("{name}: inputs.{port} isn't a spec"))?;
            let other = bench.source(ty, Some(port), &resized(other, size));
            bench.connect(node, port, other);
        }
    }
    if let Some(params) = case.get("params").and_then(toml::Value::as_table) {
        for (k, v) in params {
            bench.set(node, k, plain(v)).map_err(|e| format!("{name}: {e}"))?;
        }
    }
    let region = Pattern::parse(&spec)?.rect();
    let output = case.get("output").and_then(toml::Value::as_str).unwrap_or("out").to_owned();
    Ok(Case { name, bench, source, node, output, region })
}

fn run_case(case: &toml::Value, ty: &str) -> std::result::Result<(), String> {
    let tolerance = case.get("tolerance").and_then(toml::Value::as_float).unwrap_or(1e-5) as f32;
    let Case { bench, source: src, node, output, region, .. } = build_case(case, ty, None)?;
    let out = bench.engine.render(&bench.request_output(node, &output, 1001.0, None)).map_err(|e| e.to_string())?;
    let got = out.pixels("rgba", region);
    let close =
        |a: &[f32; 4], b: &[f32; 4]| a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tolerance * y.abs().max(1.0));
    if case.get("expect").and_then(toml::Value::as_str) == Some("input") {
        let input = bench.render(src, None).map_err(|e| e.to_string())?.pixels("rgba", region);
        if let Some(i) = (0..got.len()).find(|&i| !close(&got[i], &input[i])) {
            return Err(format!("pixel {i} is {:?}, the input {:?}", got[i], input[i]));
        }
    }
    for s in case.get("samples").and_then(toml::Value::as_array).cloned().unwrap_or_default() {
        let at = plain(s.get("at").ok_or("a sample has no at")?).numbers().ok_or("at isn't numbers")?;
        let want = plain(s.get("value").ok_or("a sample has no value")?).numbers().ok_or("value isn't numbers")?;
        let want: [f32; 4] = std::array::from_fn(|i| want.get(i).copied().unwrap_or(0.0) as f32);
        let (x, y) = (at[0] as i32, at[1] as i32);
        let got = out.pixels("rgba", Rect::new(x, y, x + 1, y + 1))[0];
        if !close(&got, &want) {
            return Err(format!("at {x},{y}: {got:?}, expected {want:?}"));
        }
    }
    Ok(())
}
