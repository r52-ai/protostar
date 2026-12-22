// SPDX-License-Identifier: MIT OR Apache-2.0
//! ProtoStar's GPU executor (ADRs 0008, 0015, 0017): the engine's render
//! plan run as wgpu compute dispatches, one per node and layer, over tiles
//! held in texture arrays. Nodes ship a WGSL kernel and a [`Kernel`] that
//! says what it reads and writes; the CPU reference stays the source of
//! truth, and the conformance tests hold each kernel to it.

mod cache;
mod exec;
pub mod half;
pub mod kernel;
mod memory;
pub mod prelude;
mod reserved;
mod scopes;
pub use scopes::{ScopeGrid, ScopeRead, ScopeSampler};
mod viewer;

pub use exec::{DEFAULT_GPU_CACHE, Gpu, GpuExecutor, GpuImage};
pub use kernel::{Job, Kernel, Read, Source, Src, shared_jobs};
pub use memory::card_memory;
pub use viewer::{Channels, Look, ViewPass, ViewerImage, Viewport};
