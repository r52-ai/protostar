// SPDX-License-Identifier: MIT OR Apache-2.0
//! Images as the engine passes them between nodes (data model, Images): a
//! description, known before any pixel is rendered, and tiles of pixels.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use protostar_graph::comp::Format;

use crate::geom::{Rect, TILE, TILE_PIXELS, TileId};

/// How a layer is held between nodes on the GPU (ADR 0015). The CPU path
/// always works in f32.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Precision {
    #[default]
    Half,
    Float,
}

/// One layer: up to four channels, held as the four slots of an RGBA
/// texel in this order (`r, g, b, a`, or `x, y, z`, or one `z`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LayerInfo {
    pub name: String,
    pub channels: Vec<String>,
    pub precision: Precision,
}

impl LayerInfo {
    /// The `rgba` layer every image has unless a node says otherwise.
    #[must_use]
    pub fn rgba() -> Self {
        Self {
            name: "rgba".into(),
            channels: ["r", "g", "b", "a"].map(String::from).to_vec(),
            precision: Precision::Half,
        }
    }

    /// The slot that holds `channel`, if the layer has it.
    #[must_use]
    pub fn slot(&self, channel: &str) -> Option<usize> {
        self.channels.iter().position(|c| c == channel)
    }
}

/// What an image is, at one frame, before any pixel exists.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageInfo {
    /// The display window.
    pub format: Format,
    /// Where pixels exist; reads outside it give zero.
    pub data_window: Rect,
    pub layers: Vec<LayerInfo>,
    /// The OCIO colour space the colour layers are in.
    pub colour_space: String,
    /// The text attributes of the file the image came from, such as a
    /// Cryptomatte's manifest; most nodes pass their main input's on.
    pub attributes: Arc<BTreeMap<String, String>>,
}

impl ImageInfo {
    /// No pixels: an `rgba` layer and an empty data window.
    #[must_use]
    pub fn empty(format: Format, colour_space: &str) -> Self {
        Self {
            format,
            data_window: Rect::EMPTY,
            layers: vec![LayerInfo::rgba()],
            colour_space: colour_space.to_owned(),
            attributes: Arc::default(),
        }
    }

    /// The display window as a rectangle.
    #[must_use]
    pub fn format_rect(&self) -> Rect {
        Rect::size(self.format.width, self.format.height)
    }

    #[must_use]
    pub fn layer(&self, name: &str) -> Option<&LayerInfo> {
        self.layers.iter().find(|l| l.name == name)
    }
}

/// One layer's pixels over one tile: RGBA f32, rows from the top.
#[derive(Clone, PartialEq)]
pub struct Plane {
    pub px: Vec<[f32; 4]>,
}

impl std::fmt::Debug for Plane {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Plane({} px)", self.px.len())
    }
}

impl Plane {
    #[must_use]
    pub fn zero() -> Self {
        Self { px: vec![[0.0; 4]; TILE_PIXELS] }
    }

    /// Index of pixel `(x, y)` of tile `tile`, which must hold it.
    #[must_use]
    pub fn index(tile: TileId, x: i32, y: i32) -> usize {
        let (lx, ly) = (x - tile.tx * TILE, y - tile.ty * TILE);
        debug_assert!((0..TILE).contains(&lx) && (0..TILE).contains(&ly));
        (ly * TILE + lx) as usize
    }
}

/// A node's output over one tile: each layer's plane. Planes are shared
/// between tiles that hold the same pixels, so a layer a node passes
/// through costs nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tile {
    pub layers: BTreeMap<String, Arc<Plane>>,
}

impl Tile {
    /// Bytes held, counting shared planes in full.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.layers.len() * TILE_PIXELS * 16
    }
}

/// A rendered input as a node's `render` sees it: its description and the
/// tiles the request pass asked for.
#[derive(Clone, Debug)]
pub struct Input {
    pub info: ImageInfo,
    pub(crate) tiles: Arc<HashMap<TileId, Arc<Tile>>>,
}

impl Input {
    /// An input made of tiles rendered elsewhere, such as on the GPU.
    #[must_use]
    pub fn new(info: ImageInfo, tiles: HashMap<TileId, Arc<Tile>>) -> Self {
        Self { info, tiles: Arc::new(tiles) }
    }

    /// Every tile it holds.
    pub fn tiles(&self) -> impl Iterator<Item = (&TileId, &Arc<Tile>)> {
        self.tiles.iter()
    }

    /// Pixel `(x, y)` of `layer`: zero outside the data window, for a layer
    /// the image doesn't have, or outside the region requested.
    #[must_use]
    pub fn pixel(&self, layer: &str, x: i32, y: i32) -> [f32; 4] {
        if !self.info.data_window.contains(x, y) {
            return [0.0; 4];
        }
        let tile = TileId::at(x, y);
        self.tiles.get(&tile).and_then(|t| t.layers.get(layer)).map_or([0.0; 4], |p| p.px[Plane::index(tile, x, y)])
    }

    /// The whole tile, when it was rendered.
    #[must_use]
    pub fn tile(&self, id: TileId) -> Option<&Arc<Tile>> {
        self.tiles.get(&id)
    }

    /// One layer of a tile, with pixels outside the data window zeroed. A
    /// shared plane when the tile lies inside the window.
    #[must_use]
    pub fn plane(&self, layer: &str, id: TileId) -> Arc<Plane> {
        let dw = self.info.data_window;
        let r = id.rect();
        match self.tiles.get(&id).and_then(|t| t.layers.get(layer)) {
            Some(p) if dw.intersect(&r) == r => Arc::clone(p),
            Some(p) => {
                let mut out = Plane::zero();
                for y in r.y0..r.y1 {
                    for x in r.x0..r.x1 {
                        if dw.contains(x, y) {
                            let i = Plane::index(id, x, y);
                            out.px[i] = p.px[i];
                        }
                    }
                }
                Arc::new(out)
            }
            None => Arc::new(Plane::zero()),
        }
    }
}
