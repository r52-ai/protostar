// SPDX-License-Identifier: MIT OR Apache-2.0
//! ProtoStar's engine (ADRs 0008, 0015, 0017): a comp's nodes evaluated at a
//! frame over a region, tile by tile, through a request pass upstream and a
//! render pass downstream, with rendered tiles cached between renders.
//!
//! A node type's code implements [`Op`] and is registered with the
//! [`Engine`] under its `id@version`. The CPU path here is the reference
//! the GPU executor is checked against.

pub mod ahead;
pub mod cache;
pub mod eval;
pub mod geom;
pub mod image;
pub mod op;
pub mod proxy;
pub mod worker;

pub use ahead::{FrameJob, Play, ReadAhead};
pub use cache::{CacheStats, NodeKey};
pub use eval::{Engine, Plan, RenderStats, Rendered, Request, params_at, shared_controls};
pub use geom::{Rect, TILE, TileId};
pub use image::{ImageInfo, Input, LayerInfo, Plane, Precision, Tile};
pub use op::{Ctx, LayerSet, Op, expand};
pub use proxy::Proxy;
pub use worker::{Stop, Worker};

use std::fmt;

/// Why a render failed, naming the node when one is to blame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineError {
    pub node: Option<String>,
    pub message: String,
    /// The render was asked to [stop](Stop): nothing went wrong.
    pub stopped: bool,
}

impl EngineError {
    pub fn new(message: impl Into<String>) -> Self {
        Self { node: None, message: message.into(), stopped: false }
    }

    /// An error about node `name`; `message` finishes "<name> …".
    pub fn node(name: &str, message: impl Into<String>) -> Self {
        Self { node: Some(name.to_owned()), message: message.into(), stopped: false }
    }

    /// A render that stopped because it was asked to.
    #[must_use]
    pub fn stopped() -> Self {
        Self { node: None, message: "the render was stopped".to_owned(), stopped: true }
    }
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.node {
            Some(n) => write!(f, "{n} {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

impl std::error::Error for EngineError {}

impl From<protostar_color::ColourError> for EngineError {
    fn from(e: protostar_color::ColourError) -> Self {
        Self::new(e.0)
    }
}

pub type Result<T, E = EngineError> = std::result::Result<T, E>;
