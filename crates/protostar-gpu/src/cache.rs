// SPDX-License-Identifier: MIT OR Apache-2.0
//! Rendered tiles kept on the GPU between renders, as the engine's tile
//! cache keeps them on the CPU (ADR 0008): keyed by the node's key and the
//! tile, the one used longest ago going first.
//!
//! A tile isn't copied anywhere to be cached: each of its layers stays the
//! array layer of the texture it was rendered or assembled into. A texture
//! lives while any cached tile is in it, so the budget counts whole
//! textures. Each render puts every tile it used back as a layer of that
//! render's textures, so older textures empty out and are freed as the
//! view moves on.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use protostar_engine::{CacheStats, NodeKey, TileId};

use crate::exec::GLayer;

/// One cached tile: each layer's texture array and its layer in it.
#[derive(Clone, Default)]
pub(crate) struct GTile {
    pub(crate) layers: Vec<(String, Arc<GLayer>, u32)>,
}

impl GTile {
    pub(crate) fn layer(&self, name: &str) -> Option<(&Arc<GLayer>, u32)> {
        self.layers.iter().find(|(n, _, _)| n == name).map(|(_, l, z)| (l, *z))
    }
}

pub(crate) struct GpuCache {
    budget: usize,
    clock: u64,
    tiles: HashMap<(NodeKey, TileId), (GTile, u64)>,
    order: BTreeMap<u64, (NodeKey, TileId)>,
    /// Each texture still holding a cached tile: its bytes and how many
    /// cached tile layers are in it.
    textures: HashMap<u64, (usize, usize)>,
    bytes: usize,
    hits: u64,
    misses: u64,
}

impl GpuCache {
    pub(crate) fn new(budget: usize) -> Self {
        Self {
            budget,
            clock: 0,
            tiles: HashMap::new(),
            order: BTreeMap::new(),
            textures: HashMap::new(),
            bytes: 0,
            hits: 0,
            misses: 0,
        }
    }

    pub(crate) fn set_budget(&mut self, budget: usize) {
        self.budget = budget;
        self.evict();
    }

    pub(crate) fn get(&mut self, key: NodeKey, tile: TileId) -> Option<GTile> {
        self.clock += 1;
        let Some((t, used)) = self.tiles.get_mut(&(key, tile)) else {
            self.misses += 1;
            return None;
        };
        self.order.remove(used);
        *used = self.clock;
        self.order.insert(self.clock, (key, tile));
        self.hits += 1;
        Some(t.clone())
    }

    pub(crate) fn put(&mut self, key: NodeKey, tile: TileId, t: GTile) {
        self.clock += 1;
        for (_, l, _) in &t.layers {
            let e = self.textures.entry(l.id).or_insert((l.bytes(), 0));
            if e.1 == 0 {
                self.bytes += e.0;
            }
            e.1 += 1;
        }
        if let Some((old, used)) = self.tiles.insert((key, tile), (t, self.clock)) {
            self.order.remove(&used);
            self.release(&old);
        }
        self.order.insert(self.clock, (key, tile));
        self.evict();
    }

    fn release(&mut self, t: &GTile) {
        for (_, l, _) in &t.layers {
            if let Some(e) = self.textures.get_mut(&l.id) {
                e.1 -= 1;
                if e.1 == 0 {
                    self.bytes -= e.0;
                    self.textures.remove(&l.id);
                }
            }
        }
    }

    fn evict(&mut self) {
        while self.bytes > self.budget {
            let Some((_, oldest)) = self.order.pop_first() else { break };
            if let Some((t, _)) = self.tiles.remove(&oldest) {
                self.release(&t);
            }
        }
    }

    pub(crate) fn clear(&mut self) {
        self.tiles.clear();
        self.order.clear();
        self.textures.clear();
        self.bytes = 0;
    }

    pub(crate) fn stats(&self) -> CacheStats {
        CacheStats {
            tiles: self.tiles.len(),
            bytes: self.bytes,
            budget: self.budget,
            hits: self.hits,
            misses: self.misses,
        }
    }
}
