// SPDX-License-Identifier: MIT OR Apache-2.0
//! Node manifests, `node.toml` (data model, Node types and manifests; node
//! style guide, Parameters; ADR 0005).

use std::fmt;
use std::str::FromStr;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use toml::{Table, Value as Toml};

use crate::error::ErrorCode;
use crate::port::{InputSpec, OutputSpec, PortType};
use crate::registry::TypeRef;
use crate::value::{Ease, Key, MIN_INFLUENCE, ParamValue, Plain, SAME_FRAME};

/// A parameter's type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ParamType {
    Float,
    Int,
    Bool,
    Enum,
    Vec2,
    Vec3,
    Vec4,
    /// RGBA, scene-linear.
    Colour,
    String,
    /// A file path; `@NAME` variables stay unexpanded (r52 ADR 0016).
    Path,
    /// Roto's shapes: a list of closed Bezier shapes (ADR 0023,
    /// [`crate::shape`]).
    Shapes,
    /// Ordered [input, output] pairs for a transfer function.
    Curve,
    /// Periodic transfer indexed by hue in degrees.
    HueCurve,
    /// Versioned point observations for explicit motion analysis.
    Tracks,
    /// Ordered clone strokes with optional baked tracking poses.
    Paint,
}

impl ParamType {
    const ALL: [ParamType; 15] = [
        ParamType::Float,
        ParamType::Int,
        ParamType::Bool,
        ParamType::Enum,
        ParamType::Vec2,
        ParamType::Vec3,
        ParamType::Vec4,
        ParamType::Colour,
        ParamType::String,
        ParamType::Path,
        ParamType::Shapes,
        ParamType::Curve,
        ParamType::HueCurve,
        ParamType::Tracks,
        ParamType::Paint,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ParamType::Float => "float",
            ParamType::Int => "int",
            ParamType::Bool => "bool",
            ParamType::Enum => "enum",
            ParamType::Vec2 => "vec2",
            ParamType::Vec3 => "vec3",
            ParamType::Vec4 => "vec4",
            ParamType::Colour => "colour",
            ParamType::String => "string",
            ParamType::Path => "path",
            ParamType::Shapes => "shapes",
            ParamType::Curve => "curve",
            ParamType::HueCurve => "huecurve",
            ParamType::Tracks => "tracks",
            ParamType::Paint => "paint",
        }
    }

    /// How many numbers a value of this type has, for the types made of
    /// numbers.
    pub fn components(self) -> Option<usize> {
        match self {
            ParamType::Float | ParamType::Int => Some(1),
            ParamType::Vec2 => Some(2),
            ParamType::Vec3 => Some(3),
            ParamType::Vec4 | ParamType::Colour => Some(4),
            ParamType::Bool
            | ParamType::Enum
            | ParamType::String
            | ParamType::Path
            | ParamType::Shapes
            | ParamType::Curve
            | ParamType::HueCurve
            | ParamType::Tracks
            | ParamType::Paint => None,
        }
    }

    /// Whether the value can be split into separate dimensions.
    pub fn is_multi(self) -> bool {
        self.components().is_some_and(|n| n > 1)
    }
}

impl fmt::Display for ParamType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ParamType {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        ParamType::ALL.into_iter().find(|t| t.as_str() == s).ok_or_else(|| {
            let names: Vec<&str> = ParamType::ALL.iter().map(|t| t.as_str()).collect();
            format!("{s:?} is not a parameter type: the types are {}", names.join(", "))
        })
    }
}

/// A list the comp's OCIO config holds, that a string parameter names one
/// of (ADR 0053).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameList {
    ColourSpaces,
    Displays,
    /// Of the display the node's `display` parameter names.
    Views,
}

impl NameList {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "colour_spaces" => Self::ColourSpaces,
            "displays" => Self::Displays,
            "views" => Self::Views,
            _ => return None,
        })
    }
}

/// That a string names an image layer (ADR 0066), so the app offers the
/// layers there are. Any text is still taken: the files may come later.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerNames {
    /// The inputs whose image has it: the first that is connected.
    pub inputs: Vec<String>,
    /// It is written, so it may be a new name.
    pub new: bool,
    /// Words it takes besides a layer's name, such as Write's `all`.
    pub also: Vec<String>,
}

/// One `[params.<id>]` table.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamSpec {
    pub ty: ParamType,
    pub default: Plain,
    pub label: Option<String>,
    pub tip: Option<String>,
    pub term: Option<String>,
    /// Soft range for the slider; typed values may go beyond it.
    pub range: Option<[f64; 2]>,
    /// Hard limits: beyond them a value is refused with `invalid_value`.
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub unit: Option<String>,
    pub animatable: bool,
    pub section: Option<String>,
    pub options: Vec<String>,
    pub option_labels: Vec<String>,
    /// What each choice does, in a sentence.
    pub option_tips: Vec<String>,
    /// Settings of one group fold together in Properties, under its name.
    pub group: Option<String>,
    /// The image layer a string names.
    pub layers: Option<LayerNames>,
    /// What a string names one of, so the app offers the list. Any text is
    /// still taken: another config may have the name.
    pub names: Option<NameList>,
}

/// Why a value does not fit a parameter: the code, and a sentence to finish
/// "<node>.<param> …".
pub type Refusal = (ErrorCode, String);

fn invalid(message: String) -> Refusal {
    (ErrorCode::InvalidValue, message)
}

impl ParamSpec {
    fn new(ty: ParamType, default: Plain) -> Self {
        Self {
            ty,
            default,
            label: None,
            tip: None,
            term: None,
            range: None,
            min: None,
            max: None,
            unit: None,
            animatable: true,
            section: None,
            options: Vec::new(),
            option_labels: Vec::new(),
            option_tips: Vec::new(),
            group: None,
            layers: None,
            names: None,
        }
    }

    /// The value in the form the comp stores, if it fits this parameter:
    /// integers given for a float become floats; nothing else changes.
    pub fn check_plain(&self, v: &Plain) -> Result<Plain, Refusal> {
        let wrong = || invalid(format!("takes {}, not {}", self.expected(), describe(v)));
        let number = |x: f64| -> Result<f64, Refusal> {
            if !x.is_finite() {
                return Err(invalid("takes finite numbers only".into()));
            }
            if let Some(min) = self.min.filter(|min| x < *min) {
                return Err(invalid(format!("can't go below {min}; {x} is too low")));
            }
            if let Some(max) = self.max.filter(|max| x > *max) {
                return Err(invalid(format!("can't go above {max}; {x} is too high")));
            }
            Ok(x)
        };
        match self.ty {
            ParamType::Float => Ok(Plain::Float(number(v.as_f64().ok_or_else(wrong)?)?)),
            ParamType::Int => match v {
                Plain::Int(i) => number(*i as f64).map(|_| Plain::Int(*i)),
                _ => Err(wrong()),
            },
            ParamType::Bool => v.as_bool().map(Plain::Bool).ok_or_else(wrong),
            ParamType::Enum => {
                let s = v.as_str().ok_or_else(wrong)?;
                if self.options.iter().any(|o| o == s) {
                    Ok(v.clone())
                } else {
                    Err(invalid(format!("has no choice {s:?}; the choices are {}", self.options.join(", "))))
                }
            }
            ParamType::String | ParamType::Path => v.as_str().map(|_| v.clone()).ok_or_else(wrong),
            ParamType::Shapes => crate::shape::check(v).map_err(invalid),
            ParamType::Paint => crate::paint::Paint::parse(v).map(|_| v.clone()).map_err(invalid),
            ParamType::Tracks => crate::tracking::Tracks::parse(v).map(|_| v.clone()).map_err(invalid),
            ParamType::HueCurve => {
                let points = crate::curve::points(v).map_err(invalid)?;
                for &[x, y] in &points {
                    if !(0.0..360.0).contains(&(x as f32)) || x < 0.0 {
                        return Err(invalid("hue inputs must be at least 0 and less than 360 degrees".into()));
                    }
                    number(y)?;
                }
                // Ensure the seam also has a nonzero interval at shader precision.
                if (points[0][0] as f32 + 360.) - (points.last().unwrap()[0] as f32) < crate::curve::MIN_STEP as f32 {
                    return Err(invalid("the first and last hues must be distinct".into()));
                }
                Ok(crate::curve::value(&points))
            }
            ParamType::Curve => crate::curve::points(v).map(|p| crate::curve::value(&p)).map_err(invalid),
            ParamType::Vec2 | ParamType::Vec3 | ParamType::Vec4 | ParamType::Colour => {
                let n = self.ty.components().unwrap_or(0);
                match v {
                    Plain::List(items) if items.len() == n => {
                        let xs: Option<Vec<f64>> = items.iter().map(Plain::as_f64).collect();
                        let xs = xs.ok_or_else(wrong)?;
                        xs.into_iter().map(number).collect::<Result<Vec<f64>, _>>().map(Plain::floats)
                    }
                    _ => Err(wrong()),
                }
            }
        }
    }

    /// The value in the form the comp stores, if it fits this parameter.
    /// Key ids are not checked here: they belong to the comp.
    pub fn check_value(&self, v: &ParamValue) -> Result<ParamValue, Refusal> {
        match v {
            ParamValue::Const(p) => self.check_plain(p).map(ParamValue::Const),
            ParamValue::Keys(keys) => {
                self.check_animatable()?;
                self.check_keys(keys).map(ParamValue::Keys)
            }
            ParamValue::Expr(text) => {
                self.check_animatable()?;
                if text.trim().is_empty() {
                    return Err(invalid("needs an expression, not an empty one".into()));
                }
                Ok(v.clone())
            }
            ParamValue::Split(parts) => {
                let n = match self.ty.components() {
                    Some(n) if n > 1 => n,
                    _ => return Err(invalid(format!("is a {} and can't be split into dimensions", self.ty))),
                };
                if parts.len() != n {
                    return Err(invalid(format!("splits into {n} dimensions, not {}", parts.len())));
                }
                let one = ParamSpec { ty: ParamType::Float, ..self.clone() };
                let parts = parts
                    .iter()
                    .map(|p| match p {
                        ParamValue::Split(_) => Err(invalid("can't split a dimension again".into())),
                        p => one.check_value(p),
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(ParamValue::Split(parts))
            }
        }
    }

    fn check_animatable(&self) -> Result<(), Refusal> {
        if self.animatable {
            Ok(())
        } else {
            Err((ErrorCode::NotAnimatable, "can't be animated: its manifest says animatable = false".into()))
        }
    }

    fn check_keys(&self, keys: &[Key]) -> Result<Vec<Key>, Refusal> {
        if keys.is_empty() {
            return Err(invalid("needs at least one key; use a constant for no animation".into()));
        }
        let mut out: Vec<Key> = Vec::with_capacity(keys.len());
        for key in keys {
            if !key.frame.is_finite() {
                return Err(invalid("has a key whose frame is not a finite number".into()));
            }
            for ease in [key.ease_in, key.ease_out].into_iter().flatten() {
                check_ease(ease)?;
            }
            let value = self.check_plain(&key.value)?;
            out.push(Key { value, ..key.clone() });
        }
        out.sort_by(|a, b| a.frame.total_cmp(&b.frame));
        if let Some(w) = out.windows(2).find(|w| w[1].frame - w[0].frame < SAME_FRAME) {
            return Err(invalid(format!("has two keys on frame {}", w[0].frame)));
        }
        Ok(out)
    }

    fn expected(&self) -> String {
        match self.ty {
            ParamType::Float => "a number".into(),
            ParamType::Int => "a whole number".into(),
            ParamType::Bool => "true or false".into(),
            ParamType::Enum => format!("one of {}", self.options.join(", ")),
            ParamType::String => "text".into(),
            ParamType::Path => "a path".into(),
            ParamType::Shapes => "a list of shapes".into(),
            ParamType::Tracks => "versioned point tracks".into(),
            ParamType::Paint => "versioned clone strokes".into(),
            ParamType::Curve => "ordered [input, output] pairs".into(),
            ParamType::HueCurve => "ordered [hue in degrees, adjustment] pairs".into(),
            t => format!("{} numbers", t.components().unwrap_or(0)),
        }
    }
}

fn check_ease(e: Ease) -> Result<(), Refusal> {
    if !(e.influence.is_finite() && (MIN_INFLUENCE..=1.0).contains(&e.influence)) {
        return Err(invalid(format!("has an ease influence of {}; it goes from {MIN_INFLUENCE} to 1", e.influence)));
    }
    if !e.speed.is_finite() {
        return Err(invalid("has an ease speed that is not a finite number".into()));
    }
    Ok(())
}

fn describe(v: &Plain) -> String {
    match v {
        Plain::Bool(b) => format!("{b}"),
        Plain::Int(i) => format!("{i}"),
        Plain::Float(f) => format!("{f}"),
        Plain::Str(s) => format!("{s:?}"),
        Plain::List(items) => format!("a list of {}", items.len()),
        Plain::Map(_) => "an object".to_owned(),
    }
}

/// A node type's manifest.
#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    /// `namespace.name`, such as `protostar.blur`.
    pub id: String,
    /// Bumped when parameters change meaning.
    pub version: u32,
    pub category: String,
    pub label: String,
    pub summary: Option<String>,
    pub aka: Vec<String>,
    /// The few parameters an open card shows, by name; the rest are in
    /// Properties (ADR 0052).
    pub quick: Vec<String>,
    pub lesson: Option<String>,
    /// In port order: the order of the rows on the card. The shared `mask`
    /// input, when there is one, is last.
    pub inputs: Vec<(String, InputSpec)>,
    /// What an input is for, in a word or two, such as `Foreground`.
    pub roles: Vec<(String, String)>,
    pub outputs: Vec<(String, OutputSpec)>,
    /// In manifest order, the shared controls last.
    pub params: Vec<(String, ParamSpec)>,
    /// Has the shared controls: `layer`, `alpha`, `mix`, `mask_channel`,
    /// `mask_invert` and a `mask?` input (r52 ADR 0018).
    pub shared: bool,
    /// The `[kernel]` table, read by the engine.
    pub kernel: Option<Table>,
}

/// The parameters the shared controls add, in order.
pub const SHARED_PARAMS: [&str; 5] = ["layer", "channels", "mix", "mask_channel", "mask_invert"];

impl Manifest {
    /// Reads a `node.toml`.
    pub fn parse(text: &str) -> Result<Self, String> {
        let table: Table = toml::from_str(text).map_err(|e| e.to_string())?;
        Self::from_table(table)
    }

    fn from_table(mut t: Table) -> Result<Self, String> {
        let mut node = take_table(&mut t, "node")?.ok_or("a manifest needs a [node] table")?;
        // Every field is taken before any is required, so a misspelt field is
        // named as such rather than reported as missing.
        let id = take_str(&mut node, "node.id")?;
        let version = node.remove("version");
        let category = take_str(&mut node, "node.category")?;
        let label = take_str(&mut node, "node.label")?;
        let summary = take_str(&mut node, "node.summary")?;
        let lesson = take_str(&mut node, "node.lesson")?;
        let aka = take_strings(&mut node, "node.aka")?;
        let quick = take_strings(&mut node, "node.quick")?;
        no_more(&node, "[node]")?;
        let id = id.ok_or("[node] needs an id, such as protostar.blur")?;
        if !is_type_id(&id) {
            return Err(format!("{id:?} is not a node type id: use namespace.name, such as protostar.blur"));
        }
        let version = match version {
            Some(Toml::Integer(v)) if v >= 1 && v <= i64::from(u32::MAX) => v as u32,
            Some(_) => return Err("node.version is a whole number from 1".into()),
            None => return Err("[node] needs a version, from 1".into()),
        };
        let category = category.ok_or("[node] needs a category")?;
        let label = label.ok_or("[node] needs a label")?;

        let mut ports = take_table(&mut t, "ports")?.unwrap_or_default();
        let mut inputs = Vec::new();
        for (name, v) in take_table(&mut ports, "inputs")?.unwrap_or_default() {
            check_snake(&name, "input")?;
            let spec = v.as_str().ok_or_else(|| format!("ports.inputs.{name} is a type, such as \"image\""))?;
            inputs.push((name.clone(), spec.parse().map_err(|e| format!("ports.inputs.{name}: {e}"))?));
        }
        let mut outputs = Vec::new();
        for (name, v) in take_table(&mut ports, "outputs")?.unwrap_or_default() {
            check_snake(&name, "output")?;
            let spec = v.as_str().ok_or_else(|| format!("ports.outputs.{name} is a type, such as \"image\""))?;
            outputs.push((name.clone(), spec.parse().map_err(|e| format!("ports.outputs.{name}: {e}"))?));
        }
        let mut roles = Vec::new();
        for (name, v) in take_table(&mut ports, "roles")?.unwrap_or_default() {
            let role = v.as_str().ok_or_else(|| format!("ports.roles.{name} is text"))?;
            if !inputs.iter().any(|(n, _)| *n == name) {
                return Err(format!("ports.roles names {name}, which isn't one of the node's inputs"));
            }
            roles.push((name, role.to_owned()));
        }
        no_more(&ports, "[ports]")?;

        let mut params = Vec::new();
        for (name, v) in take_table(&mut t, "params")?.unwrap_or_default() {
            check_snake(&name, "parameter")?;
            let Toml::Table(p) = v else { return Err(format!("params.{name} is a table")) };
            params.push((name.clone(), parse_param(&name, p)?));
        }

        let mut shared_table = take_table(&mut t, "shared")?.unwrap_or_default();
        let shared = match shared_table.remove("scope") {
            Some(Toml::Boolean(b)) => b,
            Some(_) => return Err("shared.scope is true or false".into()),
            None => false,
        };
        let channels = take_str(&mut shared_table, "shared.channels")?;
        no_more(&shared_table, "[shared]")?;
        if channels.is_some() && !shared {
            return Err("shared.channels needs shared.scope = true".into());
        }
        let kernel = take_table(&mut t, "kernel")?;
        no_more(&t, "the manifest")?;

        if let Some(q) = quick.iter().find(|q| !params.iter().any(|(n, _)| n == *q)) {
            return Err(format!("node.quick names {q}, which isn't one of the node's parameters"));
        }

        let mut m = Manifest {
            id,
            version,
            category,
            label,
            summary,
            aka,
            quick,
            lesson,
            inputs,
            roles,
            outputs,
            params,
            shared,
            kernel,
        };
        if m.shared {
            m.add_shared(channels.as_deref())?;
        }
        m.check_ports()?;
        Ok(m)
    }

    /// Adds the shared controls, with `channels` as what the Channels
    /// control starts at when the manifest names one.
    fn add_shared(&mut self, channels: Option<&str>) -> Result<(), String> {
        for name in SHARED_PARAMS {
            if self.param(name).is_some() {
                return Err(format!("params.{name} comes from the shared controls; don't declare it"));
            }
        }
        if self.input("mask").is_some() {
            return Err("the mask input comes from the shared controls; don't declare it".into());
        }
        let mut shared = shared_params();
        if let (Some(c), Some((_, p))) = (channels, shared.iter_mut().find(|(n, _)| n == "channels")) {
            p.default = p.check_plain(&Plain::from(c)).map_err(|(_, e)| format!("shared.channels: {e}"))?;
        }
        // The main input's, or the matte a matte node works on.
        if let (Some((input, _)), Some((_, p))) = (self.inputs.first(), shared.iter_mut().find(|(n, _)| n == "layer")) {
            p.layers = Some(LayerNames { inputs: vec![input.clone()], new: false, also: Vec::new() });
        }
        self.params.extend(shared);
        self.inputs.push(("mask".into(), InputSpec { ty: PortType::Mask, optional: true }));
        Ok(())
    }

    fn check_ports(&self) -> Result<(), String> {
        for (name, p) in &self.params {
            for i in p.layers.iter().flat_map(|l| &l.inputs) {
                if self.input(i).is_none() {
                    return Err(format!("params.{name}.layers_of names {i}, which isn't one of the node's inputs"));
                }
            }
        }
        for (i, (name, _)) in self.inputs.iter().enumerate() {
            if self.inputs[..i].iter().any(|(n, _)| n == name) {
                return Err(format!("two inputs are called {name}"));
            }
        }
        for (name, spec) in &self.outputs {
            if let OutputSpec::Same(input) = spec
                && self.input(input).is_none()
            {
                return Err(format!("ports.outputs.{name} takes its type from {input}, but there is no input {input}"));
            }
        }
        Ok(())
    }

    pub fn type_ref(&self) -> TypeRef {
        TypeRef::new(&self.id, self.version)
    }

    pub fn param(&self, name: &str) -> Option<&ParamSpec> {
        self.params.iter().find(|(n, _)| n == name).map(|(_, p)| p)
    }

    /// What input `name` is for, where the manifest says.
    pub fn role(&self, name: &str) -> Option<&str> {
        self.roles.iter().find(|(n, _)| n == name).map(|(_, r)| r.as_str())
    }

    pub fn input(&self, name: &str) -> Option<&InputSpec> {
        self.inputs.iter().find(|(n, _)| n == name).map(|(_, p)| p)
    }

    pub fn output(&self, name: &str) -> Option<&OutputSpec> {
        self.outputs.iter().find(|(n, _)| n == name).map(|(_, p)| p)
    }
}

/// The shared controls' parameters (data model, Node types and manifests).
fn shared_params() -> Vec<(String, ParamSpec)> {
    let fixed = |ty, default: Plain, label: &str, tip: &str| {
        let mut p = ParamSpec::new(ty, default);
        p.label = Some(label.into());
        p.tip = Some(tip.into());
        p.animatable = false;
        p
    };
    let mut mix =
        fixed(ParamType::Float, Plain::Float(1.0), "Mix", "How much of the effect to show: 0 is none, 1 all.");
    mix.animatable = true;
    mix.range = Some([0.0, 1.0]);
    mix.min = Some(0.0);
    mix.max = Some(1.0);
    let mut channel = fixed(
        ParamType::Enum,
        Plain::from("alpha"),
        "Mask channel",
        "Which channel of the mask input limits the effect.",
    );
    channel.options = ["alpha", "red", "green", "blue"].map(String::from).to_vec();
    let mut channels = fixed(
        ParamType::Enum,
        Plain::from("colour"),
        "Channels",
        "Which channels of the layer the effect changes: colour, colour and alpha, or alpha alone.",
    );
    channels.options = ["colour", "colour_alpha", "alpha"].map(String::from).to_vec();
    channels.option_labels = ["Colour", "Colour and alpha", "Alpha only"].map(String::from).to_vec();
    vec![
        (
            "layer".into(),
            fixed(
                ParamType::String,
                Plain::from("rgba"),
                "Layer",
                "The layer the effect changes; others pass through.",
            ),
        ),
        ("channels".into(), channels),
        ("mix".into(), mix),
        ("mask_channel".into(), channel),
        (
            "mask_invert".into(),
            fixed(ParamType::Bool, Plain::Bool(false), "Invert mask", "Use the mask the other way round."),
        ),
    ]
}

/// The fields a `[params.<id>]` table may have (node style guide, Parameters).
const PARAM_FIELDS: [&str; 19] = [
    "type",
    "default",
    "label",
    "tip",
    "term",
    "range",
    "min",
    "max",
    "unit",
    "animatable",
    "section",
    "options",
    "option_labels",
    "option_tips",
    "group",
    "names",
    "layers_of",
    "new_layer",
    "also",
];

fn parse_param(name: &str, mut p: Table) -> Result<ParamSpec, String> {
    let at = |field: &str| format!("params.{name}.{field}");
    // A misspelt field is named as such rather than reported as missing.
    if let Some(unknown) = p.keys().find(|k| !PARAM_FIELDS.contains(&k.as_str())) {
        return Err(format!("[params.{name}] has a field ProtoStar doesn't know: {unknown}"));
    }
    let ty: ParamType = take_str(&mut p, &at("type"))?
        .ok_or_else(|| format!("params.{name} needs a type"))?
        .parse()
        .map_err(|e| format!("{}: {e}", at("type")))?;
    let default = p.remove("default").ok_or_else(|| format!("params.{name} needs a default"))?;
    let mut spec =
        ParamSpec::new(ty, to_plain(&default).ok_or_else(|| format!("{} can't be a table or a date", at("default")))?);
    spec.label = take_str(&mut p, &at("label"))?;
    spec.tip = take_str(&mut p, &at("tip"))?;
    spec.term = take_str(&mut p, &at("term"))?;
    spec.unit = take_str(&mut p, &at("unit"))?;
    spec.section = take_str(&mut p, &at("section"))?;
    spec.options = take_strings(&mut p, &at("options"))?;
    spec.option_labels = take_strings(&mut p, &at("option_labels"))?;
    spec.option_tips = take_strings(&mut p, &at("option_tips"))?;
    spec.group = take_str(&mut p, &at("group"))?;
    let (inputs, also) = (take_strings(&mut p, &at("layers_of"))?, take_strings(&mut p, &at("also"))?);
    let new = match p.remove("new_layer") {
        None => false,
        Some(Toml::Boolean(b)) => b,
        Some(_) => return Err(format!("{} is true or false", at("new_layer"))),
    };
    spec.layers = match inputs.is_empty() {
        true if new || !also.is_empty() => return Err(format!("params.{name} needs layers_of to be a layer's name")),
        true => None,
        false if ty != ParamType::String => return Err(format!("params.{name} has layers_of but is not a string")),
        false => Some(LayerNames { inputs, new, also }),
    };
    spec.names = match take_str(&mut p, &at("names"))? {
        None => None,
        Some(_) if ty != ParamType::String => return Err(format!("params.{name} has names but is not a string")),
        Some(n) => Some(
            NameList::named(&n)
                .ok_or_else(|| format!("{} is colour_spaces, displays or views, not {n}", at("names")))?,
        ),
    };
    spec.min = take_number(&mut p, &at("min"))?;
    spec.max = take_number(&mut p, &at("max"))?;
    spec.range = match p.remove("range") {
        None => None,
        Some(Toml::Array(a)) if a.len() == 2 => match (number_of(&a[0]), number_of(&a[1])) {
            (Some(lo), Some(hi)) if lo <= hi => Some([lo, hi]),
            _ => return Err(format!("{} is two numbers, low then high", at("range"))),
        },
        Some(_) => return Err(format!("{} is two numbers, low then high", at("range"))),
    };
    spec.animatable = match p.remove("animatable") {
        None => true,
        Some(Toml::Boolean(b)) => b,
        Some(_) => return Err(format!("{} is true or false", at("animatable"))),
    };
    if matches!(ty, ParamType::Tracks | ParamType::Paint) && spec.animatable {
        return Err(format!("params.{name} holds its own observations and needs animatable = false"));
    }
    if matches!(ty, ParamType::Curve | ParamType::HueCurve) && spec.animatable {
        return Err(format!("params.{name} is a curve and needs animatable = false"));
    }
    no_more(&p, &format!("[params.{name}]"))?;

    if let (Some(lo), Some(hi)) = (spec.min, spec.max)
        && lo > hi
    {
        return Err(format!("params.{name}: min {lo} is above max {hi}"));
    }
    if ty == ParamType::Enum && spec.options.is_empty() {
        return Err(format!("params.{name} is an enum and needs options"));
    }
    if ty != ParamType::Enum && !spec.options.is_empty() {
        return Err(format!("params.{name} has options but is not an enum"));
    }
    if !spec.option_labels.is_empty() && spec.option_labels.len() != spec.options.len() {
        return Err(format!("params.{name} needs one option label per option"));
    }
    if !spec.option_tips.is_empty() && spec.option_tips.len() != spec.options.len() {
        return Err(format!("params.{name} needs one option tip per option"));
    }
    spec.default = spec.check_plain(&spec.default).map_err(|(_, why)| format!("params.{name}'s default {why}"))?;
    Ok(spec)
}

fn to_plain(v: &Toml) -> Option<Plain> {
    Some(match v {
        Toml::String(s) => Plain::Str(s.clone()),
        Toml::Integer(i) => Plain::Int(*i),
        Toml::Float(f) => Plain::Float(*f),
        Toml::Boolean(b) => Plain::Bool(*b),
        Toml::Array(items) => Plain::List(items.iter().map(to_plain).collect::<Option<_>>()?),
        Toml::Table(t) => Plain::Map(t.iter().map(|(k, v)| Some((k.clone(), to_plain(v)?))).collect::<Option<_>>()?),
        Toml::Datetime(_) => return None,
    })
}

fn number_of(v: &Toml) -> Option<f64> {
    match v {
        Toml::Integer(i) => Some(*i as f64),
        Toml::Float(f) => Some(*f),
        _ => None,
    }
}

fn take_table(t: &mut Table, key: &str) -> Result<Option<Table>, String> {
    match t.remove(key) {
        None => Ok(None),
        Some(Toml::Table(inner)) => Ok(Some(inner)),
        Some(_) => Err(format!("{key} is a table")),
    }
}

fn take_str(t: &mut Table, at: &str) -> Result<Option<String>, String> {
    let key = at.rsplit('.').next().unwrap_or(at);
    match t.remove(key) {
        None => Ok(None),
        Some(Toml::String(s)) => Ok(Some(s)),
        Some(_) => Err(format!("{at} is text")),
    }
}

fn take_strings(t: &mut Table, at: &str) -> Result<Vec<String>, String> {
    let key = at.rsplit('.').next().unwrap_or(at);
    match t.remove(key) {
        None => Ok(Vec::new()),
        Some(Toml::Array(items)) => items
            .into_iter()
            .map(|v| v.as_str().map(String::from).ok_or_else(|| format!("{at} is a list of text")))
            .collect(),
        Some(_) => Err(format!("{at} is a list of text")),
    }
}

fn take_number(t: &mut Table, at: &str) -> Result<Option<f64>, String> {
    let key = at.rsplit('.').next().unwrap_or(at);
    match t.remove(key) {
        None => Ok(None),
        Some(v) => number_of(&v).map(Some).ok_or_else(|| format!("{at} is a number")),
    }
}

fn no_more(t: &Table, what: &str) -> Result<(), String> {
    match t.keys().next() {
        None => Ok(()),
        Some(key) => Err(format!("{what} has a field ProtoStar doesn't know: {key}")),
    }
}

/// `namespace.name`, each part lower-case letters, digits and `-`.
pub fn is_type_id(id: &str) -> bool {
    let part = |s: &str| {
        s.chars().next().is_some_and(|c| c.is_ascii_lowercase())
            && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    };
    matches!(id.split_once('.'), Some((ns, name)) if part(ns) && part(name))
}

fn check_snake(name: &str, what: &str) -> Result<(), String> {
    let ok = name.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if ok { Ok(()) } else { Err(format!("{name:?} can't be an {what} id: use snake_case, such as screen_colour")) }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The data model's example manifest, as written there.
    pub(crate) const BLUR: &str = r#"
[node]
id = "protostar.blur"
version = 2
category = "filter"
label = "Blur"
lesson = "lesson.md"

[ports.inputs]
in = "image"

[ports.outputs]
out = "image"

[params.size]
type = "vec2"
default = [10.0, 10.0]
range = [0.0, 500.0]
unit = "px"

[params.filter]
type = "enum"
options = ["box", "triangle", "quadratic", "gaussian"]
default = "gaussian"
animatable = false

[shared]
scope = true

[kernel]
wgsl = "blur.wgsl"
passes = 2
roi = "expand(size * 3)"
precision = "half"
"#;

    #[test]
    fn a_string_says_whose_layer_it_names() {
        let with = |ports: &str, param: &str| {
            Manifest::parse(&format!(
                "[node]\nid = \"x.y\"\nversion = 1\ncategory = \"filter\"\nlabel = \"Y\"\n\
                 [ports.inputs]\nin = \"image\"\n{ports}\n\
                 [params.l]\ntype = \"string\"\ndefault = \"rgba\"\n{param}"
            ))
        };
        let m = with("[ports.roles]\nin = \"Plate\"", "layers_of = [\"in\"]\nnew_layer = true").unwrap();
        let l = m.param("l").unwrap().layers.as_ref().unwrap();
        assert!(l.new && l.inputs == ["in"]);
        assert_eq!((m.role("in"), m.role("mask")), (Some("Plate"), None));
        for (ports, param) in [
            ("", "layers_of = [\"matte\"]"),
            ("", "new_layer = true"),
            ("[ports.roles]\nb = \"Background\"", ""),
            ("", "option_tips = [\"One\"]"),
        ] {
            assert!(with(ports, param).is_err(), "{ports} {param}");
        }
        // The shared Layer setting is the main input's.
        let blur = Manifest::parse(BLUR).unwrap();
        assert_eq!(blur.param("layer").unwrap().layers.as_ref().unwrap().inputs, ["in"]);
    }

    #[test]
    fn the_data_models_example_reads() {
        let m = Manifest::parse(BLUR).unwrap();
        assert_eq!(m.type_ref().to_string(), "protostar.blur@2");
        let inputs: Vec<&str> = m.inputs.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(inputs, ["in", "mask"], "the shared mask comes last");
        let params: Vec<&str> = m.params.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(params, ["size", "filter", "layer", "channels", "mix", "mask_channel", "mask_invert"]);
        assert!(!m.param("filter").unwrap().animatable);
        assert_eq!(m.kernel.as_ref().unwrap()["passes"].as_integer(), Some(2));
        assert_eq!(m.param("channels").unwrap().default, Plain::from("colour"));
        let both = Manifest::parse(&BLUR.replace("scope = true", "scope = true\nchannels = \"colour_alpha\"")).unwrap();
        assert_eq!(both.param("channels").unwrap().default, Plain::from("colour_alpha"));
    }

    #[test]
    fn values_are_checked_against_their_parameter() {
        let m = Manifest::parse(BLUR).unwrap();
        let size = m.param("size").unwrap();
        assert_eq!(
            size.check_plain(&Plain::List(vec![Plain::Int(3), Plain::Float(4.0)])),
            Ok(Plain::floats([3.0, 4.0]))
        );
        assert!(size.check_plain(&Plain::Float(3.0)).is_err());
        let filter = m.param("filter").unwrap();
        assert!(filter.check_plain(&Plain::from("box")).is_ok());
        assert!(filter.check_plain(&Plain::from("bokeh")).is_err());
        let refused = filter.check_value(&ParamValue::Expr("1".into())).unwrap_err();
        assert_eq!(refused.0, ErrorCode::NotAnimatable);
        let mix = m.param("mix").unwrap();
        assert!(mix.check_plain(&Plain::Float(1.5)).is_err(), "mix has hard limits");
    }

    #[test]
    fn mistakes_in_a_manifest_are_named() {
        let cases = [
            (BLUR.replace("label = \"Blur\"", "lable = \"Blur\""), "lable"),
            (BLUR.replace("\"protostar.blur\"", "\"Blur\""), "not a node type id"),
            (BLUR.replace("in = \"image\"", "in = \"picture\""), "picture"),
            (BLUR.replace("default = \"gaussian\"", "default = \"bokeh\""), "default"),
            (BLUR.replace("out = \"image\"", "out = \"same:source\""), "no input source"),
            (BLUR.replace("[params.size]", "[params.mix]"), "shared controls"),
            (BLUR.replace("default = [10.0, 10.0]", "defualt = [10.0, 10.0]"), "defualt"),
            (BLUR.replace("scope = true", "scope = true\nchannels = \"hue\""), "shared.channels"),
        ];
        for (text, needle) in cases {
            let e = Manifest::parse(&text).unwrap_err();
            assert!(e.contains(needle), "{e:?} should mention {needle:?}");
        }
    }
}
