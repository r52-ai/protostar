// SPDX-License-Identifier: MIT OR Apache-2.0
//! Where the names of wires and ports go in the graph, measured on screen:
//! clear of the cards, of what is on them, of the arrowheads and of each
//! other. One with no free place isn't shown until the pointer, or a wire
//! that would fit, asks for it.

use egui::{Rect, Vec2, vec2};

/// How much a name matters: the lower ones get their places first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Need {
    /// Under the pointer, or where a dragged wire would go: always shown.
    Asked,
    /// A wired A or B, which say what a Merge does.
    Main,
    /// Any other wired input, and an output other than the main one.
    Wired,
    /// An input with nothing in it, on a card the pointer is over.
    Spare,
}

/// A name and where it could go, the best place first.
#[derive(Clone, Debug)]
pub struct Label {
    pub text: String,
    pub need: Need,
    pub places: Vec<Rect>,
}

/// A wire, as far as names keep off it: from and to.
pub type Segment = [egui::Pos2; 2];

/// The place each label gets, in their order, or `None` where there is
/// none. `solid` is never covered but by one asked for; a second wire is
/// only when there is nowhere better.
#[must_use]
pub fn place(labels: &[Label], view: Rect, solid: &[Rect], wires: &[Segment]) -> Vec<Option<Rect>> {
    let mut out = vec![None; labels.len()];
    let mut order: Vec<usize> = (0..labels.len()).collect();
    order.sort_by_key(|i| labels[*i].need);
    let mut taken: Vec<Rect> = Vec::new();
    for i in order {
        let l = &labels[i];
        let free = |r: &Rect| {
            let r = r.shrink(0.5);
            view.contains_rect(r) && !solid.iter().chain(&taken).any(|s| s.intersects(r))
        };
        // How many wires a place is over; a name on its own is over one.
        let over = |r: &Rect| wires.iter().filter(|w| crosses(**w, *r)).count();
        let best = l.places.iter().filter(|r| free(r)).min_by_key(|r| over(r).max(1)).copied();
        let best = best.or_else(|| l.places.first().copied().filter(|_| l.need == Need::Asked));
        if let Some(r) = best {
            taken.push(r);
            out[i] = Some(r);
        }
    }
    out
}

/// Whether a straight line goes through `r`.
#[must_use]
pub fn crosses([a, b]: Segment, r: Rect) -> bool {
    let d = b - a;
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for (p, d, min, max) in [(a.x, d.x, r.min.x, r.max.x), (a.y, d.y, r.min.y, r.max.y)] {
        if d.abs() < 1e-6 {
            if p < min || p > max {
                return false;
            }
            continue;
        }
        let (u, v) = ((min - p) / d, (max - p) / d);
        (t0, t1) = (t0.max(u.min(v)), t1.min(u.max(v)));
    }
    t0 <= t1
}

/// The places for a name `size` big on the wire from `a` to its arrow's tip
/// at `b`: on it, from the arrow back, then at either side of it.
#[must_use]
pub fn along([a, b]: Segment, size: Vec2, head: f32) -> Vec<Rect> {
    let d = b - a;
    let long = d.length();
    if long < 1.0 {
        return Vec::new();
    }
    let dir = d / long;
    let reach = |v: Vec2| v.x.abs() * size.x / 2.0 + v.y.abs() * size.y / 2.0;
    let half = reach(dir);
    let first = head + half + 3.0;
    let last = long - half - 4.0;
    let mut out = Vec::new();
    let mut at = first;
    while at <= last && at <= first + 90.0 {
        out.push(Rect::from_center_size(b - dir * at, size));
        at += 12.0;
    }
    let side = vec2(-dir.y, dir.x);
    let off = reach(side) + 4.0;
    for back in [head + 4.0, long / 2.0, head + 24.0] {
        for s in [1.0, -1.0] {
            out.push(Rect::from_center_size(b - dir * back.min(long) + side * off * s, size));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Pos2, pos2};

    const VIEW: Rect = Rect { min: Pos2::ZERO, max: Pos2 { x: 400.0, y: 400.0 } };

    fn label(need: Need, wire: Segment) -> Label {
        Label { text: "A".into(), need, places: along(wire, vec2(16.0, 14.0), 11.0) }
    }

    #[test]
    fn a_name_moves_off_a_card_in_its_way() {
        let wire = [pos2(10.0, 100.0), pos2(200.0, 100.0)];
        let free = place(&[label(Need::Main, wire)], VIEW, &[], &[wire])[0].unwrap();
        assert!((free.center().y - 100.0).abs() < 0.1, "on its wire: {free:?}");
        let card = Rect::from_center_size(free.center(), vec2(30.0, 30.0));
        let moved = place(&[label(Need::Main, wire)], VIEW, &[card], &[wire])[0].unwrap();
        assert!(!moved.intersects(card));
    }

    #[test]
    fn a_and_b_go_before_the_rest_and_one_asked_for_always_shows() {
        let wire = [pos2(100.0, 100.0), pos2(100.0, 132.0)];
        let one = |need| {
            let l = label(need, wire);
            Label { places: l.places[..1].to_vec(), ..l }
        };
        let got = place(&[one(Need::Spare), one(Need::Main)], VIEW, &[], &[]);
        assert!(got[0].is_none() && got[1].is_some());
        assert!(place(&[label(Need::Asked, wire)], VIEW, &[VIEW], &[])[0].is_some());
        assert!(place(&[label(Need::Wired, wire)], VIEW, &[VIEW], &[])[0].is_none());
    }

    #[test]
    fn a_line_through_a_box() {
        let r = Rect::from_min_max(pos2(10.0, 10.0), pos2(20.0, 20.0));
        assert!(crosses([pos2(0.0, 0.0), pos2(30.0, 30.0)], r));
        assert!(!crosses([pos2(0.0, 0.0), pos2(30.0, 5.0)], r));
        assert!(!crosses([pos2(0.0, 0.0), pos2(8.0, 8.0)], r));
    }
}
