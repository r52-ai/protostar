# PlanarTracker

**M3 Windows preview · Design accepted and desktop UAT passed on 25 December 2026**

[Interactive prototype](../design/ux/protostar-planartracker.html) · [Practice shot](../examples/track-a-screen/guide.md) · [Node help](../nodes/planar-tracker/lesson.md) · [M3 plan](roadmap.md)

Use PlanarTracker when a flat surface turns in perspective. Use
[Tracker2D](m3-tracking.md) to follow individual features such as a bolt,
a corner or a tracking marker. PlanarTracker measures detail across the
surface, so its four corners can fall on areas with little texture.

![ProtoStar at frame 1021. The grid stays on the display while an excluded column passes in front. The Properties panel shows 59% support.](images/planar-tracker.png)

## Try a screen replacement

Open **File → Open an example → Track a moving screen**. This generated
960 × 540 shot runs from 1001 through 1041 at 24 fps. No downloads are
required. The [browser study](../design/ux/protostar-planartracker.html)
simulates the interactions. The desktop build measures the plate pixels.

1. Select **Surface** and choose **Show plate**. On 1001 click **Draw
   surface**, then place the outer corners of the teal display clockwise
   from the top left. The first corner is orange. Escape cancels an
   unfinished outline. The fourth click commits the outline in one edit.
2. Check **Exclude**. The foreground column supplies animated alpha on
   this input. Scrub to see how much of the display it covers, then
   return to 1001. Enable **Grid** to judge perspective against the rim.
3. **Step forward** to 1002. Once the grid follows the screen, **Track
   forward** to 1041. At 1021 the grid should bridge the column and match
   both visible sides. Watch for sliding along the horizontal edges.
4. Under **Export motion** choose **Artwork** in the **Insert** list and
   click **CornerPin**. Merge the pinned artwork over **Background**,
   then merge **Foreground** over the result. The column should now
   cross in front of NORTHBOUND. Excluding a foreground element from
   tracking does not composite it back over the insert.
5. Select **Surface** again. Choose **Stabilize plate** and view the new
   CornerPin. The original display should stay in its reference position
   while the rest of the plate moves. Inspect the edges for transparency.

## Viewer and Properties

| Situation | What the artist sees and can do |
|---|---|
| No surface | Choose a sharp frame, pause and draw a convex quad. Use one node per plane. |
| Exact pose | Solid handles and a perspective grid. Drag a corner to reshape the outline or drag inside to move it. Crossed edges are rejected. |
| Manual pose | The reading says **Manual**. Starting a pass here samples fresh texture. Passing through a manual frame preserves it and refreshes the anchor for subsequent frames. |
| No sample | Hollow handles show the nearest pose. Use **Use pose from …**, drag into place or **Redraw here**. The preview alone does not create a measurement. |
| Running | Follow progress or cancel. A completed run is one undoable edit. A cancelled or stale job cannot overwrite newer work. |
| Weak match | The pass stops at the last reliable pose. **Fix frame** jumps to the problem. Correct it on a visible frame and resume. If it is fully hidden, track the visible sections separately. |
| Reviewing | **Ref** returns to the stabilization reference. **Set reference** selects a measured pose. **Edit track** offers trimming on either side and clearing the surface. |

**Support** is the percentage of usable anchor patches that still agree
with the same perspective model. At the crossing, 37 of 63 patches agreed,
so the panel showed 59%. It is a useful check on coverage. Judge placement
by watching the rim and grid. A reflection can still fool the tracker.

Open **Match settings** if a pass stops. **Search radius** defaults to 20
full-resolution pixels per frame and accepts 3–48. Increase it for fast
motion. **Min. match** defaults to 75% and accepts 40–100%. This threshold
applies to each patch. Lowering it admits weaker candidates, including
false matches. First check for an inverted matte, motion blur or a surface
that spans two depths. Support below 55% draws attention in the panel.

## Image and data contract

- `protostar.planar-tracker@1` has one required plate, `in`, an optional
  matte, `exclude`, and the unchanged image, `out`. Normal CPU and GPU
  renders pass the plate through. Only an explicit analysis job measures
  motion. The matte must match the plate format. Alpha above 0.01 excludes
  pixels. A fully opaque greyscale image therefore excludes everything.
- Store an empty surface or four enabled entries in the existing version 1
  `tracks` parameter. Order is top left, top right, bottom right, bottom
  left in full-resolution image coordinates, with Y increasing downwards.
  All four share the same frames and scores. An absent score marks a
  manual pose. The reference must have a pose. A partial quad, invalid
  winding or an inconsistent set of samples is rejected.
- The analysis anchor is the start of a run or the most recent manual pose
  encountered in its direction. The stabilization reference is independent.
  Tracking a middle frame in both directions does not require resetting it.
- Each pass can advance up to 10,000 whole frames. The shared 100,000
  sample limit permits 25,000 four-corner poses. The analysis region
  including its search margins is limited to 12 million pixels.

## Motion estimate

1. Read the full-resolution plate and optional matte in the previous
   outline's bounding box plus the search radius and 10 pixels of margin.
   Use scene-linear luminance. Skip excluded and non-finite samples.
2. Divide the plane into 9 × 7 cells. Compare up to nine locations per cell
   for texture, keeping at most one well-spaced feature per cell. Require
   at least eight usable features before starting.
3. Warp the anchor's 11 × 11 patches into the last accepted pose and search
   near each predicted location using normalized correlation. Refine to
   subpixel positions and discard ambiguous or weak matches.
4. Test 160 deterministic four-pair hypotheses. Fit a normalized projective
   transform with eight free coefficients. Rank by inliers within 1.8 px,
   breaking ties by residual error. Refit and require at least eight pairs
   within 1.5 px, half the candidates, coverage of at least four of nine
   spatial cells and 30% support from the original patches.
5. Reject a degenerate or folded projection, a horizon crossing or an
   implausible corner jump. Keep the completed part of a weak run. Never
   extrapolate through a fully hidden surface.

Implementation lives in the [node](../nodes/planar-tracker/reference.rs),
[matching code](../nodes/planar-tracker/matching.rs),
[projection solver](../nodes/planar-tracker/geometry.rs) and
[desktop controls](../crates/protostar-app/src/tracker/surface.rs).

## Editable exports

All three actions require two or more consecutive poses with no gaps
and a reference inside the range. CornerPin and Stabilize plate create
ordinary CornerPin nodes with independent editable keys. Re-export
after correcting measurements. Existing exports retain their edits.

- **CornerPin** sends the full graphic rectangle to the four measured
  positions on each frame. The source can be connected later.
- **Stabilize plate** maps each frame's plane to the reference plane,
  applies that mapping to the full image rectangle and keys those four
  destinations. If a projective horizon crosses the format, the export
  stops. Check overscan and crop as needed.
- **[Clone Paint](m3-clone-paint.md)** copies the measured poses into a new
  paint node. Strokes follow the plane in perspective. Connect a mask
  separately to protect passing foreground objects during the repair.

## Verification and next work

The Windows release build used the actual Viewer controls on the practice
shot. The generator's animated CornerPin provided independent expected
coordinates for comparison after measurement.

| Check | Observed on 25 December 2026 |
|---|---|
| 41 poses, including the initial manual frame | 164 corner comparisons, 0.2077 px median error and 0.9511 px maximum |
| Partial occlusion at 1021 | 58.73% support. The pass continued through 1041. |
| Stabilization | The inverse export mapped all four measured corners back to their reference coordinates within 0.0001 px on every frame. This checks the export math separately from tracking accuracy. |
| Recovery and persistence | Manual adjustment, Undo, cancellation, stale jobs, save and reopen passed. |
| Additional node tests | Forward and reverse motion, outliers, masking, loss of detail, invalid outlines and manual recovery passed. |

Run the focused [native exercise](../crates/protostar-app/tests/planar.rs)
and [node tests](../nodes/planar-tracker/tests.rs) with a GPU-capable
desktop test environment.

```sh
cargo test --locked --release -p protostar-nodes planar
cargo test --locked --release -p protostar-app --test planar -- --nocapture
```

**Next review** covers a filmed screen or sign at delivery resolution.
Measure independent landmarks through occlusion, reflections, repeated
detail and blur. Check correction, proxy alignment, stabilization edges
and the reopened comp. The generated shot establishes repeatability.
It cannot establish accuracy on filmed material.
