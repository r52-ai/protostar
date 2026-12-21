// SPDX-License-Identifier: MIT OR Apache-2.0
//! A recipe's checks (recipe-format.md, checks.toml): the built-in
//! measures, and `checks.run`, which renders what each check names on each
//! frame asked for, measures it, and reports the worst frame and where.
//!
//! Regions: `core` is where the recipe's matte is above 0.5, shrunk by 3
//! pixels, so where the subject surely is, whether or not the key made it
//! solid; `edge` is between 0.05 and 0.95, `outside` below 0.05, shrunk by
//! 2 pixels; `matte:<key:port>` is where
//! that matte is above 0.5; `screen:<slot>` is where the slot's footage
//! shows the screen (`analysis::screen_mask`). The matte behind core, edge and outside is the
//! check's own `on` when that is a matte, otherwise the recipe's `matte`
//! output. Measures that look at neighbours keep 2 pixels inside a region.

use std::collections::HashMap;

use protostar_graph::recipe::{Check, Port, Recipe};
use protostar_graph::{Comp, ErrorCode, Id, ModelError, PortType, Registry, Result};
use serde_json::{Value as Json, json};

use crate::render::Image;

fn err(code: ErrorCode, message: impl Into<String>) -> ModelError {
    ModelError::new(code, message)
}

/// Where a check reads from, in the comp: a node and its output port.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct At {
    pub node: Id,
    pub port: String,
}

/// A `key:port` of the recipe, or `out`, as a node and port in the group.
fn locate(comp: &Comp, group: Id, spec: &str) -> Result<At> {
    if spec == "out" {
        return Ok(At { node: group, port: "out".into() });
    }
    let p = Port::parse(spec);
    let inner =
        comp.node(group).and_then(|g| g.graph.as_ref()).ok_or_else(|| err(ErrorCode::UnknownId, "Not a group."))?;
    let id = inner
        .nodes
        .iter()
        .find(|(_, n)| n.recipe_key.as_deref() == Some(p.key.as_str()))
        .map(|(id, _)| *id)
        .ok_or_else(|| {
            err(ErrorCode::UnknownNode, format!("The group has no node from the recipe's {}; was it removed?", p.key))
        })?;
    Ok(At { node: id, port: p.port })
}

/// The Input node a recipe made for slot `slot`.
fn slot_input(comp: &Comp, group: Id, slot: &str) -> Result<At> {
    let inner =
        comp.node(group).and_then(|g| g.graph.as_ref()).ok_or_else(|| err(ErrorCode::UnknownId, "Not a group."))?;
    inner
        .nodes
        .iter()
        .find(|(_, n)| n.ty.is(protostar_graph::registry::INPUT) && n.recipe_key.as_deref() == Some(slot))
        .map(|(id, _)| At { node: *id, port: "out".into() })
        .ok_or_else(|| err(ErrorCode::UnknownNode, format!("The group has no input for the {slot} slot.")))
}

/// A region of a frame, one flag a pixel.
type Mask = Vec<bool>;

/// Grows (`grow`) or shrinks a mask by `r` pixels, over a square.
fn morph(m: &[bool], w: usize, h: usize, r: usize, grow: bool) -> Mask {
    if r == 0 {
        return m.to_vec();
    }
    let pass = |src: &[bool], horizontal: bool| -> Mask {
        let mut out = vec![false; src.len()];
        for y in 0..h {
            for x in 0..w {
                let (lo, hi, at): (usize, usize, Box<dyn Fn(usize) -> usize>) = if horizontal {
                    (x.saturating_sub(r), (x + r).min(w - 1), Box::new(move |i| y * w + i))
                } else {
                    (y.saturating_sub(r), (y + r).min(h - 1), Box::new(move |i| i * w + x))
                };
                out[y * w + x] = if grow { (lo..=hi).any(|i| src[at(i)]) } else { (lo..=hi).all(|i| src[at(i)]) };
            }
        }
        out
    };
    pass(&pass(m, true), false)
}

/// The pixels of `m` in 8-connected parts smaller than `limit` pixels.
fn small_parts(m: &[bool], w: usize, h: usize, limit: usize) -> Mask {
    let mut out = vec![false; m.len()];
    let mut seen = vec![false; m.len()];
    let mut stack = Vec::new();
    let mut part = Vec::new();
    for start in 0..m.len() {
        if !m[start] || seen[start] {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        part.clear();
        while let Some(i) = stack.pop() {
            part.push(i);
            let (x, y) = ((i % w) as i64, (i / w) as i64);
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (u, v) = (x + dx, y + dy);
                    if u < 0 || v < 0 || u >= w as i64 || v >= h as i64 {
                        continue;
                    }
                    let j = v as usize * w + u as usize;
                    if m[j] && !seen[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
        if part.len() < limit {
            for &i in &part {
                out[i] = true;
            }
        }
    }
    out
}

/// The bounding box of a mask, `[x0, y0, x1, y1]`, if any pixel is set.
fn bounds(m: &[bool], w: usize) -> Option<[usize; 4]> {
    let mut b: Option<[usize; 4]> = None;
    for (i, _) in m.iter().enumerate().filter(|(_, v)| **v) {
        let (x, y) = (i % w, i / w);
        b = Some(match b {
            None => [x, y, x + 1, y + 1],
            Some([x0, y0, x1, y1]) => [x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1)],
        });
    }
    b
}

/// One frame's measure: the value, and where it came from.
struct Measured {
    value: f64,
    region: Option<[usize; 4]>,
}

fn fraction(hit: &Mask, within: &Mask) -> Measured {
    let n = within.iter().filter(|v| **v).count();
    let k = hit.iter().zip(within).filter(|(a, b)| **a && **b).count();
    Measured { value: if n == 0 { 0.0 } else { k as f64 / n as f64 }, region: None }
}

/// The noise in a region: each pixel less its 3×3 mean, measured robustly,
/// averaged over r, g and b (as the analysis function `noise_level`).
fn noise_in(im: &Image, region: &Mask) -> Option<f64> {
    let (w, h) = (im.width, im.height);
    let inner = morph(region, w, h, 1, false);
    let mut total = 0.0;
    for c in 0..3 {
        let mut res: Vec<f32> = Vec::new();
        for y in 1..h.saturating_sub(1) {
            for x in 1..w.saturating_sub(1) {
                if !inner[y * w + x] {
                    continue;
                }
                let mut sum = 0.0;
                for dy in 0..3 {
                    for dx in 0..3 {
                        sum += im.px[(y + dy - 1) * w + x + dx - 1][c];
                    }
                }
                res.push((im.px[y * w + x][c] - sum / 9.0).abs());
            }
        }
        if res.len() < 64 {
            return None;
        }
        res.sort_by(f32::total_cmp);
        total += f64::from(res[res.len() / 2]) / 0.6745 / (8.0f64 / 9.0).sqrt();
    }
    Some(total / 3.0)
}

fn luma(p: [f32; 4]) -> f32 {
    0.2125 * p[0] + 0.7154 * p[1] + 0.0721 * p[2]
}

/// Runs a recipe group's checks over `frames`: `render` gives an output's
/// pixels, `footage` the frames the footage behind it covers.
pub fn run(
    comp: &Comp,
    reg: &Registry,
    recipe: &Recipe,
    group: Id,
    frames: &[f64],
    footage: &dyn Fn(&At) -> Result<Option<[f64; 2]>>,
    render: &mut dyn FnMut(&At, f64) -> Result<Image>,
) -> Result<Json> {
    let mut cache: HashMap<(At, u64), Image> = HashMap::new();
    let mut image = |at: &At, frame: f64| -> Result<Image> {
        let k = (at.clone(), frame.to_bits());
        if let Some(im) = cache.get(&k) {
            return Ok(im.clone());
        }
        let im = render(at, frame)?;
        cache.insert(k, im.clone());
        Ok(im)
    };
    let main_matte =
        recipe.outputs.iter().find(|(_, o)| o.ty == PortType::Matte).map(|(n, _)| At { node: group, port: n.clone() });
    let mut results = Vec::new();
    let (mut errors, mut warnings) = (0, 0);
    for c in &recipe.checks {
        let on = locate(comp, group, &c.on)?;
        let on_matte = comp.ports(reg, on.node)?.output(&on.port) == Some(PortType::Matte);
        let base = if on_matte { Some(on.clone()) } else { main_matte.clone() };
        let mut worst: Option<(f64, f64, Option<[usize; 4]>)> = None;
        let mut note = None;
        if c.measure == "frame_range_matches" {
            // Of the shot, not of a frame: the comp's frames the footage lacks.
            let (first, last) = (comp.settings.frames.first as f64, comp.settings.frames.last as f64);
            let [a, b] = footage(&on)?.unwrap_or([first, last]);
            let (before, after) =
                ((a - first).clamp(0.0, last - first + 1.0), (last - b).clamp(0.0, last - first + 1.0));
            let missing = (before + after).min(last - first + 1.0);
            worst = Some((missing, if before > 0.0 { first } else { last }, None));
        }
        for &f in frames.iter().filter(|_| c.measure != "frame_range_matches") {
            let m = match measure(c, comp, group, &on, base.as_ref(), f, &mut image) {
                Ok(Some(m)) => m,
                Ok(None) => continue,
                Err(e) if e.code == ErrorCode::InvalidValue && e.message.starts_with("not measured") => {
                    note = Some(e.message.clone());
                    break;
                }
                Err(e) => return Err(e),
            };
            let badness = |v: f64| c.max.map_or(0.0, |mx| v - mx).max(c.min.map_or(0.0, |mn| mn - v));
            if worst.as_ref().is_none_or(|(v, _, _)| {
                badness(m.value) > badness(*v) || (badness(m.value) == badness(*v) && m.value > *v)
            }) {
                worst = Some((m.value, f, m.region));
            }
        }
        let (value, frame, region) = match worst {
            Some((v, f, r)) => (Some(v), Some(f), r),
            None => (None, None, None),
        };
        let pass = value.map(|v| c.min.is_none_or(|mn| v >= mn) && c.max.is_none_or(|mx| v <= mx));
        if pass == Some(false) {
            match c.severity {
                protostar_graph::recipe::Severity::Error => errors += 1,
                protostar_graph::recipe::Severity::Warning => warnings += 1,
                protostar_graph::recipe::Severity::Info => {}
            }
        }
        results.push(json!({
            "id": c.id, "label": c.label, "measure": c.measure, "severity": c.severity.as_str(),
            "on": c.on, "value": value, "min": c.min, "max": c.max, "pass": pass,
            "frame": frame, "region": region, "hint": c.hint,
            "fix": c.fix.as_ref().map(|f| json!({ "knob": f.knob, "direction": format!("{:?}", f.direction).to_lowercase(), "step": f.step, "target": f.target })),
            "note": note,
        }));
    }
    Ok(json!({
        "group": group, "recipe": recipe.id, "frames": frames,
        "passed": errors == 0, "errors_failed": errors, "warnings_failed": warnings,
        "checks": results,
    }))
}

/// A region by name, on frame `f`.
fn region(
    name: &str,
    comp: &Comp,
    group: Id,
    base: Option<&At>,
    f: f64,
    image: &mut dyn FnMut(&At, f64) -> Result<Image>,
) -> Result<(Mask, usize, usize)> {
    let (at, test): (At, Box<dyn Fn(f32) -> bool>) = match name {
        "core" | "edge" | "outside" => {
            let at = base.cloned().ok_or_else(|| {
                err(ErrorCode::InvalidValue, "This check names a region, but the recipe has no matte.")
            })?;
            let t: Box<dyn Fn(f32) -> bool> = match name {
                "core" => Box::new(|m| m > 0.5),
                "edge" => Box::new(|m| m > 0.05 && m < 0.95),
                _ => Box::new(|m| m < 0.05),
            };
            (at, t)
        }
        other if other.starts_with("screen:") => {
            let slot = &other["screen:".len()..];
            let at = slot_input(comp, group, slot)?;
            let im = image(&at, f)?;
            let mask = crate::analysis::screen_mask(&im).ok_or_else(|| {
                err(ErrorCode::InvalidValue, format!("The {slot} slot's footage shows no green or blue screen."))
            })?;
            return Ok((morph(&mask, im.width, im.height, 2, false), im.width, im.height));
        }
        other => {
            let spec = other
                .strip_prefix("matte:")
                .ok_or_else(|| err(ErrorCode::InvalidValue, format!("No region {other}.")))?;
            (locate(comp, group, spec)?, Box::new(|m| m > 0.5))
        }
    };
    let im = image(&at, f)?;
    let mask: Mask = im.px.iter().map(|p| test(p[3])).collect();
    let shrink = match name {
        "edge" => 0,
        "core" => 3,
        _ => 2,
    };
    let mask = morph(&mask, im.width, im.height, shrink, false);
    Ok((mask, im.width, im.height))
}

/// Measures check `c` on frame `f`; `None` when there's nothing to measure.
fn measure(
    c: &Check,
    comp: &Comp,
    group: Id,
    on: &At,
    base: Option<&At>,
    f: f64,
    image: &mut dyn FnMut(&At, f64) -> Result<Image>,
) -> Result<Option<Measured>> {
    let im = image(on, f)?;
    let (w, h) = (im.width, im.height);
    let all: Mask = vec![true; w * h];
    let inside = match &c.inside {
        Some(r) => region(r, comp, group, base, f, image)?.0,
        None => all.clone(),
    };
    let with_region = |hit: Mask, within: &Mask| {
        let mut m = fraction(&hit, within);
        let bad: Mask = hit.iter().zip(within).map(|(a, b)| *a && *b).collect();
        m.region = bounds(&bad, w);
        m
    };
    Ok(Some(match c.measure.as_str() {
        "matte_holes" => {
            // Holes: below 0.95 inside the region, the core by default.
            let within = match &c.inside {
                Some(_) => inside.clone(),
                None => region("core", comp, group, Some(on), f, image)?.0,
            };
            with_region(im.px.iter().map(|p| p[3] < 0.95).collect(), &within)
        }
        "matte_speckle" => {
            // Specks: bits of matte above 0.05, touching nothing else, under
            // 25 pixels, as a key leaves on noise. Hair joins the subject,
            // so it doesn't count.
            let some: Mask = im.px.iter().map(|p| p[3] > 0.05).collect();
            with_region(small_parts(&some, w, h, 25), &inside)
        }
        "screen_left" => {
            // Matte above 0.02 where the footage shows the screen.
            with_region(im.px.iter().map(|p| p[3] > 0.02).collect(), &inside)
        }
        "temporal_edge_variance" => {
            let next = image(on, f + 1.0)?;
            let (mut sum, mut n) = (0.0f64, 0usize);
            for (i, (a, b)) in im.px.iter().zip(&next.px).enumerate() {
                let edge = |m: f32| m > 0.05 && m < 0.95;
                if inside[i] && edge(a[3]) && edge(b[3]) {
                    sum += f64::from((a[3] - b[3]).abs());
                    n += 1;
                }
            }
            Measured { value: if n == 0 { 0.0 } else { sum / n as f64 }, region: None }
        }
        "spill_residual" => {
            // The screen's channel above the average of the other two,
            // averaged over the region; the screen is green unless the
            // region leans more to blue.
            let lean = |p: &[f32; 4], s: usize| {
                let (o1, o2) = if s == 1 { (0, 2) } else { (0, 1) };
                (p[s] - 0.5 * (p[o1] + p[o2])).max(0.0)
            };
            let px: Vec<&[f32; 4]> = im.px.iter().zip(&inside).filter(|(_, i)| **i).map(|(p, _)| p).collect();
            if px.is_empty() {
                return Ok(None);
            }
            let total = |s| px.iter().map(|p| f64::from(lean(p, s))).sum::<f64>() / px.len() as f64;
            Measured { value: total(1).max(total(2)), region: None }
        }
        "negative_fraction" => with_region(im.px.iter().map(|p| p[..3].iter().any(|v| *v < 0.0)).collect(), &inside),
        "nan_fraction" => with_region(im.px.iter().map(|p| p.iter().any(|v| !v.is_finite())).collect(), &inside),
        "clipped_fraction" => with_region(im.px.iter().map(|p| p[..3].iter().any(|v| *v > 1.0)).collect(), &inside),
        "noise_ratio" | "black_level_match" => {
            let [a, b] = c.compare.as_deref().unwrap_or_default() else {
                return Err(err(
                    ErrorCode::InvalidValue,
                    format!("Check {} compares two regions: give compare = [a, b].", c.id),
                ));
            };
            let (ra, _, _) = region(a, comp, group, base, f, image)?;
            let (rb, _, _) = region(b, comp, group, base, f, image)?;
            let (va, vb) = if c.measure == "noise_ratio" {
                match (noise_in(&im, &ra), noise_in(&im, &rb)) {
                    (Some(x), Some(y)) => (x, y),
                    _ => return Ok(None),
                }
            } else {
                let low = |r: &Mask| {
                    let mut l: Vec<f32> = im.px.iter().zip(r).filter(|(_, i)| **i).map(|(p, _)| luma(*p)).collect();
                    l.sort_by(f32::total_cmp);
                    l.get(l.len() / 100).copied().map(f64::from)
                };
                match (low(&ra), low(&rb)) {
                    (Some(x), Some(y)) => (x, y),
                    _ => return Ok(None),
                }
            };
            Measured { value: if vb.abs() < 1e-12 { f64::INFINITY } else { va / vb }, region: None }
        }
        "matte_coverage" => fraction(&im.px.iter().map(|p| p[3] > 0.5).collect(), &inside),
        "colour_space_matches" => {
            return Err(err(
                ErrorCode::InvalidValue,
                "not measured in this build: a file's colour space has nothing to be matched against yet.",
            ));
        }
        other => return Err(err(ErrorCode::InvalidValue, format!("{other} isn't a built-in measure."))),
    }))
}
