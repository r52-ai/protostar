// SPDX-License-Identifier: MIT OR Apache-2.0
//! The `lesson.*` requests over a session's lesson library and the lesson it
//! has open (lesson-library.md, ADR 0063).

use std::io::Read as _;
use std::path::Path;

use protostar_engine::Stop;
use protostar_graph::{Comp, ErrorCode, ModelError, Registry, Result};
use serde_json::{Value as Json, json};

use crate::library::capture::{answer, capture};
use crate::library::draft::{DraftStep, TEMPLATES};
use crate::library::package::{MAX_BYTES, exercise, refusal};
use crate::library::{Draft, Edition, LessonLibrary, Origin, Package, Trouble, Version, proof};
use crate::render::Renderer;
use crate::request::{LessonDraftNew, LessonValidate, Request};

/// What a lesson's picture is at most, and is when its size isn't given.
const PICTURE: u32 = 640;

/// A session's lessons.
#[derive(Clone, Debug, Default)]
pub(crate) struct Learning {
    pub library: LessonLibrary,
    /// The open lesson. An update or a removal leaves it as it is.
    pub open: Option<Edition>,
    /// It is a draft its author is trying: nothing of it is remembered.
    pub trial: bool,
    /// Ends a test in progress.
    pub stop: Stop,
}

fn err(code: ErrorCode, message: impl Into<String>) -> ModelError {
    ModelError::new(code, message)
}

fn jsons(troubles: &[Trouble]) -> Json {
    troubles.iter().map(Trouble::json).collect()
}

/// A lesson file's bytes, however long the file says it is.
fn read_file(path: &str) -> Result<Vec<u8>> {
    let p = Path::new(path);
    if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pslesson")) {
        return Err(err(ErrorCode::InvalidValue, "A lesson file's name ends in .pslesson."));
    }
    let io = |e: std::io::Error| err(ErrorCode::IoError, format!("Can't read {}: {e}.", p.display()));
    let file = std::fs::File::open(p).map_err(io)?;
    if !file.metadata().map_err(io)?.is_file() {
        return Err(err(ErrorCode::IoError, format!("{} isn't a file.", p.display())));
    }
    let mut bytes = Vec::new();
    // One more than it may be, so that too long shows as too long.
    file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(io)?;
    Ok(bytes)
}

impl Learning {
    /// The same for another thread, with a stop of its own.
    pub fn reader(&self) -> Self {
        Self { stop: Stop::new(), ..self.clone() }
    }

    /// A lesson in the library: built in, or installed.
    pub fn find(&self, id: &str, edition: Option<&str>) -> Result<Edition> {
        match crate::lessons::find(id) {
            Ok(_) if edition.is_some() => {
                Err(err(ErrorCode::UnknownId, format!("{id} comes with ProtoStar and has no editions.")))
            }
            Ok(l) => Ok(Edition::BuiltIn(l)),
            Err(_) => self.library.find(id, edition).map(Edition::Installed),
        }
    }

    /// The same, but the open lesson as it is open.
    fn at_hand(&self, id: &str, edition: Option<&str>) -> Result<Edition> {
        let is = |l: &&Edition| {
            let p = l.package();
            l.id() == id && edition.is_none_or(|e| p.is_some_and(|p| p.digest == e || p.version.to_string() == e))
        };
        match self.open.as_ref().filter(is) {
            Some(l) => Ok(l.clone()),
            None => self.find(id, edition),
        }
    }

    /// `guide.get` of a lesson.
    pub fn guide(&self, id: &str) -> Result<Json> {
        let l = self.at_hand(id, None)?;
        let mut out = json!({ "of": l.id(), "kind": "lesson", "markdown": l.markdown() });
        if let Some(p) = l.package() {
            out["origin"] = json!("installed");
            out["version"] = json!(p.version.to_string());
            out["digest"] = json!(p.digest);
        }
        Ok(out)
    }

    /// Keeps the tick of an open lesson whose checks have passed. A library
    /// that can't be written doesn't fail the check.
    pub fn checked(&self, id: &str, found: &Json) {
        if let Some(l) = self.open.as_ref().filter(|l| l.id() == id && !self.trial)
            && found["done"] == json!(true)
        {
            let _ = self.library.note(l, None, None, true);
        }
    }

    /// Answers a query about lessons; `None` for any other.
    pub fn query(&self, comp: &Comp, reg: &Registry, render: &Renderer, req: &Request) -> Option<Result<Json>> {
        Some(match req {
            Request::LessonList(_) => Ok(crate::lessons::list(&self.library)),
            Request::LessonCheck(a) => {
                self.at_hand(&a.id, a.version.as_deref()).and_then(|l| crate::lessons::check(&l, comp, reg, render))
            }
            Request::LessonPicture(a) => self.at_hand(&a.id, a.version.as_deref()).and_then(|l| match l.package() {
                Some(p) => proof::picture(p, &a.file, a.size.unwrap_or(PICTURE).clamp(16, 1920)),
                None => Err(err(ErrorCode::InvalidValue, "A built-in lesson's pictures come with the app.")),
            }),
            Request::LessonProgress(_) => Ok(json!(self.library.progress().lessons)),
            Request::LessonInspect(a) => read_file(&a.path).map(|bytes| match Package::read(&bytes) {
                Ok(p) => self.seen(&p),
                Err(found) => json!({ "ok": false, "troubles": jsons(&found) }),
            }),
            Request::LessonValidate(a) => self.validate(a),
            Request::LessonMeasure(a) => measured(&a.lesson, reg, render),
            Request::LessonCapture(a) => Ok(taken(comp, a.frame, a.start.as_ref())),
            Request::LessonDraftList(_) => Ok(json!({
                "drafts": self.library.drafts().iter().map(|k| k.row()).collect::<Vec<_>>(),
                "templates": TEMPLATES
                    .iter()
                    .map(|t| json!({ "id": t.id, "label": t.label, "about": t.about }))
                    .collect::<Vec<_>>(),
            })),
            Request::LessonDraftGet(a) => self.library.draft(&a.id).map(|k| {
                let mut out = k.json();
                out["lacks"] = jsons(&k.draft.lacks());
                out
            }),
            _ => return None,
        })
    }

    /// What a sound file is, and how it stands to what is installed.
    fn seen(&self, p: &Package) -> Json {
        let all = self.library.catalogue();
        let version = p.version.to_string();
        let here = all.find(&p.id).map(|i| {
            let now = i.package.version;
            let taken = i.editions.iter().any(|e| e.version == version && e.digest != p.digest);
            let how = match () {
                () if i.package.digest == p.digest => "same",
                () if taken => "conflict",
                () if p.version > now => "newer",
                () => "older",
            };
            json!({
                "version": now.to_string(), "this_is": how, "author": i.package.author, "license": i.package.license,
            })
        });
        json!({ "ok": true, "lesson": p.summary(), "installed": here, "troubles": [] })
    }

    fn validate(&self, a: &LessonValidate) -> Result<Json> {
        let given = [a.path.is_some(), a.draft.is_some(), a.lesson.is_some()].into_iter().filter(|x| *x).count();
        if given != 1 {
            return Err(err(ErrorCode::InvalidValue, "lesson.validate takes one of path, draft and lesson."));
        }
        let read = match (&a.path, &a.draft, &a.lesson) {
            (Some(path), _, _) => Package::read(&read_file(path)?),
            (_, Some(id), _) => self.library.draft(id)?.draft.package(),
            (_, _, Some(d)) => d.package(),
            _ => unreachable!("one is given"),
        };
        let p = match read {
            Ok(p) => p,
            Err(found) => return Ok(json!({ "ok": false, "troubles": jsons(&found) })),
        };
        let mut out = self.seen(&p);
        let proof = self.prove(&p)?;
        for k in ["ok", "start", "answer", "troubles", "seconds"] {
            out[k] = proof[k].clone();
        }
        if a.pictures {
            let mut made = Vec::new();
            for x in &p.pictures {
                if self.stop.is_stopped() {
                    return Err(err(ErrorCode::RenderError, "The test was stopped."));
                }
                let mut pic = proof::picture(&p, &x.file, PICTURE)?;
                pic["solved"] = json!(x.solved);
                made.push(pic);
            }
            out["pictures"] = json!(made);
        }
        Ok(out)
    }

    /// The proof of a lesson: the one made before of the same bytes, if it
    /// held.
    fn prove(&self, p: &Package) -> Result<Json> {
        if let Some(before) = self.library.proof_of(&p.digest) {
            return Ok(before);
        }
        let found = proof::prove(p, &self.stop)?;
        let out = found.json();
        if found.holds() {
            self.library.proved(&p.digest, &out);
        }
        Ok(out)
    }

    /// A lesson whose proof holds, or why not.
    fn sound(&self, what: &str, read: std::result::Result<Package, Vec<Trouble>>) -> Result<Package> {
        let p = read.map_err(|t| refusal(what, &t))?;
        let found = self.prove(&p)?;
        if found["ok"] != json!(true) {
            let t = &found["troubles"][0];
            let text = t["message"].as_str().unwrap_or("Its checks don't hold.");
            let mut e = err(ErrorCode::InvalidValue, format!("{what} can't be used. {text}"));
            e.path = t["at"].as_str().map(str::to_owned);
            e.hint = t["hint"].as_str().map(str::to_owned);
            return Err(e);
        }
        Ok(p)
    }

    /// Answers a call about lessons that leaves the comp alone; `None` for
    /// any other.
    pub fn call(&mut self, comp: &Comp, reg: &Registry, req: &Request) -> Option<Result<Json>> {
        self.stop = Stop::new();
        Some(match req {
            Request::LessonResume(a) => self.find(&a.id, a.version.as_deref()).and_then(|l| {
                let out = l.opened(&l.plan()?);
                (self.open, self.trial) = (Some(l), false);
                Ok(json!({ "lesson": out }))
            }),
            Request::LessonNote(_) if self.trial => Ok(json!({})),
            Request::LessonNote(a) => match &self.open {
                Some(l) => self.library.note(l, a.page, a.hints, false).map(|r| json!(r)),
                None => Err(err(ErrorCode::InvalidValue, "No lesson is open.").hint("lesson.open opens one.")),
            },
            Request::LessonInstall(a) => read_file(&a.path).and_then(|bytes| {
                let p = self.sound("The lesson", Package::read(&bytes))?;
                if p.digest != a.digest {
                    return Err(err(ErrorCode::StaleRev, "The file isn't the one that was reviewed.")
                        .hint("It has changed since. Review it again with lesson.validate."));
                }
                let name = Path::new(&a.path).file_name().map(|n| n.to_string_lossy().into_owned());
                let origin = Origin { kind: "file".into(), name: name.unwrap_or_default(), publisher: None };
                self.library.install(&p, a.replaces.as_deref(), origin).map(|c| c.json())
            }),
            Request::LessonActivate(a) => self.library.activate(&a.id, &a.version, &a.replaces).map(|c| c.json()),
            Request::LessonRemove(a) => self.library.remove(&a.id, a.version.as_deref()).map(|c| c.json()),
            Request::LessonForget(a) => self.library.forget(&a.id).map(|had| json!({ "id": a.id, "had": had })),
            Request::LessonRefresh(_) => {
                let c = self.library.refresh();
                let broken = c.broken.iter().map(|b| json!({ "id": b.id, "version": b.version, "why": b.why }));
                Ok(json!({
                    "generation": c.generation, "installed": c.installed.len(),
                    "broken": broken.collect::<Vec<_>>(), "trouble": c.trouble,
                }))
            }
            Request::LessonDraftNew(a) => self.begin(a, comp, reg).map(|d| json!({ "draft": d })),
            Request::LessonDraftSave(a) => self.library.save_draft((*a.draft).clone(), a.revision).map(|k| k.json()),
            Request::LessonDraftRemove(a) => self.library.remove_draft(&a.id, a.revision).map(|()| json!({})),
            Request::LessonExport(a) => self.export(&a.id, &a.path, a.digest.as_deref()),
            _ => return None,
        })
    }

    /// `lesson.draft_new`.
    fn begin(&self, a: &LessonDraftNew, comp: &Comp, _reg: &Registry) -> Result<Draft> {
        let given = [a.template.is_some(), a.lesson.is_some(), a.draft.is_some(), a.comp];
        if given.into_iter().filter(|x| *x).count() > 1 {
            return Err(err(ErrorCode::InvalidValue, "A draft begins from one of template, lesson, draft and comp."));
        }
        if let Some(id) = &a.template {
            let t = TEMPLATES.iter().find(|t| t.id == id).ok_or_else(|| {
                let all = TEMPLATES.iter().map(|t| t.id).collect::<Vec<_>>().join(", ");
                err(ErrorCode::UnknownId, format!("There is no template called {id}."))
                    .hint(format!("There are {all}."))
            })?;
            return Draft::from_template(t);
        }
        if let Some(id) = &a.draft {
            return Ok(self.library.draft(id)?.draft.copy());
        }
        if let Some(id) = &a.lesson {
            return match self.find(id, None)? {
                Edition::BuiltIn(l) => Draft::remix_built_in(l)
                    .map_err(|t| refusal(&format!("{} uses what lesson files can't hold yet. It", l.id), &t)),
                Edition::Installed(p) if a.next_edition => self.next_edition(&p),
                Edition::Installed(p) => Draft::remix(&p),
            };
        }
        let mut d = Draft {
            id: crate::library::package::new_id(),
            version: Version::FIRST.to_string(),
            license: "CC-BY-4.0".into(),
            minutes: 10,
            language: "en".into(),
            ..Draft::default()
        };
        if a.comp {
            d.comp = Some(capture(comp, comp.settings.frames.first as f64).map_err(|t| refusal("The comp", &t))?.comp);
        }
        Ok(d)
    }

    /// The draft of an installed lesson's next edition, for who made it.
    fn next_edition(&self, p: &Package) -> Result<Draft> {
        if let Ok(k) = self.library.draft(&p.id) {
            return Ok(k.draft);
        }
        let all = self.library.catalogue();
        let own = all.find(&p.id).and_then(|i| i.held()).is_some_and(|h| h.origin.kind == "own");
        if !own {
            let why = format!("{} wasn't made on this machine.", p.title());
            return Err(err(ErrorCode::NotAllowed, why).hint("Remix it: that makes a lesson of your own, with credit."));
        }
        let mut d = Draft::of(p);
        d.version = p.version.next().to_string();
        Ok(d)
    }

    /// `lesson.export`.
    fn export(&self, id: &str, path: &str, digest: Option<&str>) -> Result<Json> {
        let to = Path::new(path);
        if !to.extension().is_some_and(|e| e.eq_ignore_ascii_case("pslesson")) {
            return Err(err(ErrorCode::InvalidValue, "A lesson file's name ends in .pslesson."));
        }
        let kept = self.library.draft(id)?;
        let p = self.sound("The draft", kept.draft.package())?;
        if digest.is_some_and(|d| d != p.digest) {
            return Err(err(ErrorCode::StaleRev, "The draft has changed since it was tested.").hint("Test it again."));
        }
        if let Some(e) = kept.exported.iter().find(|e| e.version == p.version.to_string() && e.digest != p.digest) {
            let why = format!("Edition {} was exported before with other contents.", e.version);
            return Err(err(ErrorCode::NameTaken, why).hint("Give this one a new version."));
        }
        protostar_graph::file::write_safely(to, &p.bytes, false)?;
        // What was written is what was proved.
        if read_file(path)? != *p.bytes {
            return Err(err(ErrorCode::IoError, format!("{path} wasn't written as it should be.")));
        }
        self.library.exported(&p)?;
        Ok(json!({ "path": path, "id": p.id, "version": p.version.to_string(), "digest": p.digest }))
    }
}

/// `lesson.measure`: with the session's own renderer, so it is quick; the
/// proof is what says a lesson is sound.
fn measured(d: &Draft, reg: &Registry, render: &Renderer) -> Result<Json> {
    let (content, steps) = exercise(d).map_err(|t| refusal("The draft's comp", &t))?;
    let solution: Vec<Json> = steps.iter().map(|s| s.request()).collect();
    let build = || -> Result<Comp> {
        let mut c = Comp::new();
        crate::examples::build_content("the draft", &content, reg, &mut c)?;
        Ok(c)
    };
    let (start, mut solved) = (build()?, build()?);
    crate::lessons::solve(&mut solved, reg, &solution)?;
    let checks = d.checks.iter().map(|c| crate::lessons::Check {
        label: c.label.clone(),
        node: c.node.clone(),
        frame: c.frame,
        area: c.area.map(|x| x as usize),
        within: c.within,
        min: c.min,
        max: c.max,
        hint: c.hint.clone(),
    });
    let plan = crate::lessons::Plan {
        minutes: 0,
        after: Vec::new(),
        checks: checks.collect(),
        comp: content,
        task: String::new(),
        hints: Vec::new(),
        solution,
        pictures: Vec::new(),
    };
    let mut look = |c: &Comp, node, frame| render.image(c, reg, node, "out", frame);
    let a = crate::lessons::measure(&d.id, &plan, &start, &solved, &mut look)?;
    let b = crate::lessons::measure(&d.id, &plan, &solved, &solved, &mut look)?;
    Ok(json!({ "start": a, "answer": b }))
}

/// `lesson.capture`.
fn taken(comp: &Comp, frame: Option<f64>, start: Option<&Json>) -> Json {
    let frame = frame.unwrap_or(comp.settings.frames.first as f64);
    let mut out = match capture(comp, frame) {
        Ok(c) => json!({ "ok": true, "comp": c.comp, "words": c.words, "left": c.left, "troubles": [] }),
        Err(t) => return json!({ "ok": false, "troubles": jsons(&t) }),
    };
    if let Some(s) = start {
        match answer(s, comp) {
            Ok(steps) => {
                let step =
                    |s: crate::library::package::Step| DraftStep { node: s.node, param: s.param, value: s.value };
                out["answer"] = json!(steps.into_iter().map(step).collect::<Vec<_>>());
            }
            Err(t) => {
                out["ok"] = json!(false);
                out["troubles"] = jsons(&t);
            }
        }
    }
    out
}

/// Builds a draft's start, or its answer, in `comp`: an empty comp of a
/// lesson's size when it has none yet. Gives the frame to look at. A draft
/// is read as strictly as a file, short of what it still lacks.
pub(crate) fn build_draft(d: &Draft, answer: bool, reg: &Registry, comp: &mut Comp) -> Result<f64> {
    if d.comp.is_none() {
        let settings = json!({
            "format": { "width": 960, "height": 540, "aspect": 1.0 }, "frames": { "first": 1, "last": 24 },
        });
        let settings = serde_json::from_value(settings)
            .map_err(|e| err(ErrorCode::InvalidValue, format!("The empty comp doesn't read: {e}.")))?;
        crate::apply::apply(comp, reg, &Request::CompSetSettings(settings))?;
        return Ok(1.0);
    }
    let (content, steps) = exercise(d).map_err(|t| refusal("The draft's comp", &t))?;
    crate::examples::build_content("the draft", &content, reg, comp)?;
    if answer {
        crate::lessons::solve(comp, reg, &steps.iter().map(|s| s.request()).collect::<Vec<_>>())?;
    }
    Ok(content.frame as f64)
}
