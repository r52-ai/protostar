// SPDX-License-Identifier: MIT OR Apache-2.0
//! Lessons being made. A draft is what the creator's fields hold: it may be
//! unfinished, is private to this machine, and becomes a lesson file only
//! through the same reading and proof as anyone else's.

use std::path::PathBuf;

use protostar_graph::{Comp, ErrorCode, ModelError, Plain, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json, json};

use super::capture::capture;
use super::guide::{Guide, Idea, Shown};
use super::package::{
    FORMAT, FORMAT_VERSION, MAX_BYTES, Package, Trouble, Version, builtins, is_lesson_id, new_id, refusal,
};
use super::{KEPT, LessonLibrary, err, now, read_kept, write_kept};
use crate::lessons::Lesson;

/// A lesson being made. Every field may be missing or empty until export.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Draft {
    /// The lesson's id, the same through every edition; made when the draft
    /// is first saved.
    pub id: String,
    /// The edition, such as 1.0.0.
    pub version: String,
    pub title: String,
    /// What the learner will do, in a sentence.
    pub summary: String,
    pub author: String,
    /// Such as CC-BY-4.0.
    pub license: String,
    /// Where it comes from, and what was changed.
    pub credits: String,
    pub minutes: u32,
    pub category: String,
    pub difficulty: String,
    /// The language it is written in, such as en.
    pub language: String,
    pub tags: Vec<String>,
    /// The ids of lessons to do first.
    pub after: Vec<String>,
    pub ideas: Vec<DraftIdea>,
    pub task: String,
    pub hints: Vec<String>,
    /// A question to think about afterwards.
    pub question: String,
    /// What the same thing is called in other apps.
    pub others: String,
    /// The start, as lesson.capture gives it.
    pub comp: Option<Json>,
    pub answer: Vec<DraftStep>,
    pub checks: Vec<DraftCheck>,
    pub pictures: Vec<DraftPicture>,
    pub based_on: Option<DraftBase>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct DraftIdea {
    pub title: String,
    pub text: String,
    /// The pictures shown under it.
    pub pictures: Vec<DraftShown>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct DraftShown {
    pub file: String,
    pub caption: String,
}

/// A setting the answer changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DraftStep {
    pub node: String,
    pub param: String,
    pub value: Plain,
}

/// A measure of the learner's picture.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct DraftCheck {
    pub label: String,
    pub node: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<i64>,
    /// Left, top, right and bottom, from the picture's top left.
    #[serde(rename = "box")]
    pub area: [u32; 4],
    /// How far from the answer it may be, on average.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub within: Option<f64>,
    /// Or what its mean red, green and blue may be.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<[f64; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<[f64; 3]>,
    /// What to say when it fails.
    pub hint: String,
}

/// A picture the guide can show, rendered from the start or the answer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct DraftPicture {
    pub file: String,
    pub node: String,
    pub solved: bool,
}

/// The lesson a draft was made from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct DraftBase {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub author: String,
    pub license: String,
}

/// A template to begin from: a small lesson that works.
#[derive(Debug)]
pub struct Template {
    pub id: &'static str,
    pub label: &'static str,
    /// What it practises.
    pub about: &'static str,
    text: &'static str,
}

/// What Create lesson offers.
pub const TEMPLATES: [Template; 3] = [
    Template {
        id: "neon-glow",
        label: "Light spilling from a sign",
        about: "Noise, Text, Merge and Glow: how bright, and how far.",
        text: include_str!("../../../../lessons/templates/neon-glow.pslesson"),
    },
    Template {
        id: "match-a-colour",
        label: "Matching one colour to another",
        about: "Constant, Shape, Merge and Grade: make a patch belong.",
        text: include_str!("../../../../lessons/templates/match-a-colour.pslesson"),
    },
    Template {
        id: "soft-shadow",
        label: "A shadow that sits on the ground",
        about: "Shape, Blur and Merge: soft edges say how far away.",
        text: include_str!("../../../../lessons/templates/soft-shadow.pslesson"),
    },
];

impl Template {
    /// The template as a lesson.
    ///
    /// # Errors
    /// Never: a test reads and proves each.
    pub fn package(&self) -> Result<Package> {
        Package::read(self.text.as_bytes()).map_err(|t| refusal("The template", &t))
    }
}

/// Whether a licence lets others change the work and share it.
#[must_use]
pub fn may_remix(license: &str) -> bool {
    let l = license.to_lowercase().replace(['_', ' '], "-");
    !["-nd", "noderiv", "no-deriv", "all-rights-reserved", "proprietary"].iter().any(|no| l.contains(no))
}

impl Draft {
    /// The lesson file this draft makes, sound or not.
    #[must_use]
    pub fn json(&self) -> Json {
        let guide = Guide {
            title: self.title.trim().to_owned(),
            intro: self.summary.trim().to_owned(),
            ideas: self
                .ideas
                .iter()
                .map(|i| Idea {
                    title: i.title.trim().to_owned(),
                    text: i.text.trim().to_owned(),
                    pictures: i
                        .pictures
                        .iter()
                        .map(|p| Shown { file: p.file.clone(), caption: p.caption.clone() })
                        .collect(),
                })
                .collect(),
            task: self.task.trim().to_owned(),
            others: self.others.trim().to_owned(),
            question: self.question.trim().to_owned(),
        };
        let mut about = Map::new();
        for (k, v) in [("category", &self.category), ("difficulty", &self.difficulty), ("language", &self.language)] {
            if !v.trim().is_empty() {
                about.insert(k.into(), json!(v.trim()));
            }
        }
        if !self.tags.is_empty() {
            about.insert("tags".into(), json!(self.tags));
        }
        if let Some(p) = self.pictures.iter().rfind(|p| p.solved).or(self.pictures.last()) {
            about.insert("preview".into(), json!(p.file));
        }
        about.insert("app".into(), json!(env!("CARGO_PKG_VERSION")));
        if let Some(b) = &self.based_on {
            about.insert("based_on".into(), json!(b));
        }
        let mut comp = Map::new();
        comp.insert("label".into(), json!(self.title.trim()));
        comp.insert("summary".into(), json!(self.summary.trim()));
        comp.extend(self.comp.as_ref().and_then(Json::as_object).cloned().unwrap_or_default());
        let step = |s: &DraftStep| json!({ "cmd": "param.set", "node": s.node, "param": s.param, "value": s.value });
        json!({
            "format": FORMAT,
            "format_version": FORMAT_VERSION,
            "id": self.id,
            "version": self.version,
            "author": self.author.trim(),
            "license": self.license.trim(),
            "credits": self.credits.trim(),
            "about": about,
            "guide": guide.markdown(),
            "plan": {
                "minutes": self.minutes,
                "after": self.after,
                "comp": comp,
                "task": self.task.trim(),
                "hints": self.hints.iter().map(|h| h.trim()).filter(|h| !h.is_empty()).collect::<Vec<_>>(),
                "checks": self.checks,
                "solution": self.answer.iter().map(step).collect::<Vec<_>>(),
                "pictures": self.pictures,
            },
        })
    }

    /// The bytes of the file.
    #[must_use]
    pub fn bytes(&self) -> Vec<u8> {
        let mut text = serde_json::to_string_pretty(&self.json()).unwrap_or_default();
        text.push('\n');
        text.into_bytes()
    }

    /// What the author has still to give, in their words, by field.
    #[must_use]
    pub fn lacks(&self) -> Vec<Trouble> {
        let mut out = Vec::new();
        let mut want = |at: &str, missing: bool, text: &str| {
            if missing {
                out.push(Trouble::new(at, text, None));
            }
        };
        let empty = |s: &str| s.trim().is_empty();
        want("title", empty(&self.title), "Give the lesson a title.");
        want("summary", empty(&self.summary), "Say in a sentence what the learner will do.");
        want("author", empty(&self.author), "Say who made it: your name, or the name you go by.");
        want("minutes", self.minutes == 0, "Say about how many minutes it takes.");
        want("license", empty(&self.license), "Choose a licence: it says what others may do with it.");
        want("credits", empty(&self.credits), "Say where it comes from. If all of it is yours, say that.");
        want("comp", self.comp.is_none(), "Capture the comp the learner starts with.");
        want("ideas", self.ideas.is_empty(), "Explain an idea.");
        for (i, idea) in self.ideas.iter().enumerate() {
            want(&format!("ideas[{i}].title"), empty(&idea.title), "Give the idea a heading.");
            want(&format!("ideas[{i}].text"), empty(&idea.text), "Explain the idea in a few sentences.");
        }
        want("task", empty(&self.task), "Say what the learner is to do.");
        want("hints", self.hints.iter().all(|h| empty(h)), "Write a hint for a learner who is stuck.");
        want("question", empty(&self.question), "Ask something to think about afterwards.");
        want("answer", self.comp.is_some() && self.answer.is_empty(), "Record the answer: do the task yourself.");
        want("checks", self.checks.is_empty(), "Draw a picture check, so ProtoStar can tell when it is done.");
        for (i, c) in self.checks.iter().enumerate() {
            want(&format!("checks[{i}].label"), empty(&c.label), "Say in words what the check looks for.");
            want(&format!("checks[{i}].hint"), empty(&c.hint), "Say what to look at when the check fails.");
        }
        out
    }

    /// The lesson this draft makes.
    ///
    /// # Errors
    /// What it lacks, or else what is wrong with it.
    pub fn package(&self) -> std::result::Result<Package, Vec<Trouble>> {
        let lacks = self.lacks();
        if !lacks.is_empty() {
            return Err(lacks);
        }
        Package::read(&self.bytes())
    }

    /// The draft that makes `p`.
    #[must_use]
    pub fn of(p: &Package) -> Self {
        let raw: Json = serde_json::from_slice(&p.bytes).unwrap_or_default();
        let mut comp = raw["plan"]["comp"].as_object().cloned().unwrap_or_default();
        comp.retain(|k, _| k != "label" && k != "summary");
        let a = &p.about;
        let text = |s: &Option<String>| s.clone().unwrap_or_default();
        Self {
            id: p.id.clone(),
            version: p.version.to_string(),
            title: p.title().to_owned(),
            summary: p.plan.comp.summary.clone(),
            author: p.author.clone(),
            license: p.license.clone(),
            credits: p.credits.clone(),
            minutes: p.plan.minutes,
            category: text(&a.category),
            difficulty: text(&a.difficulty),
            language: text(&a.language),
            tags: a.tags.clone(),
            after: p.plan.after.clone(),
            ideas: p
                .guide
                .ideas
                .iter()
                .map(|i| DraftIdea {
                    title: i.title.clone(),
                    text: i.text.clone(),
                    pictures: i
                        .pictures
                        .iter()
                        .map(|s| DraftShown { file: s.file.clone(), caption: s.caption.clone() })
                        .collect(),
                })
                .collect(),
            task: p.plan.task.clone(),
            hints: p.plan.hints.clone(),
            question: p.guide.question.clone(),
            others: p.guide.others.clone(),
            comp: Some(Json::Object(comp)),
            answer: p
                .steps
                .iter()
                .map(|s| DraftStep { node: s.node.clone(), param: s.param.clone(), value: s.value.clone() })
                .collect(),
            checks: serde_json::from_value(raw["plan"]["checks"].clone()).unwrap_or_default(),
            pictures: serde_json::from_value(raw["plan"]["pictures"].clone()).unwrap_or_default(),
            based_on: a.based_on.as_ref().map(|b| DraftBase {
                id: b.id.clone(),
                version: b.version.clone(),
                author: b.author.clone(),
                license: b.license.clone(),
            }),
        }
    }

    /// A new lesson from a template: the words are there to write over, and
    /// nothing says it was anyone else's.
    ///
    /// # Errors
    /// As [`Template::package`].
    pub fn from_template(t: &Template) -> Result<Self> {
        let mut d = Self::of(&t.package()?);
        d.begin();
        d.credits = "Made from one of ProtoStar's templates.".into();
        d.based_on = None;
        Ok(d)
    }

    /// A lesson of one's own made from an installed one.
    ///
    /// # Errors
    /// When its licence doesn't let others change it.
    pub fn remix(p: &Package) -> Result<Self> {
        if !may_remix(&p.license) {
            let why = format!("{} is shared as {}, which doesn't let others change it.", p.title(), p.license);
            return Err(err(ErrorCode::NotAllowed, why).hint("Ask its author, or make one of your own."));
        }
        let mut d = Self::of(p);
        d.begin();
        d.credits = credit(p.title(), &p.author, Some(&p.version.to_string()), &p.license, &p.credits);
        d.based_on = Some(DraftBase {
            id: p.id.clone(),
            version: Some(p.version.to_string()),
            author: p.author.clone(),
            license: p.license.clone(),
        });
        Ok(d)
    }

    /// A lesson of one's own made from a built-in one, as far as a lesson
    /// file can hold it.
    ///
    /// # Errors
    /// What its comp has that a lesson file can't hold.
    pub fn remix_built_in(l: &Lesson) -> std::result::Result<Self, Vec<Trouble>> {
        let broken = |e: ModelError| vec![Trouble::new("comp", e.message, e.hint.as_deref())];
        let mut comp = Comp::new();
        let p = l.build(builtins(), &mut comp).map_err(broken)?;
        let taken = capture(&comp, p.comp.frame as f64)?;
        let (ideas, question) = read_book(l.markdown);
        // Only settings with plain values make it over.
        let answer = p.solution.iter().filter(|r| r["cmd"] == json!("param.set")).filter_map(|r| {
            Some(DraftStep {
                node: r["node"].as_str()?.to_owned(),
                param: r["param"].as_str()?.to_owned(),
                value: serde_json::from_value(r["value"].clone()).ok()?,
            })
        });
        let checks = p.checks.iter().map(|c| DraftCheck {
            label: c.label.clone(),
            node: c.node.clone(),
            frame: c.frame,
            area: c.area.map(|x| u32::try_from(x).unwrap_or_default()),
            within: c.within,
            min: c.min,
            max: c.max,
            hint: c.hint.clone(),
        });
        let mut d = Self {
            title: p.comp.label.clone(),
            summary: p.comp.summary.clone(),
            license: "CC-BY-4.0".into(),
            credits: credit(&p.comp.label, "ProtoStar contributors", None, "CC-BY-4.0", ""),
            minutes: p.minutes,
            category: "fundamentals".into(),
            language: "en".into(),
            after: p.after.clone(),
            ideas,
            task: p.task.clone(),
            hints: p.hints.clone(),
            question,
            comp: Some(taken.comp),
            answer: answer.collect(),
            checks: checks.collect(),
            based_on: Some(DraftBase {
                id: l.id.to_owned(),
                version: None,
                author: "ProtoStar contributors".into(),
                license: "CC-BY-4.0".into(),
            }),
            ..Self::default()
        };
        d.begin();
        Ok(d)
    }

    /// Follows a node's new name through all that names it: the answer, the
    /// checks, the pictures, and the text where it is in backticks.
    pub fn rename(&mut self, from: &str, to: &str) {
        let (old, new) = (format!("`{from}`"), format!("`{to}`"));
        let swap = |name: &mut String| {
            if name == from {
                to.clone_into(name);
            }
        };
        self.answer.iter_mut().for_each(|s| swap(&mut s.node));
        self.checks.iter_mut().for_each(|c| swap(&mut c.node));
        self.pictures.iter_mut().for_each(|p| swap(&mut p.node));
        let texts = [&mut self.task, &mut self.question, &mut self.others];
        let texts = texts.into_iter().chain(&mut self.hints);
        let texts = texts.chain(self.ideas.iter_mut().map(|i| &mut i.text));
        for t in texts.chain(self.checks.iter_mut().map(|c| &mut c.hint)) {
            *t = t.replace(&old, &new);
        }
    }

    /// The names of the nodes its start has.
    #[must_use]
    pub fn nodes(&self) -> Vec<String> {
        let nodes = self.comp.as_ref().and_then(|c| c["nodes"].as_array());
        nodes.into_iter().flatten().filter_map(|n| n["name"].as_str().map(str::to_owned)).collect()
    }

    /// A copy of a draft, as a lesson of its own.
    #[must_use]
    pub fn copy(&self) -> Self {
        let mut d = self.clone();
        d.id = new_id();
        d.version = Version::FIRST.to_string();
        d.title = format!("{} copy", self.title.trim());
        d
    }

    /// Makes it a new lesson, with an author to be named.
    fn begin(&mut self) {
        self.id = new_id();
        self.version = Version::FIRST.to_string();
        self.author.clear();
    }
}

fn credit(title: &str, author: &str, version: Option<&str>, license: &str, more: &str) -> String {
    let edition = version.map(|v| format!(", edition {v}")).unwrap_or_default();
    let own = format!("Adapted from {title}, {author}{edition}, {license}. Changes: ");
    let own = format!("{own}the guide and the exercise.");
    let all = if more.trim().is_empty() { own } else { format!("{own}\n{}", more.trim()) };
    all.chars().take(1000).collect()
}

/// The ideas and the question of a built-in lesson's text, without what a
/// lesson file can't hold: links, tables, code and the book's pictures.
fn read_book(markdown: &str) -> (Vec<DraftIdea>, String) {
    let (mut ideas, mut question): (Vec<DraftIdea>, String) = (Vec::new(), String::new());
    let (mut part, mut fenced) = ("", false);
    for line in markdown.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced || line.trim_start().starts_with(['|', '>']) || line.trim_start().starts_with("![") {
            continue;
        }
        if let Some(h) = line.strip_prefix("## ") {
            part = ["{#ideas}", "{#check}"].into_iter().find(|a| h.contains(a)).unwrap_or("");
            continue;
        }
        if let Some(h) = line.strip_prefix("### ") {
            if part == "{#ideas}" {
                let title = h.split(" {#").next().unwrap_or(h).trim();
                ideas.push(DraftIdea { title: unlinked(title), ..DraftIdea::default() });
            }
            continue;
        }
        let to = match (part, ideas.last_mut()) {
            ("{#ideas}", Some(i)) => &mut i.text,
            ("{#check}", _) => &mut question,
            _ => continue,
        };
        to.push_str(&unlinked(line));
        to.push('\n');
    }
    for i in &mut ideas {
        i.text = i.text.trim().to_owned();
    }
    ideas.retain(|i| !i.text.is_empty());
    ideas.truncate(12);
    (ideas, question.trim().to_owned())
}

/// A line with its links' words and not where they go.
fn unlinked(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        let Some((words, after)) = rest[open + 1..].split_once("](") else { break };
        let Some((_, after)) = after.split_once(')') else { break };
        out.push_str(&rest[..open]);
        out.push_str(words);
        rest = after;
    }
    out + rest
}

/// An edition a draft was exported as.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exported {
    pub version: String,
    pub digest: String,
    pub at: u64,
}

/// A draft as it is kept.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Kept {
    #[serde(default)]
    format: u32,
    /// One more at each save.
    pub revision: u64,
    /// When it was saved, in seconds since 1970.
    pub saved: u64,
    #[serde(default)]
    pub exported: Vec<Exported>,
    pub draft: Draft,
}

impl Kept {
    #[must_use]
    pub fn json(&self) -> Json {
        json!({ "revision": self.revision, "saved": self.saved, "exported": self.exported, "draft": self.draft })
    }

    /// Its row in a list of drafts.
    #[must_use]
    pub fn row(&self) -> Json {
        let d = &self.draft;
        json!({
            "id": d.id, "version": d.version, "label": d.title, "summary": d.summary, "revision": self.revision,
            "saved": self.saved, "exported": self.exported.iter().map(|e| &e.version).collect::<Vec<_>>(),
        })
    }
}

impl LessonLibrary {
    pub(super) fn draft_path(&self, id: &str) -> Option<PathBuf> {
        // The id names a file: nothing but an id may.
        let folder = self.folder()?;
        is_lesson_id(id).then(|| folder.join("drafts").join(format!("{id}.json")))
    }

    /// The drafts on this machine, the latest first.
    #[must_use]
    pub fn drafts(&self) -> Vec<Kept> {
        let Some(folder) = self.folder() else { return Vec::new() };
        let mut out: Vec<Kept> = std::fs::read_dir(folder.join("drafts"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| self.draft(e.path().file_stem()?.to_str()?).ok())
            .collect();
        out.sort_by_key(|k| (std::cmp::Reverse(k.saved), k.draft.id.clone()));
        out
    }

    /// The draft of the lesson `id`.
    ///
    /// # Errors
    /// When there is none, or it doesn't read.
    pub fn draft(&self, id: &str) -> Result<Kept> {
        let none = || {
            err(ErrorCode::UnknownId, format!("There is no draft called {id}.")).hint("lesson.draft_list lists them.")
        };
        let path = self.draft_path(id).filter(|p| p.is_file()).ok_or_else(none)?;
        let kept: Kept = read_kept(&path);
        if kept.draft.id != id {
            let why = format!("The draft in {} is damaged.", path.display());
            return Err(err(ErrorCode::IoError, why).hint("The copy before it may be beside it, ending in .bak."));
        }
        Ok(kept)
    }

    /// Keeps a draft. `revision` is the one the caller last saw, none for a
    /// new draft. Changing what was exported makes it the next edition.
    ///
    /// # Errors
    /// When it was saved from elsewhere meanwhile, or can't be written.
    pub fn save_draft(&self, mut draft: Draft, revision: Option<u64>) -> Result<Kept> {
        if draft.id.is_empty() {
            draft.id = new_id();
        }
        if draft.version.is_empty() {
            draft.version = Version::FIRST.to_string();
        }
        let folder = self.home()?;
        let path = self
            .draft_path(&draft.id)
            .ok_or_else(|| err(ErrorCode::InvalidValue, format!("{:?} isn't a lesson's id.", draft.id)))?;
        if serde_json::to_vec(&draft).map_or(usize::MAX, |b| b.len()) > MAX_BYTES {
            return Err(err(ErrorCode::InvalidValue, "The draft is over 1 MiB, more than a lesson can hold."));
        }
        let _writing = Self::writing(folder)?;
        let before = self.draft(&draft.id).ok();
        match (&before, revision) {
            (Some(b), Some(r)) if b.revision == r => {}
            (None, None | Some(0)) => {}
            (Some(b), r) => {
                let why = match r {
                    Some(r) => format!("The draft was saved from elsewhere: it is at {}, not {r}.", b.revision),
                    None => "There is a draft of this lesson already.".to_owned(),
                };
                return Err(err(ErrorCode::StaleRev, why).hint("Get it again before changing it."));
            }
            (None, Some(_)) => {
                return Err(err(ErrorCode::UnknownId, "The draft was removed meanwhile.")
                    .hint("Save it without a revision to keep it after all."));
            }
        }
        let mut kept = before.unwrap_or_default();
        if kept.revision > 0 && kept.draft == draft {
            return Ok(kept);
        }
        if let Some(e) = kept.exported.iter().find(|e| e.version == draft.version)
            && e.digest != super::sha256::hex(&draft.bytes())
        {
            let last = kept.exported.iter().filter_map(|e| e.version.parse::<Version>().ok()).max();
            draft.version = last.unwrap_or(Version::FIRST).next().to_string();
        }
        kept.format = KEPT;
        kept.revision += 1;
        kept.saved = now();
        kept.draft = draft;
        write_kept(&path, &kept)?;
        Ok(kept)
    }

    /// Notes that a draft was exported.
    ///
    /// # Errors
    /// When it can't be written.
    pub(crate) fn exported(&self, p: &Package) -> Result<()> {
        let Some(path) = self.draft_path(&p.id).filter(|d| d.is_file()) else { return Ok(()) };
        let _writing = Self::writing(self.home()?)?;
        let mut kept = self.draft(&p.id)?;
        let version = p.version.to_string();
        kept.exported.retain(|e| e.version != version);
        kept.exported.push(Exported { version, digest: p.digest.clone(), at: now() });
        write_kept(&path, &kept)
    }

    /// Removes a draft. Files exported from it stay.
    ///
    /// # Errors
    /// When there is none, or it changed since the caller saw it.
    pub fn remove_draft(&self, id: &str, revision: Option<u64>) -> Result<()> {
        let folder = self.home()?;
        let _writing = Self::writing(folder)?;
        let path = self.draft_path(id).filter(|p| p.is_file()).ok_or_else(|| {
            err(ErrorCode::UnknownId, format!("There is no draft called {id}.")).hint("lesson.draft_list lists them.")
        })?;
        if let (Some(r), Ok(k)) = (revision, self.draft(id))
            && k.revision != r
        {
            return Err(err(ErrorCode::StaleRev, "The draft was changed since.").hint("Look at it again first."));
        }
        std::fs::remove_file(&path)
            .map_err(|e| err(ErrorCode::IoError, format!("Can't remove {}: {e}.", path.display())))?;
        let _ = std::fs::remove_file(protostar_graph::file::bak_path(&path));
        Ok(())
    }
}
