// SPDX-License-Identifier: MIT OR Apache-2.0
//! ProtoStar's comp model, as the data model (`design/specs/data-model.md`)
//! defines it: ids and names, graphs, groups and backdrops, node manifests
//! and typed ports, parameters as constants, keys or expressions, time
//! ranges, comp settings, the viewer, and the comp file with safe saving.
//!
//! This crate holds the model and refuses what the data model refuses. The
//! command layer (`protostar-commands`) is the only thing that changes a comp
//! in the app; it calls the edits here.

pub mod comp;
pub mod curve;
pub mod edit;
pub mod error;
pub mod expr;
pub mod file;
pub mod graph;
pub mod id;
pub mod links;
pub mod manifest;
pub mod name;
pub mod paint;
pub mod port;
pub mod recipe;
pub mod registry;
pub mod shape;
pub mod tracking;
pub mod value;

pub use comp::{Comp, Level, Ports, Settings, UpdateMode, Viewer, knob_fits, output_port};
pub use error::{ErrorCode, ModelError, Result};
pub use graph::{Backdrop, Graph, Knob, Look, LookValue, Node, RecipeRef, Source, Target, TimeRange};
pub use id::{Id, IdKind};
pub use links::Named;
pub use manifest::{Manifest, ParamSpec, ParamType};
pub use port::{InputSpec, OutputSpec, PortType};
pub use registry::{Registry, TypeRef};
pub use value::{Ease, Interp, Key, ParamValue, Plain};
