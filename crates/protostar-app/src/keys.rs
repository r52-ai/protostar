// SPDX-License-Identifier: MIT OR Apache-2.0
//! Keys (ui-design.md, Keys): every action the app has a key for, with its
//! default. A key runs an action; an action that edits the comp sends a
//! command, as a click would. The command bar shows each action's key.
//!
//! While the graph has focus its own keys come first, Nuke's node graph
//! keys: R adds a Read, M a Merge, Shift+X swaps A and B. Elsewhere the same
//! letters do what they do in the viewer: R shows red.

use egui::{Key, Modifiers};

/// What a key does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    CommandBar,
    /// Show the selected node in a slot, or show the slot.
    Slot(u8),
    Wipe,
    FocusViewer,
    FocusWorkArea,
    Escape,
    Undo,
    Redo,
    Save,
    SaveVersion,
    New,
    Open,
    PrevFrame,
    NextFrame,
    /// To the key before or after, of the selected nodes.
    PrevKey,
    NextKey,
    /// Play, or stop.
    Play,
    PlayBack,
    /// Buffer enough of the range to play while the rest renders.
    PlayWhenReady,
    /// Render the range into the playback cache, or stop.
    CacheRange,
    ClearCache,
    /// Start or end the play range at the playhead.
    RangeIn,
    RangeOut,
    /// Show the timeline's keys as curves, or back.
    Curves,
    /// Ease the picked keys.
    Ease,
    EaseIn,
    EaseOut,
    UpdateViewer,
    CycleUpdate,
    ViewGraph,
    ViewLayers,
    ViewSplit,
    Disable,
    /// Remove the selected nodes.
    Delete,
    Duplicate,
    /// Put the selected nodes in a group.
    Group,
    /// Open the selected group.
    Enter,
    FrameSelected,
    FrameAll,
    AddBackdrop,
    /// Open the inspector on Properties.
    ShowProperties,
    /// Render the selected Write, or the comp's only one.
    Render,
    /// Set or remove a key on the parameter last edited.
    SetKey,
    ChannelRed,
    ChannelGreen,
    ChannelBlue,
    ChannelAlpha,
    ChannelLuma,
    /// Learn mode's column, on or off.
    Learn,
    /// Add a node of this type after the selected one.
    AddNode(&'static str),
    /// Swap the selected nodes' first two inputs: a Merge's A and B.
    SwapInputs,
    /// Switch to a workspace, by name.
    Workspace(&'static str),
}

/// The graph's node keys, as in Nuke's node graph: the key, the type, and
/// what the menus call it.
pub const NODE_KEYS: [(Key, &str, &str); 10] = [
    (Key::R, "protostar.read", "Read"),
    (Key::W, "protostar.write", "Write"),
    (Key::M, "protostar.merge", "Merge"),
    (Key::B, "protostar.blur", "Blur"),
    (Key::T, "protostar.transform", "Transform"),
    (Key::G, "protostar.grade", "Grade"),
    (Key::O, "protostar.roto", "Roto"),
    // Nuke's RotoPaint; Roto draws the shapes here.
    (Key::P, "protostar.roto", "Roto"),
    // Nuke's Copy, which copies the alpha by default.
    (Key::K, "protostar.copy-matte", "CopyMatte"),
    // A joint in a wire, after the selected node.
    (Key::Period, "protostar.dot", "Dot"),
];

impl Action {
    /// What the command bar and menus call it.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Action::CommandBar => "Command bar".into(),
            Action::Slot(n) => format!("View in slot {n}"),
            Action::Wipe => "Wipe".into(),
            Action::FocusViewer => "Focus the viewer".into(),
            Action::FocusWorkArea => "Fill the window with the work area".into(),
            Action::Escape => "Close, go up, cancel".into(),
            Action::Undo => "Undo".into(),
            Action::Redo => "Redo".into(),
            Action::Save => "Save".into(),
            Action::SaveVersion => "Save a new version".into(),
            Action::New => "New comp".into(),
            Action::Open => "Open…".into(),
            Action::PrevFrame => "Previous frame".into(),
            Action::NextFrame => "Next frame".into(),
            Action::PrevKey => "Previous key".into(),
            Action::NextKey => "Next key".into(),
            Action::Play => "Play or stop".into(),
            Action::PlayBack => "Play backwards".into(),
            Action::PlayWhenReady => "Play when ready".into(),
            Action::CacheRange => "Cache the range".into(),
            Action::ClearCache => "Clear cache".into(),
            Action::RangeIn => "Start the play range here".into(),
            Action::RangeOut => "End the play range here".into(),
            Action::Curves => "Keys or curves".into(),
            Action::Ease => "Ease the keys".into(),
            Action::EaseIn => "Ease into the keys".into(),
            Action::EaseOut => "Ease out of the keys".into(),
            Action::UpdateViewer => "Update the viewer".into(),
            Action::CycleUpdate => "Cycle the update mode".into(),
            Action::ViewGraph => "Graph".into(),
            Action::ViewLayers => "Timeline".into(),
            Action::ViewSplit => "Graph over timeline".into(),
            Action::Disable => "Disable selected".into(),
            Action::Delete => "Delete selected".into(),
            Action::Duplicate => "Duplicate selected".into(),
            Action::Group => "Group selected".into(),
            Action::Enter => "Open the group".into(),
            Action::FrameSelected => "Frame selected".into(),
            Action::FrameAll => "Frame all".into(),
            Action::AddBackdrop => "Add a backdrop".into(),
            Action::ShowProperties => "Properties".into(),
            Action::Render => "Render the Write".into(),
            Action::SetKey => "Set a key".into(),
            Action::ChannelRed => "Show red".into(),
            Action::ChannelGreen => "Show green".into(),
            Action::ChannelBlue => "Show blue".into(),
            Action::ChannelAlpha => "Show alpha".into(),
            Action::ChannelLuma => "Show luminance".into(),
            Action::Learn => "Learn mode".into(),
            Action::AddNode(ty) => {
                let name = NODE_KEYS.iter().find(|(_, t, _)| *t == ty).map_or(ty, |(_, _, l)| l);
                format!("Add {name}")
            }
            Action::SwapInputs => "Swap A and B".into(),
            Action::Workspace(n) => format!("{n} workspace"),
        }
    }
}

/// A key with its modifiers, matched exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub key: Key,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl Shortcut {
    const fn plain(key: Key) -> Self {
        Self { key, ctrl: false, shift: false, alt: false }
    }
    const fn ctrl(key: Key) -> Self {
        Self { key, ctrl: true, shift: false, alt: false }
    }
    const fn shift(key: Key) -> Self {
        Self { key, ctrl: false, shift: true, alt: false }
    }
    const fn alt(key: Key) -> Self {
        Self { key, ctrl: false, shift: false, alt: true }
    }

    fn modifiers(self) -> Modifiers {
        Modifiers { alt: self.alt, ctrl: self.ctrl, shift: self.shift, mac_cmd: false, command: self.ctrl }
    }

    /// As the command bar shows it: `Ctrl+Shift+Z`.
    #[must_use]
    pub fn text(self) -> String {
        let mut s = String::new();
        for (on, name) in [(self.ctrl, "Ctrl+"), (self.alt, "Alt+"), (self.shift, "Shift+")] {
            if on {
                s.push_str(name);
            }
        }
        s.push_str(match self.key {
            Key::ArrowLeft => "←",
            Key::ArrowRight => "→",
            k => k.name(),
        });
        s
    }
}

/// The bindings, in the order they are tried.
#[derive(Clone, Debug)]
pub struct Keys {
    bindings: Vec<(Shortcut, Action)>,
    /// Tried first while the graph has focus.
    graph: Vec<(Shortcut, Action)>,
}

impl Default for Keys {
    fn default() -> Self {
        use Shortcut as S;
        let digits = [
            Key::Num0,
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
        ];
        let mut bindings = vec![
            (S { key: Key::Z, ctrl: true, shift: true, alt: false }, Action::Redo),
            (S::ctrl(Key::Z), Action::Undo),
            (S { key: Key::S, ctrl: true, shift: false, alt: true }, Action::SaveVersion),
            (S::ctrl(Key::S), Action::Save),
            (S::ctrl(Key::N), Action::New),
            (S::ctrl(Key::O), Action::Open),
            (S::plain(Key::Tab), Action::CommandBar),
            (S::shift(Key::Space), Action::FocusWorkArea),
            (S::plain(Key::Space), Action::FocusViewer),
            (S::plain(Key::Escape), Action::Escape),
            (S::plain(Key::W), Action::Wipe),
            (S::plain(Key::ArrowLeft), Action::PrevFrame),
            (S::plain(Key::ArrowRight), Action::NextFrame),
            (S::shift(Key::ArrowLeft), Action::PrevKey),
            (S::shift(Key::ArrowRight), Action::NextKey),
            (S::shift(Key::P), Action::PlayBack),
            (S::ctrl(Key::P), Action::PlayWhenReady),
            (S::plain(Key::P), Action::Play),
            (S::plain(Key::I), Action::RangeIn),
            (S::plain(Key::O), Action::RangeOut),
            (S::plain(Key::C), Action::Curves),
            (S { key: Key::F9, ctrl: true, shift: true, alt: false }, Action::EaseOut),
            (S::shift(Key::F9), Action::EaseIn),
            (S::plain(Key::F9), Action::Ease),
            (S::shift(Key::U), Action::CycleUpdate),
            (S::plain(Key::U), Action::UpdateViewer),
            (S::alt(Key::Num1), Action::ViewGraph),
            (S::alt(Key::Num2), Action::ViewLayers),
            (S::alt(Key::Num3), Action::ViewSplit),
            (S::plain(Key::D), Action::Disable),
            (S::plain(Key::Delete), Action::Delete),
            (S::ctrl(Key::D), Action::Duplicate),
            (S::ctrl(Key::G), Action::Group),
            (S::plain(Key::Enter), Action::Enter),
            (S::shift(Key::F), Action::FrameAll),
            (S::plain(Key::F), Action::FrameSelected),
            (S::plain(Key::F7), Action::Render),
            (S::plain(Key::K), Action::SetKey),
            (S::plain(Key::R), Action::ChannelRed),
            (S::plain(Key::G), Action::ChannelGreen),
            (S::plain(Key::B), Action::ChannelBlue),
            (S::plain(Key::A), Action::ChannelAlpha),
            (S::plain(Key::Y), Action::ChannelLuma),
            (S::plain(Key::L), Action::Learn),
        ];
        for (n, k) in digits.into_iter().enumerate() {
            bindings.push((S::plain(k), Action::Slot(n as u8)));
        }
        let mut graph = vec![(S::shift(Key::X), Action::SwapInputs)];
        graph.extend(NODE_KEYS.iter().map(|(k, ty, _)| (S::plain(*k), Action::AddNode(ty))));
        Self { bindings, graph }
    }
}

impl Keys {
    /// The key for `action`, if it has one.
    #[must_use]
    pub fn shortcut(&self, action: Action) -> Option<Shortcut> {
        self.bindings.iter().chain(&self.graph).find(|(_, a)| *a == action).map(|(s, _)| *s)
    }

    /// The graph's key that adds a node of type `id`, if there is one.
    #[must_use]
    pub fn node_key(&self, id: &str) -> Option<Shortcut> {
        self.graph.iter().find(|(_, a)| matches!(a, Action::AddNode(t) if *t == id)).map(|(s, _)| *s)
    }

    /// Gives `action` the key `shortcut`, taking it from any action that had it.
    pub fn bind(&mut self, shortcut: Shortcut, action: Action) {
        self.bindings.retain(|(s, a)| *s != shortcut && *a != action);
        self.bindings.insert(0, (shortcut, action));
    }

    /// The actions pressed this frame, taken out of the input so egui
    /// doesn't act on them too. With `in_graph`, the graph's keys win.
    pub fn pressed(&self, ctx: &egui::Context, in_graph: bool) -> Vec<Action> {
        // egui ignores extra Shift and Alt, so the keys with the most
        // modifiers go first: Shift+U is taken before U can match it. The
        // sort keeps the graph's keys ahead of the same key's other use.
        let graph = if in_graph { &self.graph[..] } else { &[] };
        let mut order: Vec<&(Shortcut, Action)> = graph.iter().chain(&self.bindings).collect();
        order.sort_by_key(|(s, _)| std::cmp::Reverse(u8::from(s.ctrl) + u8::from(s.shift) + u8::from(s.alt)));
        let mut out = Vec::new();
        ctx.input_mut(|i| {
            for (s, a) in order {
                if i.consume_key(s.modifiers(), s.key) {
                    out.push(*a);
                }
            }
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_in_the_spec_has_its_key() {
        let k = Keys::default();
        let text = |a| k.shortcut(a).map(Shortcut::text);
        assert_eq!(text(Action::Redo).as_deref(), Some("Ctrl+Shift+Z"));
        assert_eq!(text(Action::SaveVersion).as_deref(), Some("Ctrl+Alt+S"));
        assert_eq!(text(Action::Slot(0)).as_deref(), Some("0"));
        assert_eq!(text(Action::ViewSplit).as_deref(), Some("Alt+3"));
        assert_eq!(text(Action::Group).as_deref(), Some("Ctrl+G"));
        assert_eq!(text(Action::FrameAll).as_deref(), Some("Shift+F"));
        assert_eq!(text(Action::Render).as_deref(), Some("F7"));
        assert_eq!(text(Action::SetKey).as_deref(), Some("K"));
        assert_eq!(text(Action::NextKey).as_deref(), Some("Shift+→"));
        assert_eq!(text(Action::Curves).as_deref(), Some("C"));
        assert_eq!(text(Action::EaseOut).as_deref(), Some("Ctrl+Shift+F9"));
        assert_eq!(text(Action::Play).as_deref(), Some("P"));
        assert_eq!(text(Action::PlayWhenReady).as_deref(), Some("Ctrl+P"));
        assert_eq!(text(Action::CycleUpdate).as_deref(), Some("Shift+U"));
    }

    #[test]
    fn the_graph_has_nukes_node_keys() {
        let k = Keys::default();
        let text = |a| k.shortcut(a).map(Shortcut::text);
        assert_eq!(text(Action::AddNode("protostar.read")).as_deref(), Some("R"));
        assert_eq!(text(Action::AddNode("protostar.merge")).as_deref(), Some("M"));
        assert_eq!(text(Action::SwapInputs).as_deref(), Some("Shift+X"));
        assert_eq!(k.node_key("protostar.blur").map(Shortcut::text).as_deref(), Some("B"));
        assert_eq!(Action::AddNode("protostar.transform").label(), "Add Transform");
        // R still shows red where the graph doesn't have focus.
        assert_eq!(text(Action::ChannelRed).as_deref(), Some("R"));
    }

    #[test]
    fn binding_a_key_takes_it_from_its_old_action() {
        let mut k = Keys::default();
        k.bind(Shortcut::plain(Key::W), Action::Disable);
        assert_eq!(k.shortcut(Action::Disable), Some(Shortcut::plain(Key::W)));
        assert_eq!(k.shortcut(Action::Wipe), None);
    }
}
