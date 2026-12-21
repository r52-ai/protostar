// SPDX-License-Identifier: MIT OR Apache-2.0
//! Rendered tiles kept between renders (ADR 0008), keyed by the node's key
//! at its frame and the tile, within a byte budget. The tile used longest
//! ago goes first.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crate::geom::TileId;
use crate::image::Tile;

/// A node's identity at one frame: its type, parameter values, inputs'
/// keys, colour settings and whatever its code adds. Equal keys mean equal
/// pixels.
pub type NodeKey = u64;

#[derive(Debug)]
pub struct TileCache {
    budget: usize,
    bytes: usize,
    clock: u64,
    tiles: HashMap<(NodeKey, TileId), (Arc<Tile>, u64)>,
    order: BTreeMap<u64, (NodeKey, TileId)>,
    hits: u64,
    misses: u64,
}

/// What the cache holds and how it has done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CacheStats {
    pub tiles: usize,
    pub bytes: usize,
    pub budget: usize,
    pub hits: u64,
    pub misses: u64,
}

impl TileCache {
    #[must_use]
    pub fn new(budget: usize) -> Self {
        Self { budget, bytes: 0, clock: 0, tiles: HashMap::new(), order: BTreeMap::new(), hits: 0, misses: 0 }
    }

    pub fn get(&mut self, key: NodeKey, tile: TileId) -> Option<Arc<Tile>> {
        self.clock += 1;
        let Some((t, used)) = self.tiles.get_mut(&(key, tile)) else {
            self.misses += 1;
            return None;
        };
        self.order.remove(used);
        *used = self.clock;
        self.order.insert(self.clock, (key, tile));
        self.hits += 1;
        Some(Arc::clone(t))
    }

    pub fn put(&mut self, key: NodeKey, tile: TileId, t: Arc<Tile>) {
        let size = t.bytes();
        if size > self.budget {
            return;
        }
        self.clock += 1;
        if let Some((old, used)) = self.tiles.insert((key, tile), (t, self.clock)) {
            self.order.remove(&used);
            self.bytes -= old.bytes();
        }
        self.order.insert(self.clock, (key, tile));
        self.bytes += size;
        while self.bytes > self.budget {
            let Some((_, oldest)) = self.order.pop_first() else { break };
            if let Some((t, _)) = self.tiles.remove(&oldest) {
                self.bytes -= t.bytes();
            }
        }
    }

    pub fn clear(&mut self) {
        self.tiles.clear();
        self.order.clear();
        self.bytes = 0;
    }

    #[must_use]
    pub fn stats(&self) -> CacheStats {
        CacheStats {
            tiles: self.tiles.len(),
            bytes: self.bytes,
            budget: self.budget,
            hits: self.hits,
            misses: self.misses,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::Plane;

    fn tile() -> Arc<Tile> {
        let mut t = Tile::default();
        t.layers.insert("rgba".into(), Arc::new(Plane::zero()));
        Arc::new(t)
    }

    #[test]
    fn evicts_the_least_recently_used() {
        let one = tile().bytes();
        let mut c = TileCache::new(2 * one);
        let (a, b, d) = (TileId { tx: 0, ty: 0 }, TileId { tx: 1, ty: 0 }, TileId { tx: 2, ty: 0 });
        c.put(1, a, tile());
        c.put(1, b, tile());
        assert!(c.get(1, a).is_some());
        c.put(1, d, tile());
        assert!(c.get(1, b).is_none(), "b was used longest ago");
        assert!(c.get(1, a).is_some() && c.get(1, d).is_some());
        assert_eq!(c.stats().bytes, 2 * one);
        c.put(1, a, tile());
        assert_eq!(c.stats().tiles, 2);
    }
}
