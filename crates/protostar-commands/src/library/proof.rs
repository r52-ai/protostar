// SPDX-License-Identifier: MIT OR Apache-2.0
//! The proof of a lesson (lesson-library.md, What can run): its start fails,
//! its answer passes, and each step of the answer matters. Rendered on the
//! CPU by an engine of its own, with a limit on its time and its memory, so
//! a file nobody has vouched for touches nothing else.

use std::time::{Duration, Instant};

use protostar_engine::Stop;
use protostar_graph::{Comp, ErrorCode, ModelError, Result};
use serde_json::{Value as Json, json};

use super::package::{Package, Trouble, builtins};
use crate::lessons::{measure, solve};
use crate::render::Renderer;

/// How long a proof may take.
pub const LIMIT: Duration = Duration::from_secs(60);

/// What trying a lesson found.
#[derive(Clone, Debug)]
pub struct Proof {
    /// What the checks say of the start, and of the answer.
    pub start: Json,
    pub answer: Json,
    pub troubles: Vec<Trouble>,
    pub took: Duration,
}

impl Proof {
    #[must_use]
    pub fn holds(&self) -> bool {
        self.troubles.is_empty()
    }

    #[must_use]
    pub fn json(&self) -> Json {
        json!({
            "ok": self.holds(), "start": self.start, "answer": self.answer,
            "troubles": self.troubles.iter().map(Trouble::json).collect::<Vec<_>>(),
            "seconds": (self.took.as_secs_f64() * 100.0).round() / 100.0,
        })
    }
}

/// The start of a lesson.
pub(crate) fn start_of(p: &Package) -> Result<Comp> {
    let mut comp = Comp::new();
    p.build(builtins(), &mut comp)?;
    Ok(comp)
}

/// Its answer: the start with every step done but `without`.
pub(crate) fn answer_of(p: &Package, without: Option<usize>) -> Result<Comp> {
    let mut comp = start_of(p)?;
    let steps = p.plan.solution.iter().enumerate().filter(|(i, _)| Some(*i) != without);
    solve(&mut comp, builtins(), &steps.map(|(_, r)| r.clone()).collect::<Vec<_>>())?;
    Ok(comp)
}

/// Tries a lesson's checks. `stop` ends it early.
///
/// # Errors
/// When it was stopped or ran out of time: that says nothing of the lesson.
pub fn prove(p: &Package, stop: &Stop) -> Result<Proof> {
    prove_within(p, stop, LIMIT)
}

pub(crate) fn prove_within(p: &Package, stop: &Stop, limit: Duration) -> Result<Proof> {
    let begun = Instant::now();
    let render = Renderer::of_its_own();
    stop.stop_after(limit);
    let solved = answer_of(p, None)?;
    let tried = |comp: &Comp| -> Result<Json> {
        let mut look = |c: &Comp, node, frame| render.image_until(c, builtins(), node, "out", frame, Some(stop));
        let out = measure(&p.id, &p.plan, comp, &solved, &mut look);
        if !stop.is_stopped() {
            return out;
        }
        Err(if begun.elapsed() < limit {
            ModelError::new(ErrorCode::RenderError, "The test was stopped.")
        } else {
            let text = format!("The test took over {} seconds and was stopped.", limit.as_secs());
            ModelError::new(ErrorCode::RenderError, text)
                .hint("Make the comp smaller, or its Blurs and Glows: learners' computers render it too.")
        })
    };
    let start = tried(&start_of(p)?)?;
    let answer = tried(&solved)?;
    let mut troubles = Vec::new();
    let mut say = |at: String, text: String, hint: &str| troubles.push(Trouble::new(at, text, Some(hint)));
    let rows = |v: &Json| v["checks"].as_array().cloned().unwrap_or_default();
    for (i, (a, b)) in rows(&start).iter().zip(&rows(&answer)).enumerate() {
        let (at, label) = (format!("plan.checks[{i}]"), a["label"].as_str().unwrap_or_default());
        let why = |r: &Json| r["hint"].as_str().unwrap_or_default().to_owned();
        if b["value"].is_null() || a["value"].is_null() {
            let why = if b["value"].is_null() { why(b) } else { why(a) };
            say(at, format!("{label:?} can't be measured. {why}"), "Look at another node, or mend the comp.");
        } else if b["pass"] != json!(true) {
            say(at, format!("The answer doesn't pass {label:?}."), "Widen the check, or change the answer.");
        }
    }
    if start["done"] == json!(true) {
        let hint = "Change the start, or add a check that only a finished picture passes.";
        say("plan.checks".into(), "The start already passes every check.".into(), hint);
    }
    if troubles.is_empty() && p.steps.len() > 1 {
        for (i, s) in p.steps.iter().enumerate() {
            if tried(&answer_of(p, Some(i))?)?["done"] == json!(true) {
                troubles.push(Trouble::new(
                    format!("plan.solution[{i}]"),
                    format!("The checks pass without setting {}.{}.", s.node, s.param),
                    Some("Take that step out of the answer, or add a check it matters to."),
                ));
            }
        }
    }
    Ok(Proof { start, answer, troubles, took: begun.elapsed() })
}

/// A picture of the guide, at most `size` pixels on its longest side, as the
/// viewer would show it: a PNG in base64, with its size.
///
/// # Errors
/// When the lesson makes no such picture, or it can't be rendered.
pub fn picture(p: &Package, file: &str, size: u32) -> Result<Json> {
    let pic = p.pictures.iter().find(|x| x.file == file).ok_or_else(|| {
        ModelError::new(ErrorCode::UnknownId, format!("The lesson makes no picture {file}."))
            .hint(format!("It makes {}.", p.pictures.iter().map(|x| x.file.as_str()).collect::<Vec<_>>().join(", ")))
    })?;
    let comp = if pic.solved { answer_of(p, None)? } else { start_of(p)? };
    let node = comp.graph.nodes.iter().find(|(_, n)| n.name == pic.node).map(|(id, _)| *id);
    let node = node.ok_or_else(|| ModelError::new(ErrorCode::UnknownNode, format!("There is no {}.", pic.node)))?;
    let request = crate::request::Request::FrameThumbnail(crate::request::FrameThumbnail {
        node,
        port: None,
        frame: Some(p.plan.comp.frame as f64),
        size: Some(size),
        layer: None,
        display: None,
        view: None,
    });
    let out = Renderer::of_its_own().query(&comp, builtins(), &request)?;
    Ok(json!({ "file": file, "width": out["width"], "height": out["height"], "png": out["png"] }))
}
