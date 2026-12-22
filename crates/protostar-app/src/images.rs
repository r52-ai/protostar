// SPDX-License-Identifier: MIT OR Apache-2.0
//! Image layers (ui-design.md, Image layers; ADR 0066): what layers the
//! image at a node's input has, and the list to pick one from. A manifest
//! says which settings name a layer, and of which input (`layers_of`), so
//! every node's settings use the one list.
//!
//! The layers come from [`Engine::info`], which describes an image without
//! rendering it. A file's header may still be on a slow drive, so it is
//! asked on a thread of its own, and only for what a list shows.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use egui::{Align, Key, Layout, RichText, Ui};
use protostar_color::Colour;
use protostar_engine::{Engine, LayerInfo, Proxy, Request, Stop, Worker};
use protostar_graph::manifest::LayerNames;
use protostar_graph::registry::DOT;
use protostar_graph::{Comp, Id, Registry};

use crate::controls;
use crate::theme::token;

/// A node's output: the node and the port.
type Port = (Id, String);

/// What is known of the layers of an image.
#[derive(Clone, Debug, PartialEq)]
pub enum Known {
    /// Nothing is connected where the layer would come from.
    NotConnected,
    /// They are being read.
    Reading,
    /// They can't be read, and why.
    Unavailable(String),
    Layers(Vec<LayerInfo>),
}

impl Known {
    #[must_use]
    pub fn has(&self, name: &str) -> Option<bool> {
        match self {
            Known::Layers(l) => Some(l.iter().any(|l| l.name == name)),
            _ => None,
        }
    }
}

/// Where a setting's layer comes from.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    /// The node's input, such as `a`.
    pub input: String,
    /// What is connected to it, past any Dots.
    pub port: Port,
    /// That node's name.
    pub name: String,
}

/// What is connected to `node`'s `input`, past any Dots: a joint in a wire
/// changes nothing.
#[must_use]
pub fn connected(comp: &Comp, node: Id, input: &str) -> Option<Source> {
    let mut at = comp.node(node)?.inputs.get(input)?.as_ref()?;
    // No wire goes round, so this ends; a broken file's could.
    for _ in 0..1000 {
        let n = comp.node(at.node)?;
        match n.inputs.get("in") {
            Some(Some(next)) if n.ty.is(DOT) => at = next,
            _ => {
                return Some(Source {
                    input: input.to_owned(),
                    port: (at.node, at.port.clone()),
                    name: n.name.clone(),
                });
            }
        }
    }
    None
}

/// Where the layer a setting of `node` names is: the first of the inputs
/// the manifest lists that is connected.
#[must_use]
pub fn source(comp: &Comp, node: Id, names: &LayerNames) -> Option<Source> {
    names.inputs.iter().find_map(|i| connected(comp, node, i))
}

/// An input as the app names it: `A`, `Copy from`.
#[must_use]
pub fn input_label(input: &str) -> String {
    crate::props::humanize(input)
}

/// Which comp an answer is of: the session's generation and its revision.
type Stamp = (u64, u64);

struct Entry {
    stamp: Stamp,
    /// The frame it was asked at, for another try where a file is missing.
    frame: i64,
    known: Known,
    size: Option<[u32; 2]>,
}

type Answer = (Stamp, i64, Vec<(Port, Result<protostar_engine::ImageInfo, String>)>);

/// The layers of the images lists ask about, read as they ask.
pub struct ImageLayers {
    worker: Worker<Answer>,
    known: BTreeMap<Port, Entry>,
    wanted: RefCell<BTreeSet<Port>>,
    asked: Option<(Stamp, i64, BTreeSet<Port>)>,
}

impl std::fmt::Debug for ImageLayers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImageLayers").field("known", &self.known.len()).finish_non_exhaustive()
    }
}

/// What reading the layers takes.
#[derive(Clone)]
pub struct With {
    pub engine: Arc<Engine>,
    pub registry: Arc<Registry>,
    pub colour: Arc<Colour>,
}

impl std::fmt::Debug for With {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("With")
    }
}

impl ImageLayers {
    #[must_use]
    pub fn new(done: impl Fn() + Send + 'static) -> Self {
        Self {
            worker: Worker::new(Duration::ZERO, done),
            known: BTreeMap::new(),
            wanted: RefCell::default(),
            asked: None,
        }
    }

    /// What is known of the layers at `source`; asks for them if nothing is.
    #[must_use]
    pub fn of(&self, source: Option<&Source>) -> Known {
        let Some(s) = source else { return Known::NotConnected };
        self.wanted.borrow_mut().insert(s.port.clone());
        self.known.get(&s.port).map_or(Known::Reading, |e| e.known.clone())
    }

    /// Full resolution at the Write input, even when viewing a proxy.
    pub fn size(&self, node: Id) -> Option<[u32; 2]> {
        let port = (node, "out".to_owned());
        self.wanted.borrow_mut().insert(port.clone());
        self.known.get(&port)?.size
    }

    /// Whether everything asked for is known: for tests.
    #[must_use]
    pub fn settled(&self) -> bool {
        self.asked.is_none() && self.wanted.borrow().iter().all(|p| self.known.contains_key(p))
    }

    /// Forget image dimensions and layer names after an external source change.
    pub(crate) fn invalidate(&mut self) {
        self.worker.discard();
        self.known.clear();
        self.asked = None;
    }

    /// Takes what was read, and has what the lists asked for since the last
    /// call read, where the comp has changed or it isn't known. Until then
    /// the last answer stands.
    pub fn refresh(&mut self, comp: &Comp, stamp: Stamp, frame: f64, with: impl FnOnce() -> Option<With>) {
        if let Some((_, (stamp, frame, all))) = self.worker.take() {
            self.asked = None;
            for (port, r) in all {
                let size = r.as_ref().ok().map(|info| [info.format.width, info.format.height]);
                let known = r.map_or_else(Known::Unavailable, |info| Known::Layers(info.layers));
                self.known.insert(port, Entry { stamp, frame, known, size });
            }
        }
        let wanted = std::mem::take(&mut *self.wanted.borrow_mut());
        self.known.retain(|(id, _), _| comp.node(*id).is_some());
        let frame = frame.round() as i64;
        let stale: BTreeSet<Port> = wanted
            .into_iter()
            .filter(|p| {
                self.known
                    .get(p)
                    .is_none_or(|e| e.stamp != stamp || (e.frame != frame && matches!(e.known, Known::Unavailable(_))))
            })
            .collect();
        let asked = self.asked.as_ref().is_some_and(|(s, _, of)| *s == stamp && stale.is_subset(of));
        if stale.is_empty() || asked {
            return;
        }
        let Some(With { engine, registry, colour }) = with() else { return };
        self.asked = Some((stamp, frame, stale.clone()));
        let comp = comp.clone();
        self.worker.submit(move |stop: &Stop| {
            let of = |(node, port): &Port| {
                let req = Request {
                    comp: &comp,
                    registry: &registry,
                    colour: &colour,
                    node: *node,
                    output: port,
                    frame: frame as f64,
                    region: None,
                    layers: None,
                    stop: Some(stop),
                    proxy: Proxy::Full,
                };
                engine.info(&req).map_err(|e| e.to_string())
            };
            (stamp, frame, stale.into_iter().map(|p| (p.clone(), of(&p))).collect())
        });
    }
}

/// How a setting's layer stands.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub source: Option<Source>,
    pub known: Known,
    /// The layer it names isn't there, and it isn't one to be made.
    pub missing: bool,
    /// It names one that the result will have for the first time.
    pub fresh: bool,
}

/// How the layer `now`, of a setting of `node`, stands.
#[must_use]
pub fn look(images: &ImageLayers, comp: &Comp, node: Id, names: &LayerNames, now: &str) -> Look {
    let source = source(comp, node, names);
    let known = images.of(source.as_ref());
    let gone = known.has(now) == Some(false) && !names.also.iter().any(|a| a == now);
    Look { source, known, missing: gone && !names.new, fresh: gone && names.new }
}

/// A layer's channels in a few characters: `RGBA`, `Z`, `R G B X Y`.
fn channels(l: &LayerInfo) -> String {
    let short = l.channels.iter().all(|c| c.len() == 1);
    l.channels.iter().map(|c| c.to_uppercase()).collect::<Vec<_>>().join(if short { "" } else { " " })
}

/// Why `name` can't be a new layer, if it can't.
fn refuse(name: &str, known: &Known) -> Option<String> {
    let name = name.trim();
    if name.is_empty() {
        return Some("Give it a name.".into());
    }
    (known.has(name) == Some(true)).then(|| format!("{name} is already there: pick it in the list."))
}

/// The list's own state, while it is open.
#[derive(Clone, Debug, Default)]
struct Open {
    find: String,
    typed: String,
    why: Option<String>,
}

/// A layer setting's list: what was picked or typed. Nothing is ever picked
/// for the artist: a layer that is gone stays named, and is said to be.
#[allow(clippy::too_many_arguments)]
pub fn picker(
    ui: &mut Ui,
    key: &str,
    label: &str,
    names: &LayerNames,
    now: &str,
    look: &Look,
    width: f32,
    card: bool,
) -> (Option<String>, egui::Response) {
    let from = look.source.as_ref();
    let (text, warns) = match &look.known {
        _ if look.missing => (format!("{now} · missing"), true),
        Known::Unavailable(_) if !names.new => (format!("{now} · can't read"), true),
        _ if card => (now.to_owned(), false),
        Known::Layers(_) if look.fresh => (format!("{now} · new"), false),
        Known::Layers(_) if names.new => (now.to_owned(), false),
        Known::Layers(_) | Known::Unavailable(_) => {
            (from.map_or_else(|| now.to_owned(), |s| format!("{} · {now}", s.name)), false)
        }
        Known::Reading => (format!("{now} · reading…"), false),
        Known::NotConnected if names.new => (now.to_owned(), false),
        Known::NotConnected => (format!("{now} · not connected"), false),
    };
    let quiet = matches!(look.known, Known::Reading | Known::NotConnected);
    let text = RichText::new(text);
    let text = match (warns, quiet) {
        (true, _) => text.color(token::WARN),
        (_, true) => text.color(token::MUTED),
        _ => text,
    };
    let memory = ui.make_persistent_id(("layer list", key));
    let mut pick = None;
    let close = egui::PopupCloseBehavior::CloseOnClickOutside;
    let mut list = |ui: &mut Ui| {
        let mut s: Open = ui.data(|d| d.get_temp(memory)).unwrap_or_default();
        pick = contents(ui, label, names, now, look, &mut s);
        if pick.is_some() || ui.input(|i| i.key_pressed(Key::Escape)) {
            s = Open::default();
            ui.close();
        }
        ui.data_mut(|d| d.insert_temp(memory, s));
    };
    let r = if card {
        let of = egui::ComboBox::from_id_salt(key).width(width).truncate().height(420.0).selected_text(text);
        let r = of.close_behavior(close).show_ui(ui, |ui| {
            ui.reset_style();
            list(ui);
        });
        r.response.accessible_name(label)
    } else {
        controls::select_until(ui, key, label, text, width.min(controls::SELECT), close, list)
    };
    if !egui::Popup::is_any_open(ui.ctx()) {
        ui.data_mut(|d| d.remove_temp::<Open>(memory));
    }
    (pick, r.on_hover_text(says(names, now, look)))
}

/// The whole of how a layer stands, for its hover.
fn says(names: &LayerNames, now: &str, look: &Look) -> String {
    let Some(s) = &look.source else {
        let inputs: Vec<String> = names.inputs.iter().map(|i| input_label(i)).collect();
        return format!("{now}. Nothing is connected to {}.", inputs.join(" or "));
    };
    let (input, name) = (input_label(&s.input), &s.name);
    match &look.known {
        Known::Reading => format!("{now}. Reading the layers of {name}."),
        Known::Unavailable(why) => format!("{now}. The layers of {name} can't be read: {why}"),
        _ if look.missing => format!("{name}, connected to {input}, has no layer {now}."),
        _ if look.fresh => format!("{now}, a new layer beside those of {name}."),
        _ if names.new => format!("{now}. The layer of {name} by that name is replaced."),
        _ => format!("{now}, of {name}, connected to {input}."),
    }
}

/// What the list holds: the layers, a field to find one, and one to type a
/// name in.
fn contents(ui: &mut Ui, label: &str, names: &LayerNames, now: &str, look: &Look, s: &mut Open) -> Option<String> {
    ui.set_width(244.0);
    ui.spacing_mut().item_spacing.y = 3.0;
    let mut pick = None;
    let muted = |t: String| RichText::new(t).small().color(token::MUTED);
    let source = look.source.as_ref();
    let name = source.map_or("", |s| s.name.as_str());
    let head = match (&look.known, source) {
        (Known::NotConnected, _) | (_, None) => {
            let inputs: Vec<String> = names.inputs.iter().map(|i| input_label(i)).collect();
            format!("Nothing is connected to {}", inputs.join(" or "))
        }
        (Known::Reading, _) => format!("Reading the layers of {name}…"),
        (Known::Unavailable(_), _) => format!("The layers of {name} can't be read"),
        (_, Some(s)) if names.new => format!("Replace a layer of {}", s.name),
        (_, Some(s)) => format!("Layers of {} · input {}", s.name, input_label(&s.input)),
    };
    ui.add(egui::Label::new(muted(head)).truncate());
    if let Known::Unavailable(why) = &look.known {
        ui.add(egui::Label::new(RichText::new(why).small().color(token::WARN)).wrap());
    }
    let pick_row = |ui: &mut Ui, name: &str, of: &str, ink: egui::Color32| {
        controls::choice(ui, name == now, name, of, None, ink).clicked()
    };
    if look.missing {
        // Kept in the list as what is set, so nothing looks swapped.
        pick_row(ui, now, "missing", token::WARN);
    }
    if let Known::Layers(all) = &look.known {
        let field = egui::TextEdit::singleline(&mut s.find).hint_text("Find a layer").desired_width(f32::INFINITY);
        let r = ui.add(field).accessible_name("Find a layer");
        let find = s.find.trim().to_lowercase();
        let fits = |n: &str| find.is_empty() || n.to_lowercase().contains(&find);
        let found: Vec<(&str, String)> = names
            .also
            .iter()
            .map(|w| (w.as_str(), "every layer".to_owned()))
            .chain(all.iter().map(|l| (l.name.as_str(), channels(l))))
            .filter(|(n, _)| fits(n))
            .collect();
        if r.lost_focus()
            && ui.input(|i| i.key_pressed(Key::Enter))
            && !find.is_empty()
            && let [(only, _), ..] = &found[..]
        {
            pick = Some((*only).to_owned());
        }
        egui::ScrollArea::vertical().max_height(230.0).id_salt("layers").show(ui, |ui| {
            for (n, of) in &found {
                if pick_row(ui, n, of, token::TEXT) {
                    pick = Some((*n).to_owned());
                }
            }
        });
        if found.is_empty() {
            ui.label(muted(if all.is_empty() { "It has no layers.".into() } else { "No layer by that name.".into() }));
        }
    }
    ui.separator();
    let (asks, does) = if names.new { ("New layer", "Create") } else { ("Type a name", "Use") };
    ui.label(muted(asks.into()));
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let go = ui.button(does).accessible_name(format!("{does} the typed name"));
            let field = egui::TextEdit::singleline(&mut s.typed);
            let hint = if names.new { "such as glow" } else { "such as rgba" };
            let r = ui.add(field.hint_text(hint).desired_width(ui.available_width()));
            let r = r.accessible_name(format!("{label}: {}", asks.to_lowercase()));
            if r.changed() {
                s.why = None;
            }
            if go.clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))) {
                let name = s.typed.trim().to_owned();
                s.why = match names.new {
                    true => refuse(&name, &look.known),
                    false => name.is_empty().then(|| "Give it a name.".into()),
                };
                if s.why.is_none() {
                    pick = Some(name);
                }
            }
        });
    });
    if let Some(why) = &s.why {
        ui.label(RichText::new(why).small().color(token::WARN));
    }
    pick.filter(|p| p != now)
}

/// Under a setting whose layer is gone: what is wrong, and the layers to
/// take instead, each by a press of the artist's.
pub fn repair(ui: &mut Ui, now: &str, look: &Look) -> Option<String> {
    let (Known::Layers(all), Some(s)) = (&look.known, &look.source) else { return None };
    if !look.missing {
        return None;
    }
    let mut pick = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        let text = format!("{} has no layer {now}. The node can't render until it has one.", s.name);
        ui.add(egui::Label::new(RichText::new(text).small().color(token::WARN)).wrap());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().button_padding.y = 1.0;
            let first = all.iter().position(|l| l.name == "rgba");
            let order = first.into_iter().chain((0..all.len()).filter(|i| Some(*i) != first));
            for l in order.take(3).map(|i| &all[i]) {
                if ui.button(format!("Use {}", l.name)).clicked() {
                    pick = Some(l.name.clone());
                }
            }
        });
        ui.add_space(4.0);
    });
    pick
}

/// `A rgba · B light → glow`: where a node reads from and writes to, told
/// while its settings are folded. `layers` are labels with what they name
/// and whether it is written.
#[must_use]
pub fn routing(layers: &[(String, String, bool)]) -> String {
    let read = layers.iter().filter(|l| !l.2).map(|(label, now, _)| {
        let label = label.strip_suffix(" layer").unwrap_or(label);
        format!("{label} {now}")
    });
    let read = read.collect::<Vec<_>>().join(" · ");
    match layers.iter().find(|l| l.2) {
        Some((_, to, _)) if !read.is_empty() => format!("{read} → {to}"),
        Some((_, to, _)) => to.clone(),
        None => read,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layers(names: &[&str]) -> Known {
        Known::Layers(names.iter().map(|n| LayerInfo { name: (*n).into(), ..LayerInfo::rgba() }).collect())
    }

    #[test]
    fn the_routing_reads_from_inputs_to_output() {
        let l = |a: &str, b: &str, new| (a.to_owned(), b.to_owned(), new);
        let merge = [l("A layer", "rgba", false), l("B layer", "light", false), l("Write to", "glow", true)];
        assert_eq!(routing(&merge), "A rgba · B light → glow");
        assert_eq!(routing(&merge[..1]), "A rgba");
    }

    #[test]
    fn a_new_layer_needs_a_name_of_its_own() {
        let there = layers(&["rgba", "depth"]);
        assert!(refuse("  ", &there).is_some());
        assert!(refuse(" depth ", &there).unwrap().contains("already"));
        assert_eq!(refuse("glow", &there), None);
        // What is there isn't known: any name is taken.
        assert_eq!(refuse("depth", &Known::Reading), None);
    }

    #[test]
    fn channels_are_told_in_a_few_letters() {
        let mut l = LayerInfo::rgba();
        assert_eq!(channels(&l), "RGBA");
        l.channels = vec!["x".into(), "near".into()];
        assert_eq!(channels(&l), "X NEAR");
    }
}
