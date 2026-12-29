# Tracker2D design and implementation

**M3 preview · 25 December 2026 · Windows**

[Interactive prototype](../design/ux/protostar-tracker2d.html) · [Practice shot](../examples/track-a-sign/guide.md) · [Node lesson](../nodes/tracker-2d/lesson.md) · [Roadmap](roadmap.md)

## The artist's task

An artist wants a title to move with a sign. They need to see which detail is being followed, inspect a suspicious frame and keep working with ordinary animation tools. The graph should show where measurement ends and a creative choice starts.

Tracker2D reads one image, records full-resolution observations and passes its image through unchanged. It never starts analysis when the Viewer, a Write or a thumbnail evaluates the graph. Artists explicitly choose which motion to apply, to which image, and in which direction. Export creates a separate node with ordinary keys on the same graph level. The existing branch stays connected.

## Try the two builds

- **Browser** — open the HTML file locally. It starts with one point at frame 1013. Track forward and scrub the title and stabilization previews. Turn on **Obstruction at 1022**, track again, choose **Fix frame 1022**, correct the point and continue. The motion, scores and outputs in this interaction study are simulated. **Four corners** seeds a demonstration. The browser never writes a comp.
- **Desktop** — use **File → Open an example → Track a moving sign**. Select **Follow**. At frame 1001 click **Add point**, then the top left outer cyan corner near (240, 232). Click **Step forward**. Expect approximately (248, 228) at 1002. **Track forward** ends at 1041 near (560, 232). The desktop measures actual input pixels. It starts with no markers so the artist can choose them. No downloads or cloud account are required.

![Four tracked points on the generated sign in the native ProtoStar Viewer and Properties panel](images/tracker-2d.png)

## Panel and Viewer

The node is in the **Transform** shelf. Type **Tracker2D** or **Point Tracker** in node search. The card summarizes point count or enabled count. The native Properties header keeps rename, enable, pin and reset. The body groups point editing, analysis, then export. The compact list scrolls independently for many markers. Narrow views wrap the transport into pairs. The list includes track name, enabled state, first and last observation, score or **Manual** and selected coordinates. The endpoints describe observed extent. A gap is shown as **No sample**.

| Action | Behaviour and feedback |
| --- | --- |
| Add point | Pause and show the tracker in the active Viewer slot. Click once inside the image. Placement ends after one point. Escape or Cancel placement exits. The first placement sets the reference. |
| Show plate | Select and view the tracker. Use this to get back from an insert, a wipe or the stabilized result. |
| Select or enable | Selection controls the detailed overlay, trimming and removal. The checkbox includes the point in analysis and exports. Disabled points keep their observations. |
| Drag a marker | Preview locally, then commit one manual key on release. A hollow marker shows the nearest known position on a missing frame. Click it to confirm that position or drag to correct it. |
| Ref / Set reference | Jump to the resting pose or use the current whole frame. A new reference changes future exports. Existing exports retain their keys. |
| Step / Track | Step one frame or run to inclusive play In or Out. All enabled points need an exact start sample. Progress reports the last complete frame. Cancel discards the uncommitted run. |
| Weak or ambiguous match | Stop on the last complete frame. Name the point, failed frame and reason. **Fix frame** jumps to that frame. Place every missing enabled point there, or disable those you cannot place. Resume from the corrected frame. |
| Trim before / after | Trim the selected track on one side of the playhead, preserving the observation under it. Trimming also removes manual keys on that side. Remove point deletes one track. Each action can be undone. |
| Export motion | The common contiguous span and motion model are shown before export. Gaps and references outside the common span block export with a reason. |

The selected point has an amber centre and pattern outline, a cyan search boundary and a trail. The trail omits jumps across missing samples and shows up to 32 frames behind and 8 ahead. A dark outline and labels keep it readable on bright images. Other points use compact markers. The interface uses words as well as colour for manual observations, missing samples and warnings. Overlay interaction is disabled while playing, waiting for the correct Viewer frame, comparing staged changes or analysing. Coordinates use the source format in pixels, origin at the top left, x right and y down. The Viewer handles scaling, zoom and pan.

### Matching controls

| Control | Default | Range | How to adjust |
| --- | --- | --- | --- |
| Pattern radius | 8 px | 3–24 | A radius of 8 measures a 17 × 17 patch. Include edges in two directions. Increase for noise or weak texture. Avoid mixing foreground and background. |
| Search radius | 24 px | 1–80 | Maximum candidate displacement per axis from the previous position. The outer square includes the pattern radius. Increase for fast motion. Cost rises roughly with the square of search width. |
| Min. match | 0.75 | 0.10–1.00 | Minimum normalized correlation. A 90% match describes similarity. It gives no probability of correctness. Raise it if the point drifts. Inspect blur or occlusion before lowering it. |

Settings apply to the node and stay folded by default. The pattern comes from the playhead at the start of each run. A manual key encountered during the run becomes the new pattern. The export reference is an independent choice.

## Motion outputs

| Output | Use it for | Mapping |
| --- | --- | --- |
| Match move | Select a title or graphic under **Insert**. Align it at the reference frame. | A new Transform animates that input from the reference to the tracked pose. With **Connect later**, wire a comp-sized insert into the generated Transform. Merge its output over the plate. |
| Stabilize plate | Review an inverse move or prepare for cleanup. | A new Transform connected to Tracker2D maps the current pose back to the reference. Edges may become transparent. Choose any crop or overscan separately. |
| CornerPin | Replace a rectangular screen. Enable exactly four points in creation order, top left, top right, bottom right, bottom left. | The four absolute corners drive a new CornerPin on the insert. A crossed or collapsed quad is refused. The whole insert fills the quad. |
| Track Roto copy | Pick a Roto in the same graph whose shapes align with the plate at the reference. | A new Roto uses the tracker for format. It bakes every reference shape, including handles, feather offsets and feather width. The source Roto stays editable. Pre-existing animation in the original is sampled only at the reference. |

[Clone Paint](m3-clone-paint.md) creates a paint node with a snapshot of the measured motion. Paint follows the track inside the measured span. Outside it the plate passes through.

The other exports create independent keys. Select the new node and press **1** to inspect it. Re-export after changing a track. Keys outside the measured span follow the ordinary parameter hold rules. The artist must review any unseen frame. Choose a same-format insert when the alignment is defined in plate coordinates.

### Place the tracked title

Choose **Title** as the insert and **Match move**. Add a Merge with the generated Transform on A and **Plate** on B. View the Merge, pause at frame 1022 and select **Title**. Drag inside the gold box to position TRANSIT. Hold **Shift** to move horizontally or vertically. Drag a corner to resize with the opposite corner fixed. These gestures edit [Text](../nodes/text/lesson.md#place-a-title-in-the-viewer) and leave the Transform keys intact. Scrub back to 1001 and forward to 1041 to check the result.

### Geometry

For a single point, use translation. For two or more enabled points fit one least-squares similarity over corresponding points. Subtract each set's centroid, sum dot and signed cross products, and divide each by the summed squared radius of the reference points. These produce coefficients a and b for the screen-space matrix `[[a,-b],[b,a]]`. The translation maps the reference centroid onto the target centroid. Reject zero spread or collapsed scale. No outlier rejection is implied. Disable independently moving features.

Transform rotation is counterclockwise, so it uses the negative screen angle with successive angles unwrapped. The default pivot is the input image centre. Its translation key is the mapped centre minus the original centre. Stabilization inverts the full similarity, including translation, before deriving keys. Roto positions use the complete transform. Handle vectors and feather offsets use the linear part and feather width uses the magnitude of the scale.

## Analysis and persistence

- [Node](../nodes/tracker-2d/reference.rs) — CPU analysis requests the upstream image at full resolution, following the input port and the tracker's time offset. It requests a small region of the rgba layer, clips to the format and data window, and uses scene-linear RGB luminance before Viewer adjustments. Render and display remain normal CPU and GPU pass-through operations.
- Matching removes the pattern mean, normalizes energy and scores every candidate with zero-mean normalized cross-correlation. A fixed subsampling stride bounds the work for large patterns. Independent parabolic fits refine horizontal and vertical peaks where neighbours are available. Reject a flat seed, a clipped seed, a low peak, or a competing peak more than two pixels away within 0.015 of the winner.
- [Track data](../crates/protostar-graph/src/tracking.rs) — `protostar.tracker-2d@1` has one constant `tracks` parameter and three static controls. Each point has a unique name, enabled flag and strictly increasing keys. A missing score means manual. No key means unobserved. The payload below is the value inside `const`.

```json
{
  "version": 1,
  "reference": 1001,
  "points": [
    {
      "name": "Point 1",
      "enabled": true,
      "keys": [
        { "frame": 1001, "at": [240.0, 232.0] },
        { "frame": 1002, "at": [248.0, 228.0], "score": 0.99 }
      ]
    }
  ]
}
```

- [Job lifecycle](../crates/protostar-app/src/tracker/mod.rs) — analysis runs off the UI thread against a comp snapshot. A job is tied to the document generation, revision, tracker and playhead. Playback, a competing edit, changing selection, scrubbing, media refresh and explicit cancellation retire the result. The command layer stores a successful batch with one `param.set`. A rejected frame contributes no partial observations. Only the completed interval is replaced. Old keys beyond a stop are preserved, so trim a bad tail before retracking it. A failed read or invalid template aborts the batch.
- [Exports](../crates/protostar-app/src/tracker/export.rs) use a single `node.add` command. The host assigns key IDs. The reference, enabled state and samples survive save and reopen. No image patches, plate pixels, transient progress or browser state are embedded.
- V1 accepts up to 32 points and 100,000 total observations. A single run may advance at most 10,000 frames and must fit the observation budget. Roto export has a separate cap of 100,000 baked vertices including feather points.

## When a moving feature changes

If the last good marker is still on the feature, start another run there. Its new template can follow the changed appearance. If the marker has drifted, move it to the correct detail first. If it disappears completely, disable the track or leave a gap. Do not lower the threshold simply to force a complete path.

## Verification and next work

Run the release tests from the repository root.

```powershell
cargo test --release --locked -p protostar-graph tracking::
cargo test --release --locked -p protostar-nodes --lib tracker:: -- --nocapture
cargo test --release --locked -p protostar-app --lib tracker::
cargo test --release --locked -p protostar-app --test tracker --test text_placement -- --test-threads=1
```

The HD test measures 48 observations after the seed against known fractional motion. The first Windows run measured 0.0973 px median and 0.1473 px maximum error on that synthetic fixture. The target is at most 1 px median. The native UI tests use actual Viewer pointer events and check Undo, persistence, cancellation, stale results, four-point tracking and all motion exports.

To run the optional test with your own footage, set `PROTOSTAR_TRACK_PLATE` to an EXR sequence path with a `####` token. Set `PROTOSTAR_TRACK_SEED` to six comma-separated integers in the order start, end, x, y, pattern radius, search radius. Run `cargo test --release --locked -p protostar-app --test tracker local_plate_trial -- --ignored --nocapture`. The trial checks the last complete frame and score threshold. A deliberate stop can pass. Inspect the image and the reported sample count separately.

Before M3 sign-off, check motion blur, repeated texture, fast camera moves, proxy switching, a shot with substantial occlusion and a long real sequence. The patch matcher follows local translation. Rotation and scale come from multiple moving points. It does not estimate perspective from a surface, predict through occlusions, solve a 3D camera or automatically update earlier exports. For surface tracking with an exclusion matte, follow the [PlanarTracker guide](m3-planar-tracking.md).
