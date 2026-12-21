// SPDX-License-Identifier: MIT OR Apache-2.0
//! The topic lessons (learning-plan.md, ADR 0060): the ideas of compositing,
//! in order. Each is text to read and a small comp to try, with a task whose
//! result is measured on the picture, so any way of getting there passes.

use protostar_graph::{Comp, ErrorCode, ModelError, Registry, Result};
use serde::Deserialize;
use serde_json::{Value as Json, json};

use crate::apply::apply;
use crate::examples::{Content, build_content};
use crate::library::{Edition, LessonLibrary};
use crate::render::{Image, Renderer};

/// A lesson, as it ships.
#[derive(Debug)]
pub struct Lesson {
    pub id: &'static str,
    text: &'static str,
    /// What to read, as markdown.
    pub markdown: &'static str,
}

macro_rules! lessons {
    ($($id:literal),+ $(,)?) => {
        &[$(Lesson {
            id: $id,
            text: include_str!(concat!("../../../lessons/", $id, "/lesson.json")),
            markdown: include_str!(concat!("../../../lessons/", $id, "/lesson.md")),
        }),+]
    };
}

/// In the order to learn them.
pub const LESSONS: &[Lesson] = lessons![
    "what-compositing-is",
    "pixels-are-light",
    "seeing-colour",
    "alpha-and-premultiplication",
    "one-image-over-another",
    "controls-every-node-shares",
    "channels-and-layers",
    "moving-pixels",
    "spreading-pixels",
    "mattes",
    "matching-a-plate",
    "time-and-keyframes",
    "working-with-an-agent",
    "projects-and-versions",
];

/// What `lesson.json` holds.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    /// About how long it takes, reading and trying.
    pub minutes: u32,
    /// The lessons to read first.
    pub after: Vec<String>,
    /// The comp to try it on.
    pub comp: Content,
    /// What to do to it, in a sentence or two.
    pub task: String,
    /// Shown one at a time, when asked for: a nudge, then the step.
    pub hints: Vec<String>,
    pub checks: Vec<Check>,
    /// One way to do the task, as requests. Not shown.
    pub solution: Vec<Json>,
    /// The text's pictures, made by `tools/build_lessons.py`.
    #[serde(default)]
    pub pictures: Vec<Json>,
}

/// A measure of the learner's picture.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub label: String,
    /// The node looked at, by name.
    pub node: String,
    /// The lesson's frame if not given.
    pub frame: Option<i64>,
    /// Where: `[x0, y0, x1, y1]` from the top left.
    #[serde(rename = "box")]
    pub area: [usize; 4],
    /// How far the red, green and blue there may be from the solution's, on
    /// average.
    pub within: Option<f64>,
    /// Or what their means may be.
    pub min: Option<[f64; 3]>,
    pub max: Option<[f64; 3]>,
    /// What to look at when it fails.
    pub hint: String,
}

impl Lesson {
    /// # Errors
    /// When the file doesn't read; a test opens every lesson.
    pub fn plan(&self) -> Result<Plan> {
        serde_json::from_str(self.text)
            .map_err(|e| ModelError::new(ErrorCode::InvalidValue, format!("The lesson {} doesn't read: {e}.", self.id)))
    }

    /// Builds its comp in `comp`, which is new.
    ///
    /// # Errors
    /// As `graph.build`.
    pub fn build(&self, reg: &Registry, comp: &mut Comp) -> Result<Plan> {
        let p = self.plan()?;
        build_content(self.id, &p.comp, reg, comp)?;
        Ok(p)
    }
}

/// Runs the requests of a solution on `comp`.
pub(crate) fn solve(comp: &mut Comp, reg: &Registry, requests: &[Json]) -> Result<()> {
    for r in requests {
        let mut r = r.clone();
        let name = r["cmd"].as_str().unwrap_or_default().to_owned();
        if let Some(o) = r.as_object_mut() {
            crate::friendly::normalise(o, &name, comp, reg)?;
        }
        let r = serde_json::from_value(r)
            .map_err(|e| ModelError::new(ErrorCode::InvalidValue, format!("The solution doesn't read: {e}.")))?;
        apply(comp, reg, &r)?;
    }
    Ok(())
}

/// The lesson called `id`.
///
/// # Errors
/// When there is none.
pub fn find(id: &str) -> Result<&'static Lesson> {
    LESSONS.iter().find(|l| l.id == id).ok_or_else(|| {
        ModelError::new(ErrorCode::UnknownId, format!("There is no lesson called {id}."))
            .hint("lesson.list lists them.")
    })
}

/// `lesson.list`: the built-in ones in order, then the installed ones.
#[must_use]
pub(crate) fn list(library: &LessonLibrary) -> Json {
    let row = |l: &Lesson| {
        let p = l.plan().ok()?;
        Some(json!({
            "id": l.id, "label": p.comp.label, "summary": p.comp.summary, "minutes": p.minutes, "after": p.after,
        }))
    };
    let installed = library.catalogue();
    json!(LESSONS.iter().filter_map(row).chain(installed.installed.iter().map(|i| i.row())).collect::<Vec<_>>())
}

/// The red, green and blue of `area`, pixel by pixel. An empty region, or
/// one past the picture's edge, would pass a check on nothing: it is refused.
fn pixels(im: &Image, [x0, y0, x1, y1]: [usize; 4]) -> Result<Vec<[f64; 3]>> {
    if x0 >= x1 || y0 >= y1 || x1 > im.width || y1 > im.height {
        let why = format!("The picture is {} by {}, and this check looks outside it.", im.width, im.height);
        return Err(ModelError::new(ErrorCode::InvalidValue, why).hint("Give the comp the lesson's format back."));
    }
    let px: Vec<[f64; 3]> = (y0..y1)
        .flat_map(|y| (x0..x1).map(move |x| im.px[y * im.width + x]))
        .map(|p| [p[0], p[1], p[2]].map(f64::from))
        .collect();
    if px.iter().flatten().any(|x| !x.is_finite()) {
        return Err(ModelError::new(ErrorCode::InvalidValue, "The picture has pixels there that aren't numbers."));
    }
    Ok(px)
}

/// `lesson.check`: measures the learner's comp against `lesson`.
///
/// # Errors
/// When the lesson's own comp can't be built or rendered.
pub(crate) fn check(lesson: &Edition, comp: &Comp, reg: &Registry, render: &Renderer) -> Result<Json> {
    let mut solved = Comp::new();
    let p = lesson.build(reg, &mut solved)?;
    solve(&mut solved, reg, &p.solution)?;
    measure(lesson.id(), &p, comp, &solved, &mut |c, node, frame| render.image(c, reg, node, "out", frame))
}

/// Measures `comp` by the checks of a plan whose answer is `solved`;
/// `image` renders a node at a frame.
pub(crate) fn measure(
    id: &str,
    p: &Plan,
    comp: &Comp,
    solved: &Comp,
    image: &mut dyn FnMut(&Comp, protostar_graph::Id, f64) -> Result<Image>,
) -> Result<Json> {
    let mut look = |comp: &Comp, c: &Check| -> Result<Vec<[f64; 3]>> {
        let node = comp.graph.nodes.iter().find(|(_, n)| n.name == c.node).map(|(id, _)| *id);
        let node = node.ok_or_else(|| {
            ModelError::new(ErrorCode::UnknownNode, format!("This comp has no node called {}.", c.node))
                .hint("Open the lesson's comp again, or undo until it is back.")
        })?;
        let frame = c.frame.unwrap_or(p.comp.frame) as f64;
        pixels(&image(comp, node, frame)?, c.area)
    };
    let mut done = !p.checks.is_empty();
    let mut rows = Vec::new();
    for c in &p.checks {
        let (pass, value, hint) = match look(comp, c) {
            Ok(px) => {
                let n = px.len() as f64;
                let mean = std::array::from_fn::<f64, 3, _>(|i| px.iter().map(|p| p[i]).sum::<f64>() / n);
                let mut pass = c.min.is_none_or(|m| (0..3).all(|i| mean[i] >= m[i]))
                    && c.max.is_none_or(|m| (0..3).all(|i| mean[i] <= m[i]));
                let mut value = json!({ "mean": mean });
                if let Some(within) = c.within {
                    let goal = look(solved, c)?;
                    let off: f64 =
                        px.iter().zip(&goal).map(|(a, b)| (0..3).map(|i| (a[i] - b[i]).abs()).sum::<f64>() / 3.0).sum();
                    value["off"] = json!(off / n);
                    value["within"] = json!(within);
                    pass &= off / n <= within;
                }
                (pass, value, c.hint.clone())
            }
            // Something is unplugged or gone: that is the answer, not an error.
            Err(e) => (false, Json::Null, e.to_string()),
        };
        done &= pass;
        rows.push(json!({ "label": c.label, "pass": pass, "value": value, "hint": (!pass).then_some(hint) }));
    }
    Ok(json!({ "id": id, "done": done, "checks": rows }))
}
