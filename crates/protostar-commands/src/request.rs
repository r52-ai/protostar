// SPDX-License-Identifier: MIT OR Apache-2.0
//! Every request the command layer takes, as Rust types: commands, queries
//! and the calls that are not commands (command-api.md). Their JSON Schema
//! comes from these types, and the CLI, MCP tools and Python methods are
//! generated from that schema.

use std::collections::BTreeMap;

use protostar_graph::comp::{ColourSettings, Format, Frames};
use protostar_graph::{Ease, Id, Interp, ParamValue, Plain, Target, TypeRef, UpdateMode};
use schemars::{JsonSchema, Schema, schema_for};
use serde::{Deserialize, Serialize};

use crate::library::Draft;

/// What kind of request it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Changes the comp, enters the undo log and returns a diff.
    Command,
    /// Reads the comp; never changes it.
    Query,
    /// Changes the session, files or the log's state, not the comp's contents.
    Call,
}

/// One request in the catalog.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    /// As the API writes it: `node.add`.
    pub name: &'static str,
    pub kind: Kind,
    /// One line, for help and tool descriptions.
    pub doc: &'static str,
    /// The JSON Schema of its arguments.
    pub schema: fn() -> Schema,
}

fn schema_of<T: JsonSchema>() -> Schema {
    schema_for!(T)
}

macro_rules! requests {
    ($( $name:literal => $variant:ident($args:ty), $kind:ident, $doc:literal; )*) => {
        /// A request: `cmd` names it, the other fields are its arguments.
        #[derive(Clone, Debug, Serialize, Deserialize)]
        #[serde(tag = "cmd")]
        pub enum Request {
            $( #[serde(rename = $name)] $variant($args), )*
        }

        /// Every request, in the command API's order.
        pub const CATALOG: &[Entry] = &[
            $( Entry { name: $name, kind: Kind::$kind, doc: $doc, schema: schema_of::<$args> }, )*
        ];

        impl Request {
            pub fn name(&self) -> &'static str {
                match self { $( Request::$variant(_) => $name, )* }
            }

            pub fn kind(&self) -> Kind {
                match self { $( Request::$variant(_) => Kind::$kind, )* }
            }
        }
    };
}

impl Request {
    /// Whether this writes a file: what an MCP client may do only when the
    /// artist allows it (command-api.md, Change sets).
    #[must_use]
    pub fn writes_outside(&self) -> bool {
        match self {
            Request::SessionSave(_)
            | Request::SessionSaveAs(_)
            | Request::SessionSaveVersion(_)
            | Request::RenderRange(_)
            | Request::RecipeSave(_) => true,
            Request::RenderFrame(a) => a.path.is_some(),
            _ => false,
        }
    }

    /// Whether this reads a lesson file, or reads or changes what is the
    /// learner's own: their library, progress and drafts. Only they may ask
    /// for it, or a session they started for it.
    #[must_use]
    pub fn needs_library(&self) -> bool {
        match self {
            Request::LessonInspect(_)
            | Request::LessonProgress(_)
            | Request::LessonInstall(_)
            | Request::LessonActivate(_)
            | Request::LessonRemove(_)
            | Request::LessonForget(_)
            | Request::LessonNote(_)
            | Request::LessonDraftList(_)
            | Request::LessonDraftGet(_)
            | Request::LessonDraftSave(_)
            | Request::LessonDraftRemove(_)
            | Request::LessonExport(_) => true,
            Request::LessonValidate(a) => a.path.is_some() || a.draft.is_some(),
            Request::LessonDraftNew(a) => a.draft.is_some() || a.next_edition,
            _ => false,
        }
    }
}

/// What a request can write besides the comp, for the schema: `files`, or
/// the `lesson library`.
#[must_use]
pub fn writes(name: &str) -> Option<&'static str> {
    match name {
        "session.save"
        | "session.save_as"
        | "session.save_version"
        | "render.range"
        | "render.frame"
        | "recipe.save"
        | "lesson.export" => Some("files"),
        "lesson.install"
        | "lesson.activate"
        | "lesson.remove"
        | "lesson.forget"
        | "lesson.note"
        | "lesson.draft_save"
        | "lesson.draft_remove" => Some("lesson library"),
        _ => None,
    }
}

requests! {
    "comp.set_settings" => CompSetSettings(CompSetSettings), Command, "Change comp settings; settings not given are unchanged.";
    "comp.set_variable" => CompSetVariable(CompSetVariable), Command, "Set or clear a comp-level @NAME variable.";
    "node.add" => NodeAdd(NodeAdd), Command, "Add a node, optionally with parameters and connections; returns its id.";
    "graph.build" => GraphBuild(GraphBuild), Command, "Add many nodes at once, connected by name and laid out left to right: a whole comp in one call and one undo step. Returns each name's id.";
    "node.remove" => NodeRemove(NodeRemove), Command, "Remove nodes; with bridge, reconnect their consumers to their first input.";
    "node.rename" => NodeRename(NodeRename), Command, "Rename a node.";
    "node.connect" => NodeConnect(NodeConnect), Command, "Connect a node's input to another node's output.";
    "node.disconnect" => NodeDisconnect(NodeDisconnect), Command, "Leave a node's input unconnected.";
    "node.swap_inputs" => NodeSwapInputs(NodeSwapInputs), Command, "Swap two inputs' connections on each node, by default its first two: a Merge's B and A.";
    "node.move" => NodeMove(NodeMove), Command, "Move nodes in the graph, by a delta or to a position.";
    "node.set_disabled" => NodeSetDisabled(NodeSetDisabled), Command, "Disable or enable nodes; a disabled node passes its first input through.";
    "node.set_time" => NodeSetTime(NodeSetTime), Command, "Set a node’s in, out and offset, or remove its placement with clear.";
    "node.duplicate" => NodeDuplicate(NodeDuplicate), Command, "Copy nodes with new ids; connections inside the set are kept.";
    "group.create" => GroupCreate(GroupCreate), Command, "Put nodes in a new group, making Input and Output nodes from the cut connections.";
    "group.ungroup" => GroupUngroup(GroupUngroup), Command, "Take a group's nodes out into the graph that holds it.";
    "group.add_knob" => GroupAddKnob(GroupAddKnob), Command, "Add a knob to a group, targeting parameters inside it by node id.";
    "group.apply_look" => GroupApplyLook(GroupApplyLook), Command, "Apply one of a group's looks.";
    "backdrop.add" => BackdropAdd(BackdropAdd), Command, "Add a backdrop; returns its id.";
    "backdrop.set" => BackdropSet(BackdropSet), Command, "Change a backdrop's label, rect or colour.";
    "backdrop.remove" => BackdropRemove(BackdropRemove), Command, "Remove a backdrop; the nodes on it stay.";
    "param.set" => ParamSet(ParamSet), Command, "Set a parameter: a plain value (a key at frame if animated), or a full {const}, {keys} or {expr}.";
    "param.set_expr" => ParamSetExpr(ParamSetExpr), Command, "Set a parameter or a knob to an expression, such as Grade1.gain * 2 or sin(frame / 10).";
    "param.animate" => ParamAnimate(ParamAnimate), Command, "Animate a parameter: its first key, at its current value.";
    "param.remove_animation" => ParamRemoveAnimation(ParamRemoveAnimation), Command, "Remove a parameter's animation, keeping its value at frame.";
    "param.split_dimensions" => ParamSplitDimensions(ParamSplitDimensions), Command, "Give each component of a vec or colour parameter its own keys, or join them again.";
    "key.set" => KeySet(KeySet), Command, "Set the key at a frame, adding it if there is none; returns its id.";
    "key.remove" => KeyRemove(KeyRemove), Command, "Remove keys by id.";
    "key.move" => KeyMove(KeyMove), Command, "Move keys by a number of frames; fractions allowed.";
    "key.scale" => KeyScale(KeyScale), Command, "Scale keys' frames around a pivot frame.";
    "key.set_interp" => KeySetInterp(KeySetInterp), Command, "Set how keys arrive and leave, and their ease.";
    "recipe.apply" => RecipeApply(RecipeApply), Command, "Lay a recipe out as a group, its slots connected to the given nodes; returns the group's id.";
    "viewer.set_slot" => ViewerSetSlot(ViewerSetSlot), Command, "Show a node in a viewer slot, 0 to 9, or empty it.";
    "viewer.set_wipe" => ViewerSetWipe(ViewerSetWipe), Command, "Set the A/B wipe between two slots.";
    "viewer.set_update" => ViewerSetUpdate(ViewerSetUpdate), Command, "Set the viewer's update mode: auto, on_release or manual.";
    "graph.describe" => GraphDescribe(GraphDescribe), Query, "The nodes of a graph level with ids, names, types, connections and positions; groups nested.";
    "node.get" => NodeGet(NodeGet), Query, "One node in full: parameters and their values at a frame, ports, time range.";
    "node.types" => NodeTypes(NodeTypes), Query, "The registered node types, with ports and parameters. brief lists what each is for and its parameters' names; find looks types up by name, including other apps' names.";
    "param.get" => ParamGet(ParamGet), Query, "A parameter's stored value and its value at a frame.";
    "log.list" => LogList(Empty), Query, "The undo log and the redo stack.";
    "recipe.list" => RecipeList(Empty), Query, "The recipes this session can apply: id, version, label, slots, knobs, looks and where each comes from.";
    "example.list" => ExampleList(Empty), Query, "The example comps: id, label and the one idea each teaches. example.open opens one; guide.get explains it.";
    "lesson.list" => LessonList(Empty), Query, "The lessons in compositing, in order: id, label, what each teaches, minutes, and which come before. guide.get gives one's text; lesson.open its comp to try.";
    "lesson.check" => LessonCheck(LessonArg), Query, "Measure the open comp against a lesson's task: each check passes or fails, with a hint when it fails.";
    "lesson.picture" => LessonPicture(LessonPicture), Query, "A picture of an installed lesson's guide, rendered here from its comp, as a PNG.";
    "lesson.progress" => LessonProgress(Empty), Query, "How far the learner is with each lesson, by edition: page, hints seen and whether its checks have passed.";
    "lesson.inspect" => LessonInspect(LessonFile), Query, "What a .pslesson file says it is, and whether ProtoStar can use it. Nothing is rendered or installed.";
    "lesson.validate" => LessonValidate(LessonValidate), Query, "Try a lesson on its own, apart from the open comp: its start must fail its checks, its answer pass, and each step of the answer matter.";
    "lesson.measure" => LessonMeasure(LessonMeasure), Query, "What an unfinished draft's checks read of its start and of its answer.";
    "lesson.capture" => LessonCapture(LessonCapture), Query, "The open comp as a lesson's start, or every reason it can't be one; with start, also the answer: the settings changed since.";
    "lesson.draft_list" => LessonDraftList(Empty), Query, "The lessons being made on this machine, and the templates to begin from.";
    "lesson.draft_get" => LessonDraftGet(LessonDraftArg), Query, "A lesson being made, with its revision and what it still lacks.";
    "checks.run" => ChecksRun(ChecksRun), Query, "Run a recipe group's checks: each passes or fails, with its value, the frame and the region where it was worst.";
    "guide.get" => GuideGet(GuideGet), Query, "The lesson for a node type or a recipe, as markdown; a recipe's stage, before or handoff section alone with section.";
    "frame.sample" => FrameSample(FrameSample), Query, "Pixel values at points, or the mean over a box, per layer, scene-linear.";
    "frame.stats" => FrameStats(FrameStats), Query, "Per channel over a region: min, max, mean, and counts of negative, NaN, infinite and above-1 values.";
    "frame.thumbnail" => FrameThumbnail(FrameThumbnail), Query, "A PNG of a node's output through a display and view, at most size pixels across, base64.";
    "frame.sheet" => FrameSheet(FrameSheet), Query, "One PNG of several frames of a node's output in a grid, left to right and down: how a shot moves, in one look.";
    "footage.info" => FootageInfo(PathArg), Query, "What footage holds, before a Read is made for it: a movie's, a sequence's or a still's frames, size, rate, layers and colour space. comp.set_settings takes the same frames, format and fps.";
    "session.open" => SessionOpen(PathArg), Call, "Open a comp file, recovering edits from its journal.";
    "session.new" => SessionNew(SessionNew), Call, "Start a new, empty comp, optionally with the path it will be saved to.";
    "example.open" => ExampleOpen(ExampleOpen), Call, "Open an example comp as a new, unsaved comp. Returns the frame to look at first.";
    "lesson.open" => LessonOpen(LessonArg), Call, "Open a lesson's comp as a new, unsaved comp. Returns its task, its hints and the frame to look at first.";
    "lesson.resume" => LessonResume(LessonArg), Call, "Go on with a lesson in the comp that is open, such as a try saved earlier. The comp isn't changed.";
    "lesson.note" => LessonNote(LessonNote), Call, "Remember the page and the hints the learner is at in the open lesson.";
    "lesson.install" => LessonInstall(LessonInstall), Call, "Install a .pslesson file that lesson.validate passed, by the digest it gave. The open comp isn't touched.";
    "lesson.activate" => LessonActivate(LessonActivate), Call, "Choose which kept edition of an installed lesson opens, such as the one before an update.";
    "lesson.remove" => LessonRemove(LessonRemove), Call, "Take an installed lesson out of the library. Saved comps and progress stay.";
    "lesson.forget" => LessonForget(LessonForget), Call, "Forget all progress with a lesson.";
    "lesson.refresh" => LessonRefresh(Empty), Call, "Read the library again and check every installed lesson's file.";
    "lesson.draft_new" => LessonDraftNew(LessonDraftNew), Call, "Begin a lesson: empty, or from a template, the open comp, another lesson or a draft. Nothing is kept until lesson.draft_save.";
    "lesson.draft_save" => LessonDraftSave(LessonDraftSave), Call, "Keep a lesson being made, finished or not.";
    "lesson.draft_remove" => LessonDraftRemove(LessonDraftRemove), Call, "Remove a lesson being made. Files exported from it stay.";
    "lesson.draft_open" => LessonDraftOpen(LessonDraftOpen), Call, "Open a draft's start, or its answer, as a new, unsaved comp.";
    "lesson.export" => LessonExport(LessonExport), Call, "Prove a draft and write it as a .pslesson file to share. Nothing is installed or sent.";
    "session.save" => SessionSave(Empty), Call, "Save the comp to its path, keeping the previous file as .bak.";
    "session.save_as" => SessionSaveAs(PathArg), Call, "Save the comp to a new path and work there.";
    "session.save_version" => SessionSaveVersion(Empty), Call, "Save the comp as its next _v### version and work there.";
    "session.info" => SessionInfo(Empty), Call, "The session's path, revision, unsaved state, project and shot.";
    "txn.begin" => TxnBegin(TxnBegin), Call, "Begin a transaction: the commands until commit undo as one.";
    "txn.commit" => TxnCommit(Empty), Call, "Commit the open transaction as one log entry.";
    "txn.abort" => TxnAbort(Empty), Call, "Abort the open transaction, undoing its commands.";
    "undo" => Undo(Empty), Call, "Undo the latest log entry.";
    "redo" => Redo(Empty), Call, "Redo the latest undone entry.";
    "changeset.begin" => ChangesetBegin(ChangesetBegin), Call, "Begin a change set: commands sent with its id apply to a staged copy.";
    "changeset.preview" => ChangesetPreview(ChangesetPreview), Call, "Show a change set in the app's viewer: the wipe compares the comp with its staged copy.";
    "changeset.accept" => ChangesetAccept(ChangesetArg), Call, "Apply a change set to the comp as one log entry.";
    "changeset.reject" => ChangesetReject(ChangesetArg), Call, "Discard a change set.";
    "viewer.update" => ViewerUpdate(Empty), Call, "Bring the app's viewer up to the current comp in Manual update mode.";
    "render.frame" => RenderFrame(RenderFrame), Call, "Render one frame: a Write writes its file, path writes any node's output there, otherwise the image comes back as a PNG.";
    "render.range" => RenderRange(RenderRange), Call, "Render a Write's frames as a job; returns its id, or its result with wait.";
    "render.status" => RenderStatus(JobArg), Call, "A render job's progress: frames done, files written, and any error.";
    "render.cancel" => RenderCancel(JobArg), Call, "Stop a render job after the frame it is on.";
    "recipe.save" => RecipeSave(RecipeSave), Call, "Write a recipe folder from a group: recipe.toml and graph.json, with stub checks.toml and guide.md.";
}

/// No arguments.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Empty {}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PathArg {
    /// A file path.
    pub path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CompSetSettings {
    /// Frames per second as a rational, such as [24, 1] or [24000, 1001].
    #[serde(default)]
    pub fps: Option<[u32; 2]>,
    #[serde(default)]
    pub frames: Option<Frames>,
    #[serde(default)]
    pub format: Option<Format>,
    #[serde(default)]
    pub colour: Option<ColourSettings>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CompSetVariable {
    /// The variable's name, without the @: capitals, digits and _.
    pub name: String,
    /// Its value, or null to remove it.
    #[serde(default)]
    pub value: Option<String>,
}

/// A parameter value: a plain value, or a full {const}, {keys}, {expr} or
/// {split}.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum SetValue {
    Full(ParamValue),
    /// Keys without ids, which are made for them.
    NewKeys {
        keys: Vec<NewKey>,
    },
    Plain(Plain),
}

/// A key to make: its frame and value, and how it arrives and leaves, linear
/// if not given.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewKey {
    pub frame: f64,
    pub value: Plain,
    #[serde(rename = "in", default)]
    pub in_interp: Interp,
    #[serde(rename = "out", default)]
    pub out_interp: Interp,
}

/// A connection's source: a node and its output port, `out` by default.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceArg {
    pub node: Id,
    #[serde(default)]
    pub port: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeAdd {
    /// The node type and version, such as protostar.grade@1.
    #[serde(rename = "type")]
    pub ty: TypeRef,
    /// A name; without one, the node is named from its label, such as Grade1.
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub pos: Option<[f64; 2]>,
    /// Parameter values to set, by parameter.
    #[serde(default)]
    pub params: BTreeMap<String, SetValue>,
    /// Connections to make, by input.
    #[serde(default)]
    pub inputs: BTreeMap<String, SourceArg>,
    /// Other nodes' inputs to connect to the new node's output, taking the
    /// place of what they had: with `inputs`, the node goes into a wire.
    #[serde(default)]
    pub feeds: Vec<FeedArg>,
    /// A group's id, to add the node inside that group.
    #[serde(default)]
    pub graph: Option<Id>,
}

/// An input the new node's output connects to.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FeedArg {
    pub node: Id,
    pub input: String,
    /// The new node's output; `out` by default.
    #[serde(default)]
    pub port: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GraphBuild {
    /// The nodes to add, in any order.
    pub nodes: Vec<BuildNode>,
    /// A group's id, to add the nodes inside that group.
    #[serde(default)]
    pub graph: Option<Id>,
}

/// One node of a `graph.build`.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BuildNode {
    /// Its name, which the other nodes connect to it by.
    pub name: String,
    /// The node type, such as grade or protostar.grade@1.
    #[serde(rename = "type")]
    pub ty: TypeRef,
    /// Parameter values to set, by parameter: plain, {keys} or {expr}.
    #[serde(default)]
    pub params: BTreeMap<String, SetValue>,
    /// Connections, by input: the name or id of a node, with :port for an
    /// output other than out, such as Key:matte.
    #[serde(default)]
    pub inputs: BTreeMap<String, String>,
    /// Where its card goes; laid out with the rest if not given.
    #[serde(default)]
    pub pos: Option<[f64; 2]>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeTypes {
    /// Words to look for in the types' names, labels and what other apps call
    /// them, such as blur or curves; every type if not given.
    #[serde(default)]
    pub find: Option<String>,
    /// Only this category, such as filter.
    #[serde(default)]
    pub category: Option<String>,
    /// What each type is for and its parameters' names, without the rest.
    #[serde(default)]
    pub brief: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FrameSheet {
    pub node: Id,
    /// The output to read, such as a Keyer's matte; out if not given.
    pub port: Option<String>,
    /// The frames to show, up to 36; spread over the comp's range if not given.
    pub frames: Option<Vec<f64>>,
    /// How many frames to spread over the range when frames isn't given; 9.
    pub count: Option<u32>,
    /// Each picture's longest side in pixels; 320.
    pub size: Option<u32>,
    pub layer: Option<String>,
    /// The OCIO config's default display if not given.
    pub display: Option<String>,
    /// The display's default view if not given.
    pub view: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeRemove {
    pub nodes: Vec<Id>,
    /// Reconnect each removed node's consumers to its first input.
    #[serde(default)]
    pub bridge: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeRename {
    pub node: Id,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeConnect {
    pub node: Id,
    pub input: String,
    /// The node to connect from.
    pub source: Id,
    /// Its output port; `out` by default.
    #[serde(default)]
    pub port: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeDisconnect {
    pub node: Id,
    pub input: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeSwapInputs {
    pub nodes: Vec<Id>,
    /// The two inputs to swap; each node's first two by default.
    #[serde(default)]
    pub inputs: Option<[String; 2]>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeMove {
    pub nodes: Vec<Id>,
    /// Move by this much, in graph units.
    #[serde(default)]
    pub delta: Option<[f64; 2]>,
    /// Or move one node to this position.
    #[serde(default)]
    pub pos: Option<[f64; 2]>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeSetDisabled {
    pub nodes: Vec<Id>,
    pub disabled: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeSetTime {
    pub node: Id,
    /// Restore unrestricted timing. Mutually exclusive with in, out and offset.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clear: bool,
    /// The first comp frame the node is active.
    #[serde(rename = "in", default)]
    pub first: Option<i64>,
    /// The last comp frame the node is active.
    #[serde(rename = "out", default)]
    pub last: Option<i64>,
    /// At comp frame f the node asks its inputs for f - offset.
    #[serde(default)]
    pub offset: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeDuplicate {
    pub nodes: Vec<Id>,
    /// How far the copies sit from the originals; [0, 100] by default.
    #[serde(default)]
    pub delta: Option<[f64; 2]>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GroupCreate {
    pub nodes: Vec<Id>,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GroupUngroup {
    pub group: Id,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GroupAddKnob {
    pub group: Id,
    /// The knob's id, snake_case.
    pub name: String,
    /// Plain words for the card; from the name by default.
    #[serde(default)]
    pub label: Option<String>,
    /// Parameters inside the group, by node id; all of one type.
    pub targets: Vec<Target>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GroupApplyLook {
    pub group: Id,
    pub look: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BackdropAdd {
    pub label: String,
    /// x, y, width and height, in graph units.
    pub rect: [f64; 4],
    /// #rrggbb.
    pub colour: String,
    /// A group's id, to add the backdrop inside that group.
    #[serde(default)]
    pub graph: Option<Id>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BackdropSet {
    pub backdrop: Id,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub rect: Option<[f64; 4]>,
    #[serde(default)]
    pub colour: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BackdropRemove {
    pub backdrop: Id,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ParamSet {
    pub node: Id,
    pub param: String,
    pub value: SetValue,
    /// With animation, sets or updates the key at this frame.
    #[serde(default)]
    pub frame: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ParamSetExpr {
    pub node: Id,
    pub param: String,
    /// Numbers, + - * / %, comparisons, cond ? a : b, [x, y], functions, the
    /// names frame, time, fps, first, last, width, height and pi, and other
    /// parameters: Node.param beside this node, self.param, parent.param or
    /// parent.Node.param from inside a group, and .x to .w or .r to .a for one
    /// component.
    pub expr: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ParamAnimate {
    pub node: Id,
    pub param: String,
    pub frame: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ParamRemoveAnimation {
    pub node: Id,
    pub param: String,
    /// The frame whose value the parameter keeps.
    pub frame: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ParamSplitDimensions {
    pub node: Id,
    pub param: String,
    /// true to split into one value per component, false to join them.
    pub split: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeySet {
    pub node: Id,
    pub param: String,
    pub frame: f64,
    pub value: Plain,
    #[serde(rename = "in", default)]
    pub in_interp: Option<Interp>,
    #[serde(rename = "out", default)]
    pub out_interp: Option<Interp>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeyRemove {
    pub keys: Vec<Id>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeyMove {
    pub keys: Vec<Id>,
    /// Frames to move by; fractions allowed.
    pub delta: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeyScale {
    pub keys: Vec<Id>,
    pub pivot: f64,
    /// Greater than 0.
    pub factor: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeySetInterp {
    pub keys: Vec<Id>,
    #[serde(rename = "in", default)]
    pub in_interp: Option<Interp>,
    #[serde(rename = "out", default)]
    pub out_interp: Option<Interp>,
    /// The ease of every side that is an ease.
    #[serde(default)]
    pub ease: Option<Ease>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ViewerSetSlot {
    /// "0" to "9".
    pub slot: String,
    /// The node to show, or null to empty the slot.
    #[serde(default)]
    pub node: Option<Id>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ViewerSetWipe {
    pub a: String,
    pub b: String,
    pub on: bool,
    /// 0 to 1 across the image; 0.5 by default.
    #[serde(default)]
    pub position: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ViewerSetUpdate {
    pub mode: UpdateMode,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GraphDescribe {
    /// A group's id, to describe the graph inside it; the root by default.
    #[serde(default)]
    pub graph: Option<Id>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeGet {
    pub node: Id,
    /// The frame to give values at; the comp's first frame by default.
    #[serde(default)]
    pub frame: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ParamGet {
    pub node: Id,
    pub param: String,
    #[serde(default)]
    pub frame: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SessionNew {
    /// Where the comp will be saved.
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LessonArg {
    /// An id from lesson.list, such as pixels-are-light.
    pub id: String,
    /// For an installed lesson: an edition's version or digest; the one that
    /// opens if not given. The open lesson stays at the edition it was
    /// opened at.
    #[serde(default)]
    pub version: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LessonFile {
    /// A .pslesson file.
    pub path: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LessonValidate {
    /// A .pslesson file. Give this, a draft or a lesson.
    #[serde(default)]
    pub path: Option<String>,
    /// The id of a draft from lesson.draft_list.
    #[serde(default)]
    pub draft: Option<String>,
    /// A draft's contents, as lesson.draft_get gives them.
    #[serde(default)]
    pub lesson: Option<Box<Draft>>,
    /// Also render its guide's pictures, as PNGs.
    #[serde(default)]
    pub pictures: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LessonMeasure {
    /// A draft's contents. It needs a comp and checks; the rest may still
    /// be missing.
    pub lesson: Box<Draft>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LessonPicture {
    /// An installed lesson's id.
    pub id: String,
    /// The edition's version or digest; the one that opens if not given.
    #[serde(default)]
    pub version: Option<String>,
    /// The picture's name in the guide, such as before.jpg.
    pub file: String,
    /// The longest side in pixels, 640 if not given.
    #[serde(default)]
    pub size: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LessonInstall {
    /// The .pslesson file that was reviewed.
    pub path: String,
    /// The digest lesson.validate gave for it: a file that has changed since
    /// is refused.
    pub digest: String,
    /// The version installed now that this one takes the place of, when
    /// there is one.
    #[serde(default)]
    pub replaces: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LessonActivate {
    pub id: String,
    /// The version or digest of an edition kept here.
    pub version: String,
    /// The version that opens now.
    pub replaces: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LessonRemove {
    pub id: String,
    /// The version installed now, to be sure it is the one that goes.
    #[serde(default)]
    pub version: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LessonForget {
    pub id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LessonNote {
    /// The page of the open lesson the learner is at, from 0.
    #[serde(default)]
    pub page: Option<usize>,
    /// How many of its hints they have seen.
    #[serde(default)]
    pub hints: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LessonCapture {
    /// The frame to look at first; the comp's first if not given.
    #[serde(default)]
    pub frame: Option<f64>,
    /// A start captured before: also gives what was changed since, as an
    /// answer.
    #[serde(default)]
    pub start: Option<serde_json::Value>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LessonDraftNew {
    /// A template to begin from: neon-glow, match-a-colour or soft-shadow.
    #[serde(default)]
    pub template: Option<String>,
    /// A lesson to make one of your own from, if its licence allows it.
    #[serde(default)]
    pub lesson: Option<String>,
    /// With lesson, when you made it on this machine: go on with the same
    /// lesson, as its next edition.
    #[serde(default)]
    pub next_edition: bool,
    /// A draft to copy.
    #[serde(default)]
    pub draft: Option<String>,
    /// Begin with the open comp as the start.
    #[serde(default)]
    pub comp: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LessonDraftSave {
    pub draft: Box<Draft>,
    /// The revision it was got at; none for a new draft.
    #[serde(default)]
    pub revision: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LessonDraftArg {
    /// An id from lesson.draft_list.
    pub id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LessonDraftRemove {
    /// An id from lesson.draft_list.
    pub id: String,
    /// The revision it was seen at, to be sure nothing newer goes.
    #[serde(default)]
    pub revision: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LessonDraftOpen {
    /// The draft's contents.
    pub draft: Box<Draft>,
    /// With its answer done.
    #[serde(default)]
    pub answer: bool,
    /// As a learner has it: it is the open lesson, and lesson.check works.
    #[serde(default)]
    pub learn: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LessonExport {
    /// The draft's id.
    pub id: String,
    /// The .pslesson file to write.
    pub path: String,
    /// The digest lesson.validate gave: a draft that changed since is
    /// refused.
    #[serde(default)]
    pub digest: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExampleOpen {
    /// An id from example.list, such as title-over-a-plate.
    pub id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TxnBegin {
    /// The Edit menu's words for the whole transaction.
    #[serde(default)]
    pub label: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangesetBegin {
    pub label: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangesetArg {
    /// A change set id, such as cs_0001.
    pub changeset: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangesetPreview {
    /// A change set id, such as cs_0001.
    pub changeset: String,
    /// false ends the preview; true if not given.
    #[serde(default)]
    pub on: Option<bool>,
}

/// The request catalog entry for `name`.
pub fn entry(name: &str) -> Option<&'static Entry> {
    CATALOG.iter().find(|e| e.name == name)
}

/// A rectangle of pixels, `[x0, y0, x1, y1]`: from the format's top-left, y
/// down, the right and bottom edges left out.
pub type RectArg = [i32; 4];

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FrameSample {
    pub node: Id,
    /// The output to read, such as a Keyer's matte; out if not given.
    pub port: Option<String>,
    /// The comp's first frame if not given.
    pub frame: Option<f64>,
    /// Pixels to read, as `[x, y]` from the format's top-left, y down.
    #[serde(default)]
    pub points: Vec<[i32; 2]>,
    /// A box to average, `[x0, y0, x1, y1]`.
    #[serde(rename = "box")]
    pub area: Option<RectArg>,
    /// The layers to read; every layer if not given.
    pub layers: Option<Vec<String>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FrameStats {
    pub node: Id,
    /// Include 32 coverage bins for finite alpha values, with tails folded into the ends.
    #[serde(default)]
    pub coverage: bool,
    /// The output to read, such as a Keyer's matte; out if not given.
    pub port: Option<String>,
    /// The comp's first frame if not given.
    pub frame: Option<f64>,
    /// `[x0, y0, x1, y1]`; the format if not given.
    pub region: Option<RectArg>,
    /// The layers to measure; every layer if not given.
    pub layers: Option<Vec<String>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FrameThumbnail {
    pub node: Id,
    /// The output to read, such as a Keyer's matte; out if not given.
    pub port: Option<String>,
    /// The comp's first frame if not given.
    pub frame: Option<f64>,
    /// The longest side in pixels, 512 if not given; never larger than the
    /// format.
    pub size: Option<u32>,
    /// `rgba` if not given. A layer without r, g and b shows its first
    /// channel as grey.
    pub layer: Option<String>,
    /// The OCIO config's default display if not given.
    pub display: Option<String>,
    /// The display's default view if not given.
    pub view: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RenderFrame {
    pub node: Id,
    /// The output to read, such as a Keyer's matte; out if not given.
    pub port: Option<String>,
    /// The comp's first frame if not given.
    pub frame: Option<f64>,
    /// Write the node's output to this file, `.exr`, `.png` or `.jpg`, as a
    /// Write with its defaults would. Without it a Write writes its own
    /// file, and any other node comes back as a PNG.
    pub path: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RenderRange {
    /// A Write node.
    pub node: Id,
    /// The comp's first frame if not given.
    pub first: Option<i64>,
    /// The comp's last frame if not given.
    pub last: Option<i64>,
    /// Wait for the job to finish and return its result. A one-off CLI
    /// call waits unless told not to.
    pub wait: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JobArg {
    /// A job id, such as `job_0001`.
    pub job: String,
}

/// A slot's source: a node id, or a node and its output port.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum SlotSource {
    Node(Id),
    Port(SourceArg),
}

impl SlotSource {
    pub fn node(&self) -> Id {
        match self {
            SlotSource::Node(id) => *id,
            SlotSource::Port(s) => s.node,
        }
    }

    pub fn port(&self) -> &str {
        match self {
            SlotSource::Node(_) => "out",
            SlotSource::Port(s) => s.port.as_deref().unwrap_or("out"),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecipeApply {
    /// The recipe's id, such as protostar.green-screen-key.
    pub recipe: String,
    /// What plugs into each slot: a node id, or {node, port}.
    pub slots: BTreeMap<String, SlotSource>,
    /// Knob values to set, by knob, after the look.
    #[serde(default)]
    pub knobs: Option<BTreeMap<String, Plain>>,
    /// A look to apply first.
    #[serde(default)]
    pub look: Option<String>,
    /// Set knobs from the footage with their first_pass expressions, after
    /// the look; knobs given here still win.
    #[serde(default)]
    pub first_pass: Option<bool>,
    /// false pastes the nodes loose, without a group, knobs or checks.
    #[serde(default)]
    pub as_group: Option<bool>,
    /// Where the group goes; to the right of the slots' sources if not given.
    #[serde(default)]
    pub pos: Option<[f64; 2]>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChecksRun {
    /// A group laid out by a recipe.
    pub group: Id,
    /// The frames to check; five spread over the comp's range if not given.
    #[serde(default)]
    pub frames: Option<Vec<f64>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GuideGet {
    /// A node type (protostar.keyer, or protostar.keyer@1), a recipe id or an example's id.
    pub of: String,
    /// For a recipe: a stage id, before or handoff; the whole guide if not given.
    #[serde(default)]
    pub section: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecipeSave {
    pub group: Id,
    /// namespace.name, such as studio.hair-key.
    pub id: String,
    pub label: String,
    /// The folder to write; made if missing. It must be empty or not exist.
    pub folder: String,
}
