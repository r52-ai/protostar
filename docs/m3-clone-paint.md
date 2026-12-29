# Clone Paint

**M3 Windows preview · Desktop UAT passed on 25 December 2026**

[Practice shot](../examples/clean-a-panel/guide.md) · [Node help](../nodes/clone-paint/lesson.md) · [Interactive study](../design/ux/protostar-clonepaint.html) · [M3 roadmap](roadmap.md)

Use ClonePaint to remove a marker, blemish or wire. Borrow nearby texture
on each frame or take it from a frame where the surface is clear.
The rest of the shot keeps moving. The browser study simulates the
controls. The desktop exercise uses a measured track and rendered pixels.

![A cyan cross marks the source on the teal panel. The amber brush surrounds the marker. The Properties panel shows a 24 px radius and a 41-frame track.](images/clone-paint.png)

## Try two repairs

Choose **File → Open an example → Clean a moving panel**. The generated
RELAY sign moves across 41 frames at 960 × 540 and 24 fps. The marker
disappears for the last two frames. No external footage is required.

1. At 1001 select **Follow**. Choose **Track forward**, return with
   **Ref 1001**, then click **Export motion → Clone Paint**. The selected
   node opens in the Viewer. Check for **Tracked 1001–1041**.
2. **Borrow nearby texture.** Keep **Current** and **All**. Choose
   **Pick source**, then click bare teal metal about four dot widths left
   of the marker at (496, 292). Click the red centre at (592, 292).
   Scrub to 1021 and 1039. Compare **1 · ClonePaint1** with **2 · Plate**.
   Disable the stroke before trying the next method.
3. **Borrow a clean frame.** At 1041 click **Hold** and pick the now
   clean spot at (752, 252). Scrub back to 1001. The cyan cross should
   land on the red dot. Set **Range** to 1001–1039 and stamp the dot.
   Compare 1039 with 1040. The repair ends when the plate becomes clean.
4. Drag to make another stroke, remove it, then Undo. Toggle the first
   two strokes independently. Save a copy and reopen it to check the
   brush settings, source frames and tracked movement.

## Viewer and Properties

Pause on a whole frame with ClonePaint selected and its result displayed.
Use **Show paint** to return from another view. Playback, wipes and
staged comparisons suspend editing. Viewer overlays stay out of renders.

| Control | Behaviour |
|---|---|
| Pick source or Alt-click | Sample a position in full-resolution pixels. The cyan cross follows the tracked surface when scrubbing. During a drag it moves with the brush. |
| Amber ring | Click to stamp once or drag to lay down a path. Release commits one edit. Escape abandons the draft or cancels a pick. |
| Plate or Clean | Sample the unpainted plate or a separate, aligned image with the same format and selected layer. Connect the optional Clean input to expose the choice. |
| Current or Hold | Current samples the moving source on each frame. Hold selects one source frame. Use playhead updates that frame. |
| Frame, All or Range | Set when the repair is visible. Frame covers the draw frame alone. All covers the available span. Both endpoints of Range are included. |
| Radius, Softness, Opacity | Start at 24 px, 35% softness and 100% opacity. Supported radii run from 0.5 to 1024 full-resolution pixels. Pressure scales radius when supplied. |
| Strokes | The newest stroke appears first. Toggle visibility, jump to its draw frame, load its brush for reuse or remove it. Edit selected stroke changes the lifetime, sampling time or opacity. |
| Channels, mix and mask | Limit the repair to a layer, channels and mask. Invert the mask if white identifies a foreground object to protect. |

**Hold** answers “Which frame supplies the texture?” **Frame** answers
“How long should this repair last?” A stroke can use a single clean source
frame for the whole shot. New stroke settings leave saved strokes alone.

## Motion and storage

- For a fixed image, add **Draw and make → ClonePaint** and connect the
  plate to **in**. For movement, export from a tracker with at least two
  consecutive measured poses and a valid reference.
- [Tracker2D](m3-tracking.md) uses translation for one point. Multiple
  points fit translation, rotation and uniform scale. [PlanarTracker](m3-planar-tracking.md)
  supplies four corners for perspective. Each export stores a snapshot.
  After correcting the track, export again. An existing repair keeps its
  original poses. Outside the measured span, the plate passes through.
- The [version 1 parameter](../crates/protostar-graph/src/paint.rs)
  on `protostar.clone-paint@1` stores strokes in draw order and an optional
  sequence of clockwise quadrilaterals. Each stroke stores its draw frame,
  input, source position, optional held frame, lifetime, brush settings,
  enabled state and path samples with pressure. Positions use the draw
  frame's coordinates. The comp stores instructions and poses, without a
  copy of the source pixels.
- Per node, validation allows 1,024 strokes, 100,000 path samples, 25,000
  consecutive poses and eight distinct held input and frame combinations.
  Use another node to continue beyond those limits.

## Rendering

The [renderer](../nodes/clone-paint/reference.rs) prepares active brushes
once per frame. Strokes sharing a held input and frame share a dependency.
The tile request includes the destination plate and the source regions
needed for the intersecting segments. Coordinates account for proxy scale.

Each output pixel maps back to the draw pose. Add the offset from the first
brush point to the source and project into the chosen source pose. Sample
the original input bilinearly. Skip samples outside the data window.
Overlapping segments within one stroke use maximum coverage, so doubling
back preserves the chosen opacity. Later strokes composite over earlier
ones. In GPU sessions the brush uses the CPU tile renderer with transfers.
Large brush paths and multiple held frames can add processing cost.

## Verification

On 25 December 2026 the Windows release build ran both repairs on the
generated shot. The checks sampled five locations moving with the panel
on each frame and compared CPU and GPU sessions.

| Check | Observed result |
|---|---|
| Tracking | Maximum position error below 0.02 px against the generated move. A cross picked at 1041 returned to the marker on 1001. |
| Red centre, 1001–1039 | Both repairs brought red below 0.012 at the marker on all 39 affected frames. Four comparison points stayed unchanged. |
| End of the range | The held repair matched the original plate at the sampled points on 1040 and 1041. |
| CPU and GPU sessions | Maximum absolute channel difference below 0.00036 at the sampled locations. This comparison covers the complete graph with the shared CPU brush. |
| [Desktop tests](../crates/protostar-app/tests/clone_paint.rs) | Point and perspective exports, stamping, drawing, cancellation, selection, removal, Undo, held sampling and reopening passed. |
| [Renderer tests](../nodes/clone-paint/tests.rs) | Tile boundaries, proxy scale, source timing, pressure samples, masking, motion range, stroke order and invalid data passed. |

The artist accepted the Windows cleanup exercise. Check for drift,
seams and a jump at the end of the repair on filmed material with
grain and motion blur. Physical tablet pressure and long-shot performance
remain open checks.
