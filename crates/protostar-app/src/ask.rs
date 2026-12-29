// SPDX-License-Identifier: MIT OR Apache-2.0
//! What a panel asks of the app. Panels read the comp and never change it
//! (ADR 0045): they hand back these, and the app sends the commands.

use egui::Pos2;
use protostar_graph::{Id, Level, Source};
use serde_json::Value as Json;

use crate::fields::FieldKey;
use crate::keys::Action;

#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Send this request. `at` is where on screen a refusal shows; without
    /// it, under the header.
    Send {
        request: Json,
        at: Option<Pos2>,
    },
    /// Send these as one undo step; if one is refused, none lands.
    Together {
        label: String,
        requests: Vec<Json>,
        at: Option<Pos2>,
    },
    /// A typed value was finished: a refusal goes back under its field.
    Typed {
        field: FieldKey,
        request: Json,
    },
    /// A drag on `what` has a new value. The app opens a transaction at the
    /// first and commits it when the pointer is let go.
    Drag {
        what: String,
        request: Json,
    },
    /// A key or the wheel stepped `what`. A run of steps undoes as one.
    Step {
        what: String,
        request: Json,
    },
    /// A drag whose whole effect so far, from where it began, is these:
    /// the app takes back what the drag did last and sends them. For edits
    /// that say how far, such as `key.move`, and for several at once.
    Redrag {
        what: String,
        requests: Vec<Json>,
    },
    /// Select these nodes, the last one leading.
    Select(Vec<Id>),
    /// Select these nodes, keeping the picked keys, which are theirs.
    SelectWithKeys(Vec<Id>),
    /// This parameter was edited other than by its field: K keys it.
    Touched {
        node: Id,
        param: String,
    },
    /// Set the play range.
    Range([i64; 2]),
    /// Show this graph level.
    Level(Level),
    /// Move the playhead.
    Frame(f64),
    /// Run an action, as its key would.
    Act(Action),
    /// Open a recipe's slot form; the group goes at the position, if given.
    Recipe {
        id: String,
        pos: Option<[f64; 2]>,
    },
    /// Choose a comp-wide display LUT.
    BrowseLut,
    /// Ask for a file for a parameter.
    Browse {
        node: Id,
        param: String,
    },
    /// Pick footage for a new Read.
    NewRead,
    /// Add a node of this type after the selection.
    Add(String),
    /// Confirm before replacing the Write's LUT bake with Rec.709.
    ConfirmYouTube(Id),
    /// Render a Write's frames, first to last.
    Render {
        node: Id,
        first: i64,
        last: i64,
    },
    /// Give a Read these files.
    Footage {
        node: Id,
        path: String,
    },
    /// Draw this change set's ghosts.
    ShowChangeset(String),
    /// Discard this proposal: the artist will do it by hand.
    ByHand(String),
    /// Stage these in a change set of the artist's own and compare it.
    Stage {
        label: String,
        requests: Vec<Json>,
    },
    /// Say what this setting does, under the node's settings.
    Explain {
        node: Id,
        param: String,
    },
    /// Show a node type's guide in the Learn column.
    Guide(String),
    /// Do this with a Roto's shapes ([`crate::roto`]).
    Roto {
        node: Id,
        act: crate::roto::Act,
    },
    /// Add an Invert Alpha after `from`: a new branch, or in the one wire
    /// into this node's input (ADR 0067).
    InvertAlpha {
        from: Source,
        into: Option<(Id, String)>,
    },
    /// Show a node in the viewer.
    View(Id),
    /// Pause, select and view this tracker for point placement.
    ShowTracker(Id),
    /// Pause and show a selected clone tool for source picking.
    ShowPaint(Id),
    /// Add one linked inverse, coordinate branch or STMap and view the new node.
    AddLensBranch(Json),
    /// Analyse the selected points to this inclusive frame.
    Track {
        node: Id,
        end: i64,
    },
    CancelTrack,
    /// Add a new motion node, keeping the tracker selected.
    ExportTracks {
        node: Id,
        request: Json,
    },
    /// Pick an upstream colour for Keyer or HueCorrect.
    SampleSource(Id),
    /// Arm a plate sample for the specified Grain. None dismisses it.
    PickGrain(Option<Id>),
    /// Measure alpha over the node's actual format once.
    MeasureCoverage(Id),
    /// The same, at one of its image layers.
    ViewLayer {
        node: Id,
        layer: String,
    },
    /// Keep Properties on this node whatever is selected; `None` lets it
    /// follow the selection again.
    Pin(Option<Id>),
    /// Run a recipe group's checks.
    Checks(Id),
    /// Show where a check of `group` failed: the frame, and the region in
    /// pixels. One that ran on a change set is shown on its staged copy.
    Look {
        group: Id,
        frame: f64,
        region: Option<[f64; 4]>,
        changeset: Option<String>,
    },
}

impl Ask {
    #[must_use]
    pub fn send(request: Json) -> Self {
        Ask::Send { request, at: None }
    }
}
