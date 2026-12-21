// SPDX-License-Identifier: MIT OR Apache-2.0
//! Rectangles and the tile grid. Coordinates are format pixels, x to the
//! right and y down from the display window's top-left corner, as EXR
//! stores them. Rectangles are half-open: `x0..x1` by `y0..y1`.

/// The side of a tile in pixels (ADRs 0008, 0017).
pub const TILE: i32 = 256;

/// Pixels in one tile.
pub const TILE_PIXELS: usize = (TILE * TILE) as usize;

/// A half-open pixel rectangle. Empty when `x1 <= x0` or `y1 <= y0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Rect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Rect {
    pub const EMPTY: Rect = Rect { x0: 0, y0: 0, x1: 0, y1: 0 };

    #[must_use]
    pub const fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> Self {
        Self { x0, y0, x1, y1 }
    }

    /// `width` × `height` at the origin.
    #[must_use]
    pub const fn size(width: u32, height: u32) -> Self {
        Self { x0: 0, y0: 0, x1: width as i32, y1: height as i32 }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }

    #[must_use]
    pub fn width(&self) -> u32 {
        (self.x1 - self.x0).max(0) as u32
    }

    #[must_use]
    pub fn height(&self) -> u32 {
        (self.y1 - self.y0).max(0) as u32
    }

    #[must_use]
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }

    /// The overlap; empty rectangles come out as [`Rect::EMPTY`].
    #[must_use]
    pub fn intersect(&self, o: &Rect) -> Rect {
        let r = Rect::new(self.x0.max(o.x0), self.y0.max(o.y0), self.x1.min(o.x1), self.y1.min(o.y1));
        if r.is_empty() { Rect::EMPTY } else { r }
    }

    /// The bounding box of both; an empty side is ignored.
    #[must_use]
    pub fn union(&self, o: &Rect) -> Rect {
        match (self.is_empty(), o.is_empty()) {
            (true, _) => *o,
            (_, true) => *self,
            _ => Rect::new(self.x0.min(o.x0), self.y0.min(o.y0), self.x1.max(o.x1), self.y1.max(o.y1)),
        }
    }

    /// Grown by `dx` and `dy` on every side (shrunk when negative).
    #[must_use]
    pub fn expand(&self, dx: i32, dy: i32) -> Rect {
        if self.is_empty() {
            return Rect::EMPTY;
        }
        let r = Rect::new(self.x0 - dx, self.y0 - dy, self.x1 + dx, self.y1 + dy);
        if r.is_empty() { Rect::EMPTY } else { r }
    }

    /// Moved by `dx` and `dy`.
    #[must_use]
    pub fn offset(&self, dx: i32, dy: i32) -> Rect {
        if self.is_empty() {
            return Rect::EMPTY;
        }
        Rect::new(self.x0 + dx, self.y0 + dy, self.x1 + dx, self.y1 + dy)
    }

    /// The tiles that touch this rectangle, row by row.
    #[must_use]
    pub fn tiles(&self) -> Vec<TileId> {
        if self.is_empty() {
            return Vec::new();
        }
        let (tx0, ty0) = (self.x0.div_euclid(TILE), self.y0.div_euclid(TILE));
        let (tx1, ty1) = ((self.x1 - 1).div_euclid(TILE), (self.y1 - 1).div_euclid(TILE));
        (ty0..=ty1).flat_map(|ty| (tx0..=tx1).map(move |tx| TileId { tx, ty })).collect()
    }
}

/// A tile of the grid: tile `(tx, ty)` covers pixels `tx*256..(tx+1)*256`
/// by `ty*256..(ty+1)*256`. The grid is the same for every node, so tiles
/// line up between a node and its inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TileId {
    pub tx: i32,
    pub ty: i32,
}

impl TileId {
    /// The tile holding pixel `(x, y)`.
    #[must_use]
    pub fn at(x: i32, y: i32) -> Self {
        Self { tx: x.div_euclid(TILE), ty: y.div_euclid(TILE) }
    }

    #[must_use]
    pub fn rect(&self) -> Rect {
        Rect::new(self.tx * TILE, self.ty * TILE, (self.tx + 1) * TILE, (self.ty + 1) * TILE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_cover_negative_and_partial_rects() {
        assert!(Rect::EMPTY.tiles().is_empty());
        let r = Rect::new(-10, 0, 300, 256);
        let t = r.tiles();
        assert_eq!(t, vec![TileId { tx: -1, ty: 0 }, TileId { tx: 0, ty: 0 }, TileId { tx: 1, ty: 0 }]);
        assert_eq!(TileId::at(-1, -1), TileId { tx: -1, ty: -1 });
        assert_eq!(TileId { tx: -1, ty: 0 }.rect(), Rect::new(-256, 0, 0, 256));
        assert_eq!(Rect::size(1920, 1080).tiles().len(), 8 * 5);
    }

    #[test]
    fn set_operations() {
        let a = Rect::new(0, 0, 10, 10);
        let b = Rect::new(5, 5, 20, 20);
        assert_eq!(a.intersect(&b), Rect::new(5, 5, 10, 10));
        assert_eq!(a.union(&b), Rect::new(0, 0, 20, 20));
        assert_eq!(a.intersect(&Rect::new(10, 0, 20, 10)), Rect::EMPTY);
        assert_eq!(Rect::EMPTY.union(&a), a);
        assert_eq!(a.expand(-5, -5), Rect::EMPTY);
        assert_eq!(a.expand(2, 1), Rect::new(-2, -1, 12, 11));
    }
}
