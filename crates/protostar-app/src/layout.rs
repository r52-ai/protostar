// SPDX-License-Identifier: MIT OR Apache-2.0
//! The window's layout (ui-design.md, Layout; ADR 0052): panes the artist
//! docks where they like, and layouts they name and come back to. It is
//! saved per machine in `layout.json`. The layout is the machine's, not the
//! comp's, so it changes by no command.

use std::path::{Path, PathBuf};

use egui_tiles::{Container, Linear, LinearDir, Tabs, Tile, TileId, Tiles, Tree};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

/// Something a tab can hold. Each is in a layout once at most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pane {
    Viewer,
    Graph,
    Layers,
    Properties,
    Recipes,
    Assistant,
    History,
}

impl Pane {
    pub const ALL: [Pane; 7] =
        [Pane::Viewer, Pane::Graph, Pane::Layers, Pane::Properties, Pane::Recipes, Pane::Assistant, Pane::History];

    pub fn label(self) -> &'static str {
        match self {
            Pane::Viewer => "Viewer",
            Pane::Graph => "Graph",
            // Its name on disk stays `layers`, so layouts saved before open.
            Pane::Layers => "Timeline",
            Pane::Properties => "Properties",
            Pane::Recipes => "Recipes",
            Pane::Assistant => "Assistant",
            Pane::History => "History",
        }
    }

    /// Panes this one opens beside, when the layout doesn't have it yet.
    fn company(self) -> &'static [Pane] {
        match self {
            Pane::Viewer => &[],
            Pane::Graph => &[Pane::Layers],
            Pane::Layers => &[Pane::Graph],
            _ => &[Pane::Properties, Pane::Assistant, Pane::Recipes, Pane::History],
        }
    }
}

/// How panes are placed: what `layout.json` holds, and the screen's tree of
/// tiles is made from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// Panes in one place, one of them showing.
    Tabs { panes: Vec<Pane>, front: usize },
    /// Side by side, each with its share of the width.
    Row(Vec<(f32, Place)>),
    /// One above the other, each with its share of the height.
    Column(Vec<(f32, Place)>),
}

impl Place {
    fn tabs(panes: &[Pane]) -> Self {
        Place::Tabs { panes: panes.to_vec(), front: 0 }
    }

    /// Every pane in it once, and every share usable: what a layout read
    /// from a file must be.
    fn sound(&self, seen: &mut Vec<Pane>) -> bool {
        match self {
            Place::Tabs { panes, .. } => {
                !panes.is_empty()
                    && panes.iter().all(|p| {
                        let new = !seen.contains(p);
                        seen.push(*p);
                        new
                    })
            }
            Place::Row(of) | Place::Column(of) => {
                !of.is_empty() && of.iter().all(|(s, p)| s.is_finite() && *s > 0.0 && p.sound(seen))
            }
        }
    }

    fn insert(&self, tiles: &mut Tiles<Pane>) -> TileId {
        let (dir, of) = match self {
            Place::Tabs { panes, front } => {
                let ids: Vec<TileId> = panes.iter().map(|p| tiles.insert_pane(*p)).collect();
                let mut tabs = Tabs::new(ids.clone());
                if let Some(id) = ids.get(*front).or(ids.first()) {
                    tabs.set_active(*id);
                }
                return tiles.insert_container(tabs);
            }
            Place::Row(of) => (LinearDir::Horizontal, of),
            Place::Column(of) => (LinearDir::Vertical, of),
        };
        let ids: Vec<(f32, TileId)> = of.iter().map(|(s, p)| (*s, p.insert(tiles))).collect();
        let mut linear = Linear::new(dir, ids.iter().map(|(_, id)| *id).collect());
        for (share, id) in ids {
            linear.shares.set_share(id, share);
        }
        tiles.insert_container(linear)
    }

    fn read(tiles: &Tiles<Pane>, id: TileId) -> Option<Self> {
        let of = match tiles.get(id)? {
            Tile::Pane(p) => return Some(Place::tabs(&[*p])),
            Tile::Container(c) => c,
        };
        match of {
            Container::Tabs(t) => {
                let panes: Vec<Pane> = t.children.iter().filter_map(|c| tiles.get_pane(c).copied()).collect();
                let front = t.active.and_then(|a| tiles.get_pane(&a)).and_then(|a| panes.iter().position(|p| p == a));
                (!panes.is_empty()).then_some(Place::Tabs { panes, front: front.unwrap_or(0) })
            }
            Container::Linear(l) => {
                // Shares that add up to 1, to a thousandth: the same layout
                // always reads the same.
                let all: f32 = l.children.iter().map(|c| l.shares[*c]).sum();
                let of: Vec<(f32, Place)> = l
                    .children
                    .iter()
                    .filter_map(|c| {
                        Some(((l.shares[*c] / all.max(1e-6) * 1000.0).round() / 1000.0, Self::read(tiles, *c)?))
                    })
                    .collect();
                match (l.dir, of.len()) {
                    (_, 0) => None,
                    (LinearDir::Horizontal, _) => Some(Place::Row(of)),
                    (LinearDir::Vertical, _) => Some(Place::Column(of)),
                }
            }
            Container::Grid(g) => {
                let of: Vec<(f32, Place)> = g.children().filter_map(|c| Some((1.0, Self::read(tiles, *c)?))).collect();
                (!of.is_empty()).then_some(Place::Row(of))
            }
        }
    }
}

/// The side panes, in one place.
const SIDE: [Pane; 4] = [Pane::Properties, Pane::Assistant, Pane::Recipes, Pane::History];

/// The workspaces: the layouts in the header's switch (ADR 0064). The first
/// is the one ProtoStar starts in.
pub const WORKSPACES: [&str; 3] = ["Flow", "Focus", "Motion"];

/// The layouts ProtoStar comes with: the workspaces, then the older ones.
pub const BUILT_IN: [&str; 6] = ["Flow", "Focus", "Motion", "Studio", "Canvas", "Animation"];

fn built_in(name: &str) -> Option<Place> {
    let side = Place::tabs(&SIDE);
    let work = Place::tabs(&[Pane::Graph, Pane::Layers]);
    let viewer = Place::tabs(&[Pane::Viewer]);
    Some(match name {
        // The graph the full height, for following a comp down; the viewer
        // over settings laid out across.
        "Flow" => Place::Row(vec![(0.34, work), (0.66, Place::Column(vec![(0.66, viewer), (0.34, side)]))]),
        // The picture as large as it goes, for adjusting it.
        "Focus" => Place::Row(vec![(0.765, Place::Column(vec![(0.7, viewer), (0.3, work)])), (0.235, side)]),
        // The graph, the picture and the settings over a full-width timeline.
        "Motion" => Place::Column(vec![
            (0.68, Place::Row(vec![(0.23, Place::tabs(&[Pane::Graph])), (0.56, viewer), (0.21, side)])),
            (0.32, Place::tabs(&[Pane::Layers])),
        ]),
        // The viewer over the graph, as in Nuke.
        "Studio" => Place::Row(vec![(0.77, Place::Column(vec![(0.56, viewer), (0.44, work)])), (0.23, side)]),
        // The graph the full height, the viewer over the properties.
        "Canvas" => Place::Row(vec![(0.56, work), (0.44, Place::Column(vec![(0.55, viewer), (0.45, side)]))]),
        // The timeline the full width under the viewer, as in After Effects.
        "Animation" => Place::Column(vec![
            (0.58, Place::Row(vec![(0.77, viewer), (0.23, side)])),
            (0.42, Place::tabs(&[Pane::Layers, Pane::Graph])),
        ]),
        _ => return None,
    })
}

/// A layout the artist named.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Named {
    pub name: String,
    pub place: Place,
}

/// A layout as it was left, with its panes moved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Moved {
    name: String,
    own: bool,
    place: Place,
}

/// What the work area shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkView {
    Graph,
    Layers,
    Split,
}

/// Space fills the window with the viewer, Shift+Space with the work area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Focus {
    #[default]
    None,
    Viewer,
    WorkArea,
}

/// What `layout.json` is written as. An older file keeps its assistant
/// settings and starts in the first built-in layout. What a version 2 file
/// gained since (`own`, `under`) is optional, so one written before opens as
/// it was left.
const VERSION: u32 = 2;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    version: u32,
    /// The layout picked last, by name.
    pub current: String,
    /// Whether `current` is one of the artist's own: it may have the name of
    /// one that comes with ProtoStar, if it was named before that was.
    own: Option<bool>,
    /// The share of the window the timeline had under everything, before they
    /// were joined to the graph: splitting them again puts them back there.
    under: Option<f32>,
    /// The panes as they are now, saved or not.
    now: Place,
    /// The artist's own layouts.
    pub saved: Vec<Named>,
    /// Layouts left with their panes moved, as they were left: going back
    /// to one finds it so, until it is reset.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    moved: Vec<Moved>,
    /// A picture of each node's result on its card.
    pub thumbnails: bool,
    /// The viewer's display and view; empty for the config's. They depend
    /// on the monitor, so they are this machine's and not the comp's.
    pub display: String,
    pub view: String,
    /// The playback cache's size in GB; 0 goes by the graphics card.
    pub cache_gb: f64,
    /// Local EXR proxy budget, separate from the GPU cache. Zero is off.
    pub proxy_gb: u32,
    pub look_ahead: bool,
    /// The timeline is arranged by connections, not sources first.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub connections: bool,
    /// The model the assistant uses, by id.
    pub model: String,
    /// How many times a message lets the assistant tune a recipe against
    /// its checks, 0 to 10.
    pub fix_rounds: u32,
    /// What one message may cost, in dollars, once the artist allows its
    /// calls without being asked about each.
    pub message_limit: f64,
    #[serde(skip, default = "no_tree")]
    pub(crate) tree: Tree<Pane>,
}

pub(crate) fn no_tree() -> Tree<Pane> {
    Tree::empty(egui::Id::unique("panes"))
}

fn tree_of(place: &Place) -> Tree<Pane> {
    let mut tiles = Tiles::default();
    let root = place.insert(&mut tiles);
    Tree::new(egui::Id::unique("panes"), root, tiles)
}

impl Default for Layout {
    fn default() -> Self {
        let now = built_in(BUILT_IN[0]).expect("the first layout is built in");
        Self {
            version: 0,
            current: BUILT_IN[0].into(),
            own: Some(false),
            under: None,
            tree: tree_of(&now),
            now,
            saved: Vec::new(),
            moved: Vec::new(),
            thumbnails: true,
            display: String::new(),
            view: String::new(),
            cache_gb: 0.0,
            proxy_gb: 0,
            look_ahead: true,
            connections: false,
            model: crate::claude::MODELS[0].id.into(),
            fix_rounds: 5,
            message_limit: 1.0,
        }
    }
}

impl Layout {
    /// The layout saved at `path`, or the default when there is none or it
    /// can't be read.
    #[must_use]
    pub fn load(path: &Path) -> Self {
        // What isn't said stays unsaid, not the default's, to be told below.
        let read = std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<Json>(&b).ok());
        let says_own = read.as_ref().is_some_and(|j| j["own"].is_boolean());
        let read = read.and_then(|j| serde_json::from_value::<Self>(j).ok());
        let mut l = read.unwrap_or_default();
        if l.version != VERSION {
            let new = Self::default();
            l = Self { model: l.model, fix_rounds: l.fix_rounds, message_limit: l.message_limit, ..new };
        }
        l.version = VERSION;
        l.saved.retain(|n| n.place.sound(&mut Vec::new()));
        l.moved.retain(|n| n.place.sound(&mut Vec::new()));
        if !says_own {
            // Written before the workspaces: a layout of that name is the
            // artist's.
            l.own = Some(l.saved.iter().any(|n| n.name == l.current));
        }
        if !l.now.sound(&mut Vec::new()) {
            l.now = l.stored().or_else(|| built_in(BUILT_IN[0])).expect("the first layout is built in");
        }
        l.tree = tree_of(&l.now);
        l
    }

    /// Saves the layout at `path`, making its folder.
    ///
    /// # Errors
    /// When the file can't be written.
    pub fn save(&mut self, path: &Path) -> std::io::Result<()> {
        self.version = VERSION;
        self.now = self.place();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(path, text + "\n")
    }

    /// The panes as they are on screen.
    #[must_use]
    pub fn place(&self) -> Place {
        self.tree.root().and_then(|r| Place::read(&self.tree.tiles, r)).unwrap_or_else(|| self.now.clone())
    }

    /// Whether the layout in use is one of the artist's own.
    #[must_use]
    pub fn is_own(&self) -> bool {
        self.own.unwrap_or_default()
    }

    /// The layout in use as the artist reads it: one of their own that has
    /// the name of a built-in one says so.
    #[must_use]
    pub fn title(&self) -> String {
        if self.is_own() && built_in(&self.current).is_some() {
            format!("{} (yours)", self.current)
        } else {
            self.current.clone()
        }
    }

    fn own_place(&self, name: &str) -> Option<Place> {
        self.saved.iter().find(|n| n.name == name).map(|n| n.place.clone())
    }

    /// The layout in use, as it was saved.
    fn stored(&self) -> Option<Place> {
        if self.is_own() { self.own_place(&self.current) } else { built_in(&self.current) }
    }

    /// Whether the panes have moved since the current layout was picked or
    /// saved. Which tab is in front is not a change.
    #[must_use]
    pub fn changed(&self) -> bool {
        fn same(a: &Place, b: &Place) -> bool {
            match (a, b) {
                (Place::Tabs { panes: a, .. }, Place::Tabs { panes: b, .. }) => a == b,
                (Place::Row(a), Place::Row(b)) | (Place::Column(a), Place::Column(b)) => {
                    a.len() == b.len() && a.iter().zip(b).all(|((x, a), (y, b))| (x - y).abs() < 0.005 && same(a, b))
                }
                _ => false,
            }
        }
        self.stored().is_none_or(|s| !same(&s, &self.place()))
    }

    /// Switches to a layout by name, as it was left: one that comes with
    /// ProtoStar, or else the artist's.
    pub fn switch(&mut self, name: &str) {
        match built_in(name) {
            Some(p) => self.take(name, p, false),
            None => self.switch_own(name),
        }
    }

    /// Switches to one of the artist's own layouts, whatever its name.
    pub fn switch_own(&mut self, name: &str) {
        if let Some(p) = self.own_place(name) {
            self.take(name, p, true);
        }
    }

    /// The current layout as it was saved, or as it comes.
    pub fn reset(&mut self) {
        let (name, own) = (self.current.clone(), self.is_own());
        self.moved.retain(|m| (&m.name, m.own) != (&name, own));
        if let Some(p) = self.stored() {
            self.arrange(&name, p, own);
        }
    }

    fn take(&mut self, name: &str, p: Place, own: bool) {
        if self.current == name && self.is_own() == own {
            // Here already: the panes stay as they are.
            return;
        }
        let (left, was_own) = (self.current.clone(), self.is_own());
        self.moved.retain(|m| (&m.name, m.own) != (&left, was_own));
        if self.changed() && self.stored().is_some() {
            self.moved.push(Moved { name: left, own: was_own, place: self.place() });
        }
        let p = self.moved.iter().find(|m| m.name == name && m.own == own).map_or(p, |m| m.place.clone());
        self.arrange(name, p, own);
    }

    fn arrange(&mut self, name: &str, p: Place, own: bool) {
        self.tree = tree_of(&p);
        self.now = p;
        self.current = name.to_owned();
        (self.own, self.under) = (Some(own), None);
    }

    /// Keeps the panes as they are under `name`, over a layout of the
    /// artist's with that name.
    ///
    /// # Errors
    /// When the name is empty or one of ProtoStar's own.
    pub fn keep(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Give the layout a name.".into());
        }
        // One of the artist's may have the name from before it was taken.
        if BUILT_IN.iter().any(|b| b.eq_ignore_ascii_case(name)) && self.own_place(name).is_none() {
            return Err(format!("{name} comes with ProtoStar. Pick another name."));
        }
        let place = self.place();
        match self.saved.iter_mut().find(|n| n.name == name) {
            Some(n) => n.place = place,
            None => self.saved.push(Named { name: name.to_owned(), place }),
        }
        self.moved.retain(|m| !m.own || m.name != name);
        self.current = name.to_owned();
        self.own = Some(true);
        Ok(())
    }

    /// Forgets one of the artist's layouts. The panes stay where they are.
    pub fn forget(&mut self, name: &str) {
        self.saved.retain(|n| n.name != name);
        self.moved.retain(|m| !m.own || m.name != name);
    }

    fn tile(&self, pane: Pane) -> Option<TileId> {
        self.tree.tiles.find_pane(&pane)
    }

    /// Whether the layout has `pane`, in front or behind another tab.
    #[must_use]
    pub fn has(&self, pane: Pane) -> bool {
        self.tile(pane).is_some()
    }

    /// Whether `pane` is on screen: the front tab where it is.
    #[must_use]
    pub fn shows(&self, pane: Pane) -> bool {
        self.tile(pane).is_some_and(|id| self.tree.active_tiles().contains(&id))
    }

    /// Brings `pane` to the front, opening it beside its like when the
    /// layout doesn't have it.
    pub fn show(&mut self, pane: Pane) {
        if !self.has(pane) {
            let id = self.tree.tiles.insert_pane(pane);
            let beside = pane.company().iter().find_map(|p| self.tile(*p)).and_then(|t| self.tree.tiles.parent_of(t));
            match beside {
                Some(tabs) => self.tree.move_tile_to_container(id, tabs, usize::MAX, false),
                None => self.put_beside_all(id, LinearDir::Horizontal, if pane == Pane::Viewer { 0.5 } else { 0.25 }),
            }
        }
        self.tree.make_active(|_, t| matches!(t, Tile::Pane(p) if *p == pane));
    }

    /// Puts a tile after everything there is, with `share` of the window.
    fn put_beside_all(&mut self, id: TileId, dir: LinearDir, share: f32) {
        let tab = self.tree.tiles.insert_tab_tile(vec![id]);
        let root = match self.tree.root() {
            Some(r) => self.tree.tiles.insert_container(Linear::new_binary(dir, [r, tab], 1.0 - share)),
            None => tab,
        };
        self.tree.root = Some(root);
    }

    /// Takes `pane` off the screen.
    pub fn hide(&mut self, pane: Pane) {
        if let Some(id) = self.tile(pane) {
            self.tree.remove_recursively(id);
            self.tidy();
        }
    }

    /// Takes away what moving panes left empty.
    fn tidy(&mut self) {
        self.tree.simplify(&SIMPLIFY);
    }

    /// Shows the graph, the timeline, or one above the other.
    pub fn view(&mut self, v: WorkView) {
        self.show(if v == WorkView::Layers { Pane::Layers } else { Pane::Graph });
        let tiles = &self.tree.tiles;
        let (Some(graph), Some(layers)) = (self.tile(Pane::Graph), self.tile(Pane::Layers)) else {
            if v == WorkView::Split {
                self.show(Pane::Layers);
                self.view(v);
            }
            return;
        };
        let (Some(a), Some(b)) = (tiles.parent_of(graph), tiles.parent_of(layers)) else { return };
        if v == WorkView::Split {
            if a == b {
                if let Some(share) = self.under.take() {
                    // They were under everything: back there.
                    self.tree.remove_recursively(layers);
                    self.tidy();
                    let layers = self.tree.tiles.insert_pane(Pane::Layers);
                    self.put_beside_all(layers, LinearDir::Vertical, share);
                    self.tree.make_active(|id, _| id == graph);
                    return;
                }
                // The timeline goes under the tabs the graph is in.
                let Some(holder) = tiles.parent_of(a) else {
                    self.tree.remove_recursively(layers);
                    let layers = self.tree.tiles.insert_pane(Pane::Layers);
                    self.put_beside_all(layers, LinearDir::Vertical, 0.45);
                    return;
                };
                if let Some(Tile::Container(c)) = self.tree.tiles.get_mut(a) {
                    c.remove_child(layers);
                }
                let under = self.tree.tiles.insert_tab_tile(vec![layers]);
                let share = match self.tree.tiles.get(holder) {
                    Some(Tile::Container(Container::Linear(l))) => l.shares[a],
                    _ => 1.0,
                };
                let both = self.tree.tiles.insert_container(Linear::new_binary(LinearDir::Vertical, [a, under], 0.55));
                if let Some(Tile::Container(c)) = self.tree.tiles.get_mut(holder) {
                    let _ = c.replace_child(a, both);
                    if let Container::Linear(l) = c {
                        l.shares.set_share(both, share);
                    }
                }
                self.tree.make_active(|id, _| id == graph);
            }
        } else if let Some(share) = self.layers_under(b)
            && a != b
        {
            // The timeline is under everything, as in Motion: it goes in with
            // the graph, and splitting puts them back.
            let front = if v == WorkView::Graph { graph } else { layers };
            self.tree.move_tile_to_container(layers, a, usize::MAX, false);
            self.tree.make_active(|id, _| id == front);
            self.tidy();
            self.under = Some(share);
        } else if a != b && tiles.parent_of(a) == tiles.parent_of(b) {
            // Split before: back together.
            let front = if v == WorkView::Graph { graph } else { layers };
            self.tree.move_tile_to_container(layers, a, usize::MAX, false);
            self.tree.make_active(|id, _| id == front);
            self.tidy();
        }
    }
}

impl Layout {
    /// The share of the window the timeline's tabs have, when they hold only
    /// it and are the lower of two parts of the whole window, with
    /// the graph in a row over them.
    fn layers_under(&self, tabs: TileId) -> Option<f32> {
        let tiles = &self.tree.tiles;
        let Some(Tile::Container(Container::Tabs(t))) = tiles.get(tabs) else { return None };
        let Some(Tile::Container(Container::Linear(l))) = self.tree.root().and_then(|r| tiles.get(r)) else {
            return None;
        };
        let [over, under] = l.children[..] else { return None };
        let row =
            matches!(tiles.get(over), Some(Tile::Container(Container::Linear(o))) if o.dir == LinearDir::Horizontal);
        (l.dir == LinearDir::Vertical && under == tabs && t.children.len() == 1 && row)
            .then(|| l.shares[under] / (l.shares[over] + l.shares[under]).max(1e-6))
    }
}

/// Every pane keeps its tab, so it can be picked up and moved.
pub(crate) const SIMPLIFY: egui_tiles::SimplificationOptions = egui_tiles::SimplificationOptions {
    all_panes_must_have_tabs: true,
    // A split of the graph over the timeline stays a split of its own, so it
    // can be undone.
    join_nested_linear_containers: false,
    prune_empty_tabs: true,
    prune_empty_containers: true,
    prune_single_child_tabs: true,
    prune_single_child_containers: true,
    flatten_tabs_in_tabs: true,
};

/// This machine's `layout.json`: in ProtoStar's folder of the user's
/// configuration (`%APPDATA%`, `$XDG_CONFIG_HOME` or `~/.config`).
#[must_use]
pub fn default_path() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("ProtoStar").join("layout.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layout_is_named_and_comes_back() {
        let dir = std::env::temp_dir().join(format!("protostar-layout-{}", std::process::id()));
        let path = dir.join("layout.json");
        let mut l = Layout::load(&path);
        assert_eq!(l.current, "Flow", "the first run starts in Flow");
        assert!(!l.changed() && l.shows(Pane::Graph) && l.shows(Pane::Viewer) && l.shows(Pane::Properties));
        l.switch("Studio");
        l.hide(Pane::History);
        l.view(WorkView::Split);
        assert!(l.changed() && l.shows(Pane::Graph) && l.shows(Pane::Layers) && !l.has(Pane::History));
        assert!(l.keep("studio").is_err(), "a built-in name isn't taken over");
        l.keep("Keying").unwrap();
        assert!(!l.changed());
        l.save(&path).unwrap();

        let mut l = Layout::load(&path);
        assert_eq!(l.current, "Keying");
        assert!(!l.changed() && l.shows(Pane::Layers) && !l.has(Pane::History));
        l.switch("Animation");
        assert!(l.shows(Pane::Layers) && !l.shows(Pane::Graph) && l.has(Pane::History));
        l.switch("Keying");
        assert!(!l.has(Pane::History));
        l.forget("Keying");
        assert!(l.saved.is_empty() && l.changed());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn moved_panes_stay_until_the_layout_is_reset() {
        let dir = std::env::temp_dir().join(format!("protostar-layout-moved-{}", std::process::id()));
        let path = dir.join("layout.json");
        let mut l = Layout::default();
        l.hide(Pane::History);
        let left = l.place();
        l.switch("Flow");
        assert_eq!(l.place(), left, "picking it again moves nothing");
        l.switch("Focus");
        assert!(!l.changed());
        l.save(&path).unwrap();
        let mut l = Layout::load(&path);
        l.switch("Flow");
        assert!(l.changed() && l.place() == left, "as it was left, also after a restart");
        l.reset();
        assert_eq!((l.place(), l.changed()), (built_in("Flow").unwrap(), false));
        l.switch("Focus");
        l.switch("Flow");
        assert!(!l.changed());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_built_in_layout_has_every_pane_once() {
        for name in BUILT_IN {
            let mut seen = Vec::new();
            assert!(built_in(name).unwrap().sound(&mut seen), "{name}");
            seen.sort();
            assert_eq!(seen, Pane::ALL, "{name}");
        }
    }

    #[test]
    fn the_graph_and_layers_split_and_join() {
        for name in BUILT_IN.into_iter().filter(|n| *n != "Motion") {
            let mut l = Layout::default();
            l.switch(name);
            let before = l.place();
            l.view(WorkView::Split);
            assert!(l.shows(Pane::Graph) && l.shows(Pane::Layers), "{name}: {:?}", l.place());
            l.view(WorkView::Layers);
            assert!(!l.shows(Pane::Graph) && l.shows(Pane::Layers), "{name}");
            l.view(WorkView::Split);
            l.view(WorkView::Graph);
            assert!(l.shows(Pane::Graph) && !l.shows(Pane::Layers), "{name}: {:?}", l.place());
            let panes = |p: &Place| format!("{p:?}").matches("Tabs").count();
            assert_eq!(panes(&l.place()), panes(&before), "{name}");
        }
    }

    #[test]
    fn an_old_file_keeps_its_assistant_settings() {
        let dir = std::env::temp_dir().join(format!("protostar-layout-old-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("layout.json");
        std::fs::write(&path, r#"{"arrangement": "canvas", "thumbnails": false, "fix_rounds": 2, "model": "m"}"#)
            .unwrap();
        let l = Layout::load(&path);
        assert_eq!((l.current.as_str(), l.fix_rounds, l.model.as_str(), l.thumbnails), ("Flow", 2, "m", true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn motions_timeline_joins_the_graph_and_goes_back_under_everything() {
        let mut l = Layout::default();
        l.switch("Motion");
        assert!(l.shows(Pane::Graph) && l.shows(Pane::Layers) && l.shows(Pane::Viewer) && l.shows(Pane::Properties));
        let before = l.place();
        l.view(WorkView::Split);
        assert_eq!(l.place(), before, "it is split already");
        for (v, graph) in [(WorkView::Graph, true), (WorkView::Layers, false), (WorkView::Graph, true)] {
            l.view(v);
            assert_eq!((l.shows(Pane::Graph), l.shows(Pane::Layers)), (graph, !graph), "{:?}", l.place());
            assert!(l.shows(Pane::Viewer) && l.shows(Pane::Properties));
        }
        l.view(WorkView::Split);
        assert!(!l.changed(), "{:?}", l.place());
        // From Flow, splitting puts them one over the other in the graph's
        // place, whatever Motion did before.
        l.view(WorkView::Graph);
        l.switch("Flow");
        l.view(WorkView::Split);
        let Place::Row(of) = l.place() else { panic!() };
        assert!(matches!(&of[0].1, Place::Column(c) if c.len() == 2), "{of:?}");
    }

    /// A `layout.json` as the app before the workspaces wrote it.
    fn before(name: &str, current: &str, now: &Place, saved: &[(&str, &Place)]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("protostar-layout-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let saved: Vec<Json> = saved.iter().map(|(n, p)| serde_json::json!({"name": n, "place": p})).collect();
        let file = serde_json::json!({
            "version": 2, "current": current, "now": now, "saved": saved, "thumbnails": false,
            "display": "sRGB", "view": "Filmic", "model": "m", "fix_rounds": 3, "message_limit": 2.5
        });
        let path = dir.join("layout.json");
        std::fs::write(&path, file.to_string()).unwrap();
        path
    }

    #[test]
    fn a_layout_from_before_the_workspaces_opens_as_it_was_left() {
        // Studio, with a pane closed and a width dragged.
        let mut was = Layout::default();
        was.switch("Studio");
        was.hide(Pane::Recipes);
        let now = was.place();
        let path = before("kept", "Studio", &now, &[("Keying", &built_in("Canvas").unwrap())]);
        let mut l = Layout::load(&path);
        assert_eq!((l.current.as_str(), l.place()), ("Studio", now), "not moved to Flow");
        assert!(l.changed() && !l.is_own());
        assert_eq!((l.thumbnails, l.display.as_str(), l.view.as_str()), (false, "sRGB", "Filmic"));
        assert_eq!((l.model.as_str(), l.fix_rounds, l.message_limit), ("m", 3, 2.5));
        assert_eq!(l.saved.len(), 1);
        // Through a workspace, a save and a load, and the rest is still there.
        l.switch("Motion");
        l.save(&path).unwrap();
        let mut l = Layout::load(&path);
        assert!(l.current == "Motion" && !l.changed() && !l.thumbnails);
        l.switch("Keying");
        assert!(l.is_own() && !l.changed());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_layout_the_artist_called_flow_is_still_theirs() {
        let theirs = built_in("Canvas").unwrap();
        let path = before("clash", "Flow", &theirs, &[("Flow", &theirs)]);
        let mut l = Layout::load(&path);
        assert!(l.is_own() && !l.changed(), "theirs, as it was left");
        assert_eq!(l.title(), "Flow (yours)");
        l.switch("Flow");
        assert!(!l.is_own() && !l.changed(), "the switch's is ProtoStar's");
        assert_eq!((l.place(), l.title().as_str()), (built_in("Flow").unwrap(), "Flow"));
        l.save(&path).unwrap();
        let mut l = Layout::load(&path);
        assert!(!l.is_own() && l.place() == built_in("Flow").unwrap(), "which of the two is kept");
        l.switch_own("Flow");
        assert_eq!(l.place(), theirs);
        l.hide(Pane::History);
        l.keep("Flow").unwrap();
        assert!(!l.changed() && l.saved.len() == 1, "it is saved over, not doubled");
        assert!(l.keep("Motion").is_err() && l.keep("focus").is_err());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
