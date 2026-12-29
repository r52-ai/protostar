// SPDX-License-Identifier: MIT OR Apache-2.0
//! A `.pslesson` file (lesson-library.md, Portable lesson format): one JSON
//! object anyone may have written. It is read whole against a closed list of
//! fields, nodes and values, and every trouble found is named with where it
//! is. Nothing here renders, writes, or sends a request the file holds.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;
use std::sync::{Arc, OnceLock};

use protostar_graph::{Comp, ErrorCode, Id, Manifest, ModelError, ParamType, Plain, Registry, TypeRef};
use serde_json::{Map, Value as Json, json};

use super::guide::{self, Guide};
use super::{sha256, strict};
use crate::examples::{Content, Note, build_content};
use crate::lessons::{Check, Plan};
use crate::request::CompSetSettings;

/// What the first field of a lesson file says, and the version this reads.
pub const FORMAT: &str = "protostar.lesson";
pub const FORMAT_VERSION: u64 = 1;

/// The most a lesson file may hold, and ask of a render.
pub const MAX_BYTES: usize = 1 << 20;
pub const MAX_NODES: usize = 64;
pub const MAX_STEPS: usize = 16;
pub const MAX_CHECKS: usize = 12;
pub const MAX_PICTURES: usize = 8;
pub const MAX_HINTS: usize = 8;
pub const MAX_NOTES: usize = 16;
pub const MAX_FRAMES: i64 = 240;
pub const MAX_SAMPLED: usize = 8;
pub const MAX_SIZE: [u32; 2] = [1920, 1080];
pub const MIN_SIZE: u32 = 16;
/// The radii of every Blur and Glow of a comp together: each makes what is
/// before it render that much wider.
pub const MAX_SPREAD: f64 = 2000.0;

/// What the optional `about` may say.
pub const CATEGORIES: [&str; 8] =
    ["fundamentals", "compositing", "colour", "light", "filters", "type-and-graphics", "workflow", "other"];
pub const LEVELS: [&str; 3] = ["beginner", "intermediate", "advanced"];

/// A node type lessons may use: its short name in the file, the version the
/// format pins it to, the parameters it may not set, and the bounds narrower
/// than its manifest's, which keep a render small.
#[derive(Debug)]
pub struct Allowed {
    pub name: &'static str,
    pub ty: &'static str,
    pub without: &'static [&'static str],
    pub bounds: &'static [(&'static str, f64, f64)],
}

/// Every node type of format version 1.
pub const NODES: [Allowed; 10] = [
    Allowed { name: "constant", ty: "protostar.constant@1", without: &[], bounds: &[] },
    Allowed {
        name: "noise",
        ty: "protostar.noise@1",
        without: &[],
        bounds: &[("size", 1.0, 10_000.0), ("speed", -10.0, 10.0)],
    },
    Allowed { name: "shape", ty: "protostar.shape@1", without: &[], bounds: &[] },
    Allowed {
        name: "text",
        ty: "protostar.text@1",
        without: &["font_file"],
        bounds: &[("size", 0.0, 1000.0), ("tracking", -1.0, 10.0), ("leading", 0.0, 10.0)],
    },
    Allowed { name: "merge", ty: "protostar.merge@1", without: &["a_layer", "b_layer", "output"], bounds: &[] },
    Allowed { name: "grade", ty: "protostar.grade@1", without: &[], bounds: &[("gamma", 0.01, 100.0)] },
    Allowed { name: "blur", ty: "protostar.blur@1", without: &[], bounds: &[("size", 0.0, 400.0)] },
    Allowed {
        name: "glow",
        ty: "protostar.glow@1",
        without: &["emitter_layer"],
        bounds: &[("size", 0.0, 400.0), ("exposure", -10.0, 10.0), ("stretch", 0.25, 4.0)],
    },
    Allowed { name: "keyer", ty: "protostar.keyer@1", without: &[], bounds: &[] },
    Allowed { name: "dissolve", ty: "protostar.dissolve@1", without: &[], bounds: &[] },
];

/// A number no parameter may go beyond.
const FAR: f64 = 10_000.0;
/// A Text's longest text.
const MAX_TEXT: usize = 200;

impl Allowed {
    /// The one a lesson file calls `name`.
    #[must_use]
    pub fn named(name: &str) -> Option<&'static Self> {
        NODES.iter().find(|n| n.name == name)
    }

    /// The one that is node type `ty`.
    #[must_use]
    pub fn of(ty: &TypeRef) -> Option<&'static Self> {
        let ty = ty.to_string();
        NODES.iter().find(|n| n.ty == ty)
    }

    pub(crate) fn manifest(&self) -> &'static Manifest {
        let ty: TypeRef = self.ty.parse().expect("the list's types parse");
        builtins().get(&ty).expect("the list's types are built in")
    }

    /// `value` as the parameter stores it.
    ///
    /// # Errors
    /// Why a lesson can't give it: a sentence to finish `<node>.<param> …`.
    pub fn value(&self, param: &str, value: &Plain) -> Result<Plain, String> {
        let m = self.manifest();
        let Some((_, spec)) = m.params.iter().find(|(k, _)| k == param) else {
            return Err(format!("isn't a setting of {}", m.label));
        };
        if self.without.contains(&param) || spec.ty == ParamType::Path {
            return Err("can't be set in a lesson".into());
        }
        let v = spec.check_plain(value).map_err(|(_, why)| why)?;
        if let Plain::Str(s) = &v
            && spec.ty == ParamType::String
        {
            if s.chars().count() > MAX_TEXT {
                return Err(format!("takes at most {MAX_TEXT} letters in a lesson"));
            }
            if let Some(why) = odd_letters(s, true) {
                return Err(why);
            }
        }
        let (lo, hi) = self.bounds.iter().find(|b| b.0 == param).map_or((-FAR, FAR), |b| (b.1, b.2));
        if let Some(x) = v.numbers().unwrap_or_default().into_iter().find(|x| !(lo..=hi).contains(x)) {
            return Err(format!("goes from {lo} to {hi} in a lesson; {x} is outside"));
        }
        Ok(v)
    }
}

/// The node types as ProtoStar ships them, whatever folders a session adds.
pub(crate) fn builtins() -> &'static Registry {
    static REG: OnceLock<Registry> = OnceLock::new();
    REG.get_or_init(|| protostar_nodes::standard().0)
}

/// Something wrong with a lesson: where, what, and what to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trouble {
    /// The field, such as `plan.checks[0].box`, or `guide, line 4`.
    pub at: String,
    pub text: String,
    pub hint: Option<String>,
}

impl Trouble {
    pub(crate) fn new(at: impl Into<String>, text: impl Into<String>, hint: Option<&str>) -> Self {
        Self { at: at.into(), text: text.into(), hint: hint.map(str::to_owned) }
    }

    #[must_use]
    pub fn json(&self) -> Json {
        json!({ "at": self.at, "message": self.text, "hint": self.hint })
    }
}

/// The first of some troubles, as an error; `what` is the file or the draft.
pub(crate) fn refusal(what: &str, found: &[Trouble]) -> ModelError {
    let Some(t) = found.first() else {
        return ModelError::new(ErrorCode::InvalidValue, format!("{what} can't be used."));
    };
    let more = match found.len() - 1 {
        0 => String::new(),
        1 => " There is one more trouble.".to_owned(),
        n => format!(" There are {n} more troubles."),
    };
    let at = if t.at.is_empty() { String::new() } else { format!("{}: ", t.at) };
    let mut e = ModelError::new(ErrorCode::InvalidValue, format!("{what} can't be used. {at}{}{more}", t.text));
    if let Some(h) = &t.hint {
        e = e.hint(h);
    }
    e.path = (!t.at.is_empty()).then(|| t.at.clone());
    e
}

/// An edition, `1.2.0`, compared number by number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(pub [u32; 3]);

impl Version {
    pub const FIRST: Self = Self([1, 0, 0]);

    /// The next correction.
    #[must_use]
    pub fn next(self) -> Self {
        let [a, b, c] = self.0;
        Self([a, b, c.saturating_add(1)])
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c] = self.0;
        write!(f, "{a}.{b}.{c}")
    }
}

impl FromStr for Version {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let part = |p: &str| -> Option<u32> {
            let plain = !p.is_empty() && p.len() <= 9 && p.bytes().all(|b| b.is_ascii_digit());
            if plain && (p == "0" || !p.starts_with('0')) { p.parse().ok() } else { None }
        };
        let parts: Option<Vec<u32>> = s.split('.').map(part).collect();
        parts
            .and_then(|p| <[u32; 3]>::try_from(p).ok())
            .map(Self)
            .ok_or_else(|| "An edition is three numbers, such as 1.0.0".to_owned())
    }
}

/// Whether `s` is an id an installed lesson may have: `lesson.` and a
/// lowercase version 4 UUID.
#[must_use]
pub fn is_lesson_id(s: &str) -> bool {
    let Some(u) = s.strip_prefix("lesson.") else { return false };
    u.len() == 36
        && u.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            14 => b == b'4',
            19 => matches!(b, b'8' | b'9' | b'a' | b'b'),
            _ => b.is_ascii_digit() || (b'a'..=b'f').contains(&b),
        })
}

/// A new lesson's id.
#[must_use]
pub fn new_id() -> String {
    use std::hash::{BuildHasher, RandomState};
    // Each state is keyed from the operating system's randomness.
    let [a, b] = [0u8, 1].map(|i| RandomState::new().hash_one((i, std::time::SystemTime::now())));
    let variant = ["8", "9", "a", "b"][(b >> 60 & 3) as usize];
    let (a, b) = (format!("{a:016x}"), format!("{b:016x}"));
    format!("lesson.{}-{}-4{}-{variant}{}-{}", &a[..8], &a[8..12], &a[13..], &b[1..4], &b[4..])
}

/// What sorts a lesson in a library or a catalogue. All of it is the
/// author's own say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    pub category: Option<String>,
    pub difficulty: Option<String>,
    pub language: Option<String>,
    pub tags: Vec<String>,
    /// The picture that stands for it: one of the plan's.
    pub preview: Option<String>,
    /// The oldest ProtoStar it was made for.
    pub app: Option<Version>,
    /// The lesson it was made from.
    pub based_on: Option<BasedOn>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BasedOn {
    pub id: String,
    pub version: Option<String>,
    pub author: String,
    pub license: String,
}

/// One step of the worked answer: a setting of a node the start has.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub node: String,
    pub param: String,
    pub value: Plain,
}

impl Step {
    /// The request that does it, made here and never taken from the file.
    #[must_use]
    pub fn request(&self) -> Json {
        json!({ "cmd": "param.set", "node": self.node, "param": self.param, "value": self.value })
    }
}

/// A picture of the guide: what it shows, rendered here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub file: String,
    pub node: String,
    pub solved: bool,
}

/// A lesson file that was read and found sound. Its checks may still not
/// have been tried: see [`super::proof`].
#[derive(Clone, Debug)]
pub struct Package {
    pub id: String,
    pub version: Version,
    pub author: String,
    pub license: String,
    pub credits: String,
    pub about: About,
    /// The guide, as markdown, and its parts.
    pub markdown: String,
    pub guide: Guide,
    pub plan: Plan,
    pub steps: Vec<Step>,
    pub pictures: Vec<Picture>,
    /// What an author may want to mend, though it does no harm.
    pub warnings: Vec<Trouble>,
    /// SHA-256 of [`Self::bytes`].
    pub digest: String,
    pub bytes: Arc<[u8]>,
}

impl Package {
    /// Reads a lesson file.
    ///
    /// # Errors
    /// Everything that is wrong with it.
    pub fn read(bytes: &[u8]) -> Result<Self, Vec<Trouble>> {
        let one = |t: String, h: &str| vec![Trouble::new("", t, Some(h))];
        if bytes.len() > MAX_BYTES {
            return Err(one(
                "It is over 1 MiB.".into(),
                "A lesson holds no pictures or footage, only words and a comp.",
            ));
        }
        let choose = "Choose a .pslesson file, as ProtoStar exports it.";
        let text = std::str::from_utf8(bytes).map_err(|_| one("It isn't UTF-8 text.".into(), choose))?;
        let v = strict::read(text).map_err(|e| one(format!("It doesn't read: {e}."), choose))?;
        let mut look = Look::default();
        match look.package(&v, bytes) {
            Some(p) if look.found.is_empty() => Ok(p),
            _ => Err(look.found),
        }
    }

    #[must_use]
    pub fn title(&self) -> &str {
        &self.plan.comp.label
    }

    /// Builds the start in `comp`, which is new.
    ///
    /// # Errors
    /// Never for one that was read, short of a fault in ProtoStar.
    pub fn build(&self, reg: &Registry, comp: &mut Comp) -> protostar_graph::Result<()> {
        build_content(&self.id, &self.plan.comp, reg, comp)
    }

    /// What there is to know of it before it is installed.
    #[must_use]
    pub fn summary(&self) -> Json {
        let c = &self.plan.comp;
        let a = &self.about;
        json!({
            "id": self.id, "version": self.version.to_string(), "digest": self.digest,
            "label": c.label, "summary": c.summary, "minutes": self.plan.minutes, "after": self.plan.after,
            "author": self.author, "license": self.license, "credits": self.credits,
            "about": {
                "category": a.category, "difficulty": a.difficulty, "language": a.language, "tags": a.tags,
                "preview": a.preview, "app": a.app.map(|v| v.to_string()),
                "based_on": a.based_on.as_ref().map(|b| json!({
                    "id": b.id, "version": b.version, "author": b.author, "license": b.license,
                })),
            },
            "task": self.plan.task, "hints": self.plan.hints.len(),
            "checks": self.plan.checks.iter().map(|c| &c.label).collect::<Vec<_>>(),
            "nodes": c.nodes.as_array().map_or(0, Vec::len), "steps": self.steps.len(),
            "pictures": self.pictures.iter().map(|p| &p.file).collect::<Vec<_>>(),
            "format": c.settings.format.map(|f| [f.width, f.height]), "bytes": self.bytes.len(),
            "warnings": self.warnings.iter().map(Trouble::json).collect::<Vec<_>>(),
        })
    }
}

/// A draft's comp and its answer, read as strictly as a file's, whatever
/// else the draft still lacks.
pub(crate) fn exercise(d: &super::Draft) -> Result<(Content, Vec<Step>), Vec<Trouble>> {
    let mut look = Look::default();
    let mut comp = d.json()["plan"].take();
    comp["comp"]["label"] = json!("Draft");
    comp["comp"]["summary"] = json!("A draft.");
    let read = look.comp(&comp["comp"]).and_then(|(content, start)| {
        let none = d.answer.is_empty();
        let steps = if none { Some(Vec::new()) } else { look.steps(&comp["solution"], &content, &start) };
        Some((content, steps?))
    });
    match read {
        Some(r) if look.found.is_empty() => Ok(r),
        _ => Err(look.found),
    }
}

/// Why `s` can't be shown: letters that hide or turn round what is written.
/// Line ends are fine where `lines` says.
pub(crate) fn odd_letters(s: &str, lines: bool) -> Option<String> {
    let odd = s.chars().find(|c| {
        (c.is_control() && !(lines && *c == '\n'))
            || matches!(*c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
    })?;
    Some(if odd == '\n' || odd == '\r' {
        "has to be one line".into()
    } else {
        format!("has a letter that doesn't show, U+{:04X}", odd as u32)
    })
}

/// Whether `s` may name a node: what a guide can refer to and no request
/// could take for an id or another output.
pub(crate) fn is_node_name(s: &str) -> bool {
    s.len() <= 40
        && s.starts_with(|c: char| c.is_ascii_alphabetic())
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && s.parse::<Id>().is_err()
}

/// Whether `s` may name a picture: one file's name and no path.
pub(crate) fn is_picture_name(s: &str) -> bool {
    let Some((stem, "jpg" | "png")) = s.rsplit_once('.') else { return false };
    let fine = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    (1..=40).contains(&stem.len()) && stem.chars().all(fine) && !stem.starts_with('-')
}

/// Whether `s` is a built-in lesson's id, or could be one.
fn is_plain_id(s: &str) -> bool {
    (1..=60).contains(&s.len())
        && s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// How far a Blur or a Glow reaches.
fn reach(v: Option<Plain>) -> f64 {
    v.and_then(|v| v.numbers()).unwrap_or_default().into_iter().fold(0.0, f64::max)
}

type Object = Map<String, Json>;

/// What is wrong so far. Each method reads one thing, and when it can't,
/// notes why and gives `None`.
#[derive(Default)]
struct Look {
    found: Vec<Trouble>,
}

impl Look {
    fn bad<T>(&mut self, at: &str, text: impl Into<String>, hint: Option<&str>) -> Option<T> {
        // A file made wrong on purpose could hold thousands.
        if self.found.len() < 40 {
            self.found.push(Trouble::new(at, text, hint));
        }
        None
    }

    fn note(&mut self, at: &str, text: impl Into<String>, hint: Option<&str>) {
        let _: Option<()> = self.bad(at, text, hint);
    }

    /// An object with every field of `need`, and no other than `may`.
    fn object<'a>(&mut self, v: &'a Json, at: &str, need: &[&str], may: &[&str]) -> Option<&'a Object> {
        let Some(o) = v.as_object() else {
            return self.bad(at, "It isn't an object.", None);
        };
        let under = |k: &str| if at.is_empty() { k.to_owned() } else { format!("{at}.{k}") };
        for k in o.keys().filter(|k| !need.contains(&k.as_str()) && !may.contains(&k.as_str())) {
            let shown: String = k.chars().take(40).filter(|c| !c.is_control()).collect();
            self.note(&under(&shown), "A lesson has no such field.", Some("It may need a newer ProtoStar."));
        }
        let mut whole = true;
        for k in need.iter().filter(|k| !o.contains_key(**k)) {
            whole = false;
            self.note(&under(k), "It is missing.", None);
        }
        whole.then_some(o)
    }

    fn list<'a>(&mut self, v: &'a Json, at: &str, [least, most]: [usize; 2]) -> Option<&'a Vec<Json>> {
        let Some(l) = v.as_array() else { return self.bad(at, "It isn't a list.", None) };
        if l.len() < least || l.len() > most {
            let want = if least == most { format!("{least}") } else { format!("{least} to {most}") };
            return self.bad(at, format!("It holds {}, and a lesson has {want}.", l.len()), None);
        }
        Some(l)
    }

    /// Text of at most `most` letters and not empty; one line unless `lines`.
    fn text(&mut self, v: &Json, at: &str, most: usize, lines: bool) -> Option<String> {
        let Some(s) = v.as_str() else { return self.bad(at, "It isn't text.", None) };
        if s.trim().is_empty() {
            return self.bad(at, "It is empty.", None);
        }
        if s.chars().count() > most {
            return self.bad(at, format!("It is longer than {most} letters."), None);
        }
        match odd_letters(s, lines) {
            Some(why) => self.bad(at, format!("It {why}."), None),
            None => Some(s.to_owned()),
        }
    }

    fn whole(&mut self, v: &Json, at: &str, [lo, hi]: [i64; 2]) -> Option<i64> {
        match v.as_i64() {
            Some(n) if (lo..=hi).contains(&n) => Some(n),
            _ => self.bad(at, format!("It is a whole number from {lo} to {hi}."), None),
        }
    }

    fn number(&mut self, v: &Json, at: &str, [lo, hi]: [f64; 2]) -> Option<f64> {
        match v.as_f64() {
            Some(n) if (lo..=hi).contains(&n) => Some(n),
            _ => self.bad(at, format!("It is a number from {lo} to {hi}."), None),
        }
    }

    fn one_of(&mut self, v: &Json, at: &str, of: &[&str]) -> Option<String> {
        match v.as_str() {
            Some(s) if of.contains(&s) => Some(s.to_owned()),
            _ => self.bad(at, format!("It is one of {}.", of.join(", ")), None),
        }
    }

    fn version(&mut self, v: &Json, at: &str) -> Option<Version> {
        match v.as_str().unwrap_or_default().parse() {
            Ok(v) => Some(v),
            Err(e) => self.bad(at, format!("{e}."), None),
        }
    }

    fn package(&mut self, v: &Json, bytes: &[u8]) -> Option<Package> {
        if v.get("format").and_then(Json::as_str) != Some(FORMAT) {
            return self.bad("format", "This isn't a ProtoStar lesson.", Some("Choose a .pslesson file."));
        }
        if v.get("format_version").and_then(Json::as_u64) != Some(FORMAT_VERSION) {
            return self.bad(
                "format_version",
                format!("This ProtoStar reads lessons of format {FORMAT_VERSION}."),
                Some("The lesson was made for another version of ProtoStar: update it, or ask its author."),
            );
        }
        let need = ["format", "format_version", "id", "version", "author", "license", "credits", "guide", "plan"];
        let o = self.object(v, "", &need, &["about"])?;
        let id = match o["id"].as_str().filter(|s| is_lesson_id(s)) {
            Some(s) => Some(s.to_owned()),
            None => self.bad("id", "It isn't a lesson's id: lesson. and a version 4 UUID in small letters.", None),
        };
        let version = self.version(&o["version"], "version");
        let author = self.text(&o["author"], "author", 80, false);
        let license = self.text(&o["license"], "license", 80, false);
        let credits = self.text(&o["credits"], "credits", 1000, true);
        let about = o.get("about").map_or_else(|| Some(About::default()), |a| self.about(a));
        let markdown = self.text(&o["guide"], "guide", 40_000, true);
        let parts = markdown.as_ref().and_then(|m| match guide::read(m) {
            Ok(g) => Some(g),
            Err(found) => {
                self.found.extend(found);
                None
            }
        });
        let (plan, steps, pictures) = self.plan(&o["plan"])?;
        let (markdown, guide, about) = (markdown?, parts?, about?);
        self.agree(&guide, &plan, &pictures);
        if let Some(p) = &about.preview
            && !pictures.iter().any(|x| x.file == *p)
        {
            self.note("about.preview", format!("The lesson makes no picture {p}."), None);
        }
        let names: Vec<&str> =
            plan.comp.nodes.as_array().into_iter().flatten().filter_map(|n| n["name"].as_str()).collect();
        let warnings = guide::unknown_names(&markdown, &plan, &names);
        Some(Package {
            id: id?,
            version: version?,
            author: author?,
            license: license?,
            credits: credits?,
            about,
            markdown,
            guide,
            plan,
            steps,
            pictures,
            warnings,
            digest: sha256::hex(bytes),
            bytes: bytes.into(),
        })
    }

    /// What the guide and the plan both say must be the same.
    fn agree(&mut self, g: &Guide, plan: &Plan, pictures: &[Picture]) {
        if g.title != plan.comp.label {
            let why = format!("Its title is {:?}, and the lesson's is {:?}.", g.title, plan.comp.label);
            self.note("guide", why, None);
        }
        let flat = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        if flat(&g.task) != flat(&plan.task) {
            self.note("guide", "Try it doesn't say what plan.task says.", Some("Make the two the same."));
        }
        for p in g.ideas.iter().flat_map(|i| &i.pictures) {
            if !pictures.iter().any(|x| x.file == p.file) {
                self.note("guide", format!("It shows {}, which plan.pictures doesn't make.", p.file), None);
            }
        }
    }

    fn about(&mut self, v: &Json) -> Option<About> {
        let may = ["category", "difficulty", "language", "tags", "preview", "app", "based_on"];
        let o = self.object(v, "about", &[], &may)?;
        let mut a = About::default();
        if let Some(v) = o.get("category") {
            a.category = self.one_of(v, "about.category", &CATEGORIES);
        }
        if let Some(v) = o.get("difficulty") {
            a.difficulty = self.one_of(v, "about.difficulty", &LEVELS);
        }
        if let Some(v) = o.get("language") {
            let part = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric());
            a.language = match v.as_str().filter(|s| (2..=12).contains(&s.len()) && s.split('-').all(part)) {
                Some(s) => Some(s.to_owned()),
                None => self.bad("about.language", "It is a language's code, such as en or pt-BR.", None),
            };
        }
        if let Some(v) = o.get("tags") {
            for (i, t) in self.list(v, "about.tags", [0, 8])?.iter().enumerate() {
                a.tags.extend(self.text(t, &format!("about.tags[{i}]"), 30, false));
            }
        }
        if let Some(v) = o.get("preview") {
            a.preview = self.text(v, "about.preview", 44, false);
        }
        if let Some(v) = o.get("app") {
            a.app = self.version(v, "about.app");
            let this: Version = env!("CARGO_PKG_VERSION").parse().unwrap_or(Version([0, 0, 0]));
            if let Some(need) = a.app.filter(|n| *n > this) {
                self.note(
                    "about.app",
                    format!("The lesson needs ProtoStar {need}, and this is {this}."),
                    Some("Update ProtoStar, then import it again."),
                );
            }
        }
        if let Some(v) = o.get("based_on") {
            let at = "about.based_on";
            let o = self.object(v, at, &["id", "author", "license"], &["version"])?;
            let id = match o["id"].as_str().filter(|s| is_lesson_id(s) || is_plain_id(s)) {
                Some(s) => Some(s.to_owned()),
                None => self.bad("about.based_on.id", "It isn't a lesson's id.", None),
            };
            let version = match o.get("version") {
                Some(v) => Some(self.version(v, "about.based_on.version")?.to_string()),
                None => None,
            };
            let author = self.text(&o["author"], "about.based_on.author", 80, false);
            let license = self.text(&o["license"], "about.based_on.license", 80, false);
            a.based_on = Some(BasedOn { id: id?, version, author: author?, license: license? });
        }
        Some(a)
    }

    fn plan(&mut self, v: &Json) -> Option<(Plan, Vec<Step>, Vec<Picture>)> {
        let need = ["minutes", "after", "comp", "task", "hints", "checks", "solution", "pictures"];
        let o = self.object(v, "plan", &need, &[])?;
        let minutes = self.whole(&o["minutes"], "plan.minutes", [1, 600]);
        let mut after = Vec::new();
        for (i, a) in self.list(&o["after"], "plan.after", [0, 16]).into_iter().flatten().enumerate() {
            match a.as_str().filter(|s| is_lesson_id(s) || is_plain_id(s)) {
                Some(s) => after.push(s.to_owned()),
                None => self.note(&format!("plan.after[{i}]"), "It isn't a lesson's id.", None),
            }
        }
        let task = self.text(&o["task"], "plan.task", 1000, false);
        if let Some(why) = task.as_deref().and_then(guide::refused) {
            self.note("plan.task", why, None);
        }
        let mut hints = Vec::new();
        for (i, h) in self.list(&o["hints"], "plan.hints", [1, MAX_HINTS]).into_iter().flatten().enumerate() {
            let at = format!("plan.hints[{i}]");
            if let Some(h) = self.text(h, &at, 400, false) {
                if let Some(why) = guide::refused(&h) {
                    self.note(&at, why, None);
                }
                hints.push(h);
            }
        }
        let (comp, start) = self.comp(&o["comp"])?;
        let checks = self.checks(&o["checks"], &comp, &start);
        let steps = self.steps(&o["solution"], &comp, &start);
        let pictures = self.pictures(&o["pictures"], &start);
        let checks = checks?;
        let looked = checks.iter().map(|c| c.frame.unwrap_or(comp.frame)).chain([comp.frame]);
        let looked = looked.collect::<BTreeSet<i64>>().len();
        if looked > MAX_SAMPLED {
            let why = format!("They look at {looked} frames, and {MAX_SAMPLED} is the most.");
            self.note("plan.checks", why, None);
        }
        let steps = steps?;
        let plan = Plan {
            minutes: u32::try_from(minutes?).ok()?,
            after,
            comp,
            task: task?,
            hints,
            checks,
            solution: steps.iter().map(Step::request).collect(),
            pictures: Vec::new(),
        };
        Some((plan, steps, pictures?))
    }

    /// The starting comp, and it built: the graph's own rules are the test
    /// of its wiring.
    fn comp(&mut self, v: &Json) -> Option<(Content, Comp)> {
        let before = self.found.len();
        let need = ["label", "summary", "settings", "nodes", "notes", "view", "frame"];
        let o = self.object(v, "plan.comp", &need, &[])?;
        let label = self.text(&o["label"], "plan.comp.label", 80, false);
        let summary = self.text(&o["summary"], "plan.comp.summary", 300, false);
        let settings = self.settings(&o["settings"]);
        let nodes = self.nodes(&o["nodes"])?;
        let names: Vec<&str> = nodes.as_array().into_iter().flatten().filter_map(|n| n["name"].as_str()).collect();
        let mut notes = Vec::new();
        for (i, n) in self.list(&o["notes"], "plan.comp.notes", [0, MAX_NOTES]).into_iter().flatten().enumerate() {
            let at = format!("plan.comp.notes[{i}]");
            let Some(n) = self.object(n, &at, &["label", "nodes", "colour"], &[]) else { continue };
            let label = self.text(&n["label"], &format!("{at}.label"), 80, false);
            let on = self.names(&n["nodes"], &format!("{at}.nodes"), [1, MAX_NODES], &names);
            let hex = |s: &&str| {
                s.len() == 7 && s.strip_prefix('#').is_some_and(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))
            };
            let colour = match n["colour"].as_str().filter(hex) {
                Some(c) => Some(c.to_owned()),
                None => self.bad(&format!("{at}.colour"), "It is a colour such as #3d4f6b.", None),
            };
            if let (Some(label), Some(nodes), Some(colour)) = (label, on, colour) {
                notes.push(Note { label, nodes, colour });
            }
        }
        let view = self.names(&o["view"], "plan.comp.view", [1, 9], &names);
        let settings = settings?;
        let range = settings.frames.map(|f| [f.first, f.last])?;
        let frame = self.whole(&o["frame"], "plan.comp.frame", range);
        let content = Content {
            label: label?,
            summary: summary?,
            settings,
            nodes,
            groups: Vec::new(),
            notes,
            view: view?,
            frame: frame?,
        };
        if self.found.len() > before {
            return None;
        }
        let mut comp = Comp::new();
        match build_content("the lesson", &content, builtins(), &mut comp) {
            Ok(()) => Some((content, comp)),
            Err(e) => self.bad("plan.comp.nodes", e.message, e.hint.as_deref()),
        }
    }

    /// A list of nodes' names, each once.
    fn names(&mut self, v: &Json, at: &str, some: [usize; 2], known: &[&str]) -> Option<Vec<String>> {
        let mut out: Vec<String> = Vec::new();
        for (i, n) in self.list(v, at, some)?.iter().enumerate() {
            let at = format!("{at}[{i}]");
            match n.as_str().filter(|n| known.contains(n)) {
                Some(n) if out.iter().any(|o| o == n) => return self.bad(&at, format!("{n} is there twice."), None),
                Some(n) => out.push(n.to_owned()),
                None => return self.bad(&at, "The comp has no such node.", None),
            }
        }
        Some(out)
    }

    fn settings(&mut self, v: &Json) -> Option<CompSetSettings> {
        let at = "plan.comp.settings";
        let o = self.object(v, at, &["format", "frames"], &["fps"])?;
        let f = self.object(&o["format"], &format!("{at}.format"), &["width", "height", "aspect"], &[]);
        let r = self.object(&o["frames"], &format!("{at}.frames"), &["first", "last"], &[]);
        let (f, r) = (f?, r?);
        let side = |look: &mut Self, k: &str, most: u32| {
            look.whole(&f[k], &format!("{at}.format.{k}"), [i64::from(MIN_SIZE), i64::from(most)])
        };
        let (w, h) = (side(self, "width", MAX_SIZE[0]), side(self, "height", MAX_SIZE[1]));
        let aspect = self.number(&f["aspect"], &format!("{at}.format.aspect"), [0.25, 4.0]);
        let first = self.whole(&r["first"], &format!("{at}.frames.first"), [0, 1_000_000])?;
        let last = self.whole(&r["last"], &format!("{at}.frames.last"), [first, first + MAX_FRAMES - 1])?;
        if let Some(fps) = o.get("fps") {
            for (i, n) in self.list(fps, &format!("{at}.fps"), [2, 2])?.iter().enumerate() {
                self.whole(n, &format!("{at}.fps[{i}]"), [1, 240_000])?;
            }
        }
        let plain = json!({
            "format": { "width": w?, "height": h?, "aspect": aspect? },
            "frames": { "first": first, "last": last },
            "fps": o.get("fps"),
        });
        serde_json::from_value(plain).ok().or_else(|| self.bad(at, "They don't read.", None))
    }

    /// The nodes as `graph.build` takes them, every part made here.
    fn nodes(&mut self, v: &Json) -> Option<Json> {
        let before = self.found.len();
        let list = self.list(v, "plan.comp.nodes", [1, MAX_NODES])?;
        let mut names: BTreeSet<&str> = BTreeSet::new();
        for (i, n) in list.iter().enumerate() {
            let at = format!("plan.comp.nodes[{i}].name");
            match n.get("name").and_then(Json::as_str) {
                Some(s) if is_node_name(s) => {
                    if !names.insert(s) {
                        self.note(&at, format!("Two nodes are called {s}."), None);
                    }
                }
                _ => self.note(&at, "A node's name is letters and digits, and begins with a letter.", None),
            }
        }
        let mut spread = 0.0;
        let mut out = Vec::new();
        for (i, n) in list.iter().enumerate() {
            let at = format!("plan.comp.nodes[{i}]");
            let Some(o) = self.object(n, &at, &["name", "type"], &["params", "inputs", "pos"]) else { continue };
            let Some(allowed) = o["type"].as_str().and_then(Allowed::named) else {
                let shown: String = o["type"].as_str().unwrap_or("that").chars().take(40).collect();
                let can = NODES.iter().map(|n| n.name).collect::<Vec<_>>().join(", ");
                let hint = format!("They can use {can}.");
                self.note(&format!("{at}.type"), format!("Lessons can't use {shown:?}."), Some(&hint));
                continue;
            };
            let mut params = Map::new();
            for (k, v) in self.fields(o.get("params"), &format!("{at}.params")) {
                if let Some(v) = self.value(allowed, k, v, &format!("{at}.params.{k}")) {
                    if k == "size" && matches!(allowed.name, "blur" | "glow") {
                        spread += reach(Some(v.clone()));
                    }
                    params.insert(k.clone(), json!(v));
                }
            }
            let mut inputs = BTreeMap::new();
            for (k, v) in self.fields(o.get("inputs"), &format!("{at}.inputs")) {
                let at = format!("{at}.inputs.{k}");
                if !allowed.manifest().inputs.iter().any(|(name, _)| name == k) {
                    self.note(&at, format!("{} has no such input.", allowed.manifest().label), None);
                } else if let Some(from) = v.as_str().filter(|s| names.contains(s)) {
                    inputs.insert(k.clone(), from.to_owned());
                } else {
                    self.note(&at, "It names no node of the comp.", None);
                }
            }
            let mut node = json!({ "name": o["name"], "type": allowed.ty, "params": params, "inputs": inputs });
            if let Some(p) = o.get("pos") {
                for (j, x) in self.list(p, &format!("{at}.pos"), [2, 2]).into_iter().flatten().enumerate() {
                    self.number(x, &format!("{at}.pos[{j}]"), [-100_000.0, 100_000.0]);
                }
                node["pos"] = p.clone();
            }
            out.push(node);
        }
        self.spread("plan.comp.nodes", spread);
        (self.found.len() == before).then(|| Json::Array(out))
    }

    fn spread(&mut self, at: &str, spread: f64) {
        if spread > MAX_SPREAD {
            let why = format!("The Blurs and Glows reach {spread} pixels together, and {MAX_SPREAD} is the most.");
            self.note(at, why, Some("Lower their Size."));
        }
    }

    fn fields<'a>(&mut self, v: Option<&'a Json>, at: &str) -> Vec<(&'a String, &'a Json)> {
        match v {
            None => Vec::new(),
            Some(Json::Object(o)) => o.iter().collect(),
            Some(_) => {
                self.note(at, "It isn't an object.", None);
                Vec::new()
            }
        }
    }

    /// A parameter's value: a plain one, never keys, an expression or a path.
    fn value(&mut self, node: &Allowed, param: &str, v: &Json, at: &str) -> Option<Plain> {
        if v.is_object() || v.is_null() {
            return self.bad(at, "It isn't a plain value.", Some("Lessons can't hold keys or expressions."));
        }
        let Ok(plain) = serde_json::from_value::<Plain>(v.clone()) else {
            return self.bad(at, "It isn't a plain value.", None);
        };
        match node.value(param, &plain) {
            Ok(v) => Some(v),
            Err(why) => self.bad(at, format!("It {why}."), None),
        }
    }

    fn checks(&mut self, v: &Json, comp: &Content, start: &Comp) -> Option<Vec<Check>> {
        let f = comp.settings.format?;
        let range = comp.settings.frames.map(|f| [f.first, f.last])?;
        let mut out = Vec::new();
        let list = self.list(v, "plan.checks", [1, MAX_CHECKS])?;
        for (i, c) in list.iter().enumerate() {
            let at = format!("plan.checks[{i}]");
            let may = ["frame", "within", "min", "max"];
            let Some(o) = self.object(c, &at, &["label", "node", "box", "hint"], &may) else { continue };
            let label = self.text(&o["label"], &format!("{at}.label"), 120, false);
            let hint = self.text(&o["hint"], &format!("{at}.hint"), 300, false);
            for (k, t) in [("label", &label), ("hint", &hint)] {
                if let Some(why) = t.as_deref().and_then(guide::refused) {
                    self.note(&format!("{at}.{k}"), why, None);
                }
            }
            let node = self.node(&o["node"], &format!("{at}.node"), start);
            let frame = o.get("frame").and_then(|f| self.whole(f, &format!("{at}.frame"), range));
            let area = self.area(&o["box"], &format!("{at}.box"), [f.width, f.height]);
            let within = o.get("within").and_then(|v| self.number(v, &format!("{at}.within"), [0.0, FAR]));
            let min = o.get("min").and_then(|v| self.rgb(v, &format!("{at}.min")));
            let max = o.get("max").and_then(|v| self.rgb(v, &format!("{at}.max")));
            if !["within", "min", "max"].iter().any(|k| o.contains_key(*k)) {
                self.note(&at, "It measures nothing.", Some("Give it within, min or max."));
            }
            if let (Some(a), Some(b)) = (min, max)
                && (0..3).any(|i| a[i] > b[i])
            {
                self.note(&at, "Its min is above its max.", None);
            }
            if let (Some(label), Some(hint), Some(node), Some(area)) = (label, hint, node, area) {
                out.push(Check { label, node, frame, area, within, min, max, hint });
            }
        }
        (out.len() == list.len()).then_some(out)
    }

    fn rgb(&mut self, v: &Json, at: &str) -> Option<[f64; 3]> {
        let mut out = [0.0; 3];
        for (i, x) in self.list(v, at, [3, 3])?.iter().enumerate() {
            out[i] = self.number(x, &format!("{at}[{i}]"), [-FAR, FAR])?;
        }
        Some(out)
    }

    /// A region inside the picture, at least a pixel each way.
    fn area(&mut self, v: &Json, at: &str, [w, h]: [u32; 2]) -> Option<[usize; 4]> {
        let l = self.list(v, at, [4, 4])?;
        let n: Option<Vec<usize>> = l.iter().map(|x| x.as_u64().and_then(|x| usize::try_from(x).ok())).collect();
        match n.as_deref() {
            Some(&[x0, y0, x1, y1]) if x0 < x1 && y0 < y1 && x1 <= w as usize && y1 <= h as usize => {
                Some([x0, y0, x1, y1])
            }
            _ => self.bad(
                at,
                format!("It isn't a region of the {w} by {h} picture."),
                Some("It is left, top, right and bottom, in whole pixels from the top left."),
            ),
        }
    }

    fn node(&mut self, v: &Json, at: &str, start: &Comp) -> Option<String> {
        match v.as_str().filter(|n| start.graph.nodes.values().any(|x| x.name == *n)) {
            Some(n) => Some(n.to_owned()),
            None => self.bad(at, "The comp has no such node.", None),
        }
    }

    fn steps(&mut self, v: &Json, comp: &Content, start: &Comp) -> Option<Vec<Step>> {
        let list = self.list(v, "plan.solution", [1, MAX_STEPS])?;
        let mut out: Vec<Step> = Vec::new();
        for (i, s) in list.iter().enumerate() {
            let at = format!("plan.solution[{i}]");
            if s.get("cmd").and_then(Json::as_str) != Some("param.set") {
                self.note(&format!("{at}.cmd"), "An answer can only set parameters: param.set.", None);
                continue;
            }
            let Some(o) = self.object(s, &at, &["cmd", "node", "param", "value"], &[]) else { continue };
            let Some(node) = self.node(&o["node"], &format!("{at}.node"), start) else { continue };
            let Some(param) = o["param"].as_str() else {
                self.note(&format!("{at}.param"), "It isn't text.", None);
                continue;
            };
            let Some(n) = start.graph.nodes.values().find(|n| n.name == node) else { continue };
            let Some(allowed) = Allowed::of(&n.ty) else { continue };
            let Some(value) = self.value(allowed, param, &o["value"], &format!("{at}.value")) else { continue };
            if out.iter().any(|s| s.node == node && s.param == param) {
                self.note(&at, format!("{node}.{param} is set twice."), None);
                continue;
            }
            out.push(Step { node, param: param.to_owned(), value });
        }
        // How far the answer's Blurs and Glows reach.
        let wide = |n: &&Json| {
            let ty = n["type"].as_str().unwrap_or_default();
            ty.starts_with("protostar.blur@") || ty.starts_with("protostar.glow@")
        };
        let nodes = comp.nodes.as_array().into_iter().flatten().filter(wide);
        let spread = nodes.map(|n| {
            let set = out.iter().find(|s| n["name"] == json!(s.node) && s.param == "size").map(|s| s.value.clone());
            reach(set.or_else(|| serde_json::from_value(n["params"]["size"].clone()).ok()))
        });
        self.spread("plan.solution", spread.sum());
        (out.len() == list.len()).then_some(out)
    }

    fn pictures(&mut self, v: &Json, start: &Comp) -> Option<Vec<Picture>> {
        let mut out: Vec<Picture> = Vec::new();
        let list = self.list(v, "plan.pictures", [0, MAX_PICTURES])?;
        for (i, p) in list.iter().enumerate() {
            let at = format!("plan.pictures[{i}]");
            let Some(o) = self.object(p, &at, &["file", "node"], &["solved"]) else { continue };
            let Some(file) = o["file"].as_str().filter(|f| is_picture_name(f)) else {
                let why = "It is a name such as before.jpg: small letters, digits and -, and no folder.";
                self.note(&format!("{at}.file"), why, None);
                continue;
            };
            let Some(node) = self.node(&o["node"], &format!("{at}.node"), start) else { continue };
            let Some(solved) = o.get("solved").map_or(Some(false), Json::as_bool) else {
                self.note(&format!("{at}.solved"), "It is true or false.", None);
                continue;
            };
            if out.iter().any(|p| p.file == file) {
                self.note(&format!("{at}.file"), format!("Two pictures are called {file}."), None);
                continue;
            }
            out.push(Picture { file: file.to_owned(), node, solved });
        }
        (out.len() == list.len()).then_some(out)
    }
}
