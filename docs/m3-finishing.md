# Grain matching and optical defocus

**M3 Windows preview · 26 December 2026 · Desktop UAT pending**

[Interactive comparison](../design/ux/protostar-finishing.html) ·
[Match grain on a repair](../examples/match-grain/guide.md) ·
[Shape out-of-focus lights](../examples/shape-bokeh/guide.md)

A clean repair often reveals itself in motion. The surrounding plate moves
and its grain changes, while the repair looks frozen. Defocus changes how
detail and highlights spread. Grain adds texture after the insert has the
right focus. Both controls live on the existing nodes.

## Viewer and Properties

### Match a repair

| Before | Match applied |
|---|---|
| ![Smooth patch inside the amber border](images/finishing/before.png) | ![Changing texture restored on the repair](images/finishing/after.png) |

1. Show **1 Result** at 1001 and select **Match** in the graph. The
   active Viewer image supplies the reference. The selected [Grain](../nodes/grain/lesson.md)
   receives the settings. In a shot, this lets you view a plate while
   working on an insert or a masked repair.
2. Choose **Sample Viewer**. Click on the left panel away from edges.
   The square measures 128 × 128 source pixels. Hold Shift to sample
   64 × 64. Escape, right click or **Cancel sample** stops the pick.
3. Compare the **Plate** and **Proposed** swatches. Both show fine detail
   at the same gain. The proposal has an independent seed. Inspect the
   channel sizes and shared percentage. Hover the numbers to see the
   measured linear RMS. Sampling leaves the comp untouched.
4. **Apply match** changes six controls in one Undo step. **Clear sample**
   dismisses the swatches. Saved comps retain applied settings without
   embedding source pixels.
5. Click **2 Before** and **1 Result** at 100% zoom and play 1001–1024.
   Watch the amber panel on the right. **3 Plate** shows the original
   and **4 Match** isolates the repair.

Sampling requests the active RGB layer at full resolution on a background
worker, before the display transform. Zoom, display LUT and proxy size
do not change the measurement. Use a single paused view. Incomplete
squares, missing RGB, transparency, invalid pixels, a blank patch or a
strong edge produce guidance. A change of frame or revision discards a
pending result. A weak fit carries an approximate label.

| Control | Result of Apply match |
|---|---|
| Amount | 1 |
| Size | Estimated red, green and blue grain sizes in pixels |
| Shared grain | Estimated common contribution across RGB |
| Irregularity | 0.6 per channel, the value used for calibration |
| Intensity | 0 per channel for a constant match at this exposure |
| Black | Per-channel noise amplitude that reproduces measured strength |

A key or expression on any of these controls protects the whole set.
Seed, Minimum, Through alpha, layer, mask and mix stay as set. Keep
**Through alpha** on for a premultiplied insert. Avoid adding a second
layer of grain over an already grainy plate.

### Shape a highlight

| Hexagon | Anamorphic |
|---|---|
| ![Six-sided highlights at a 19 px radius](images/finishing/iris.png) | ![Vertical oval highlights at the same radius](images/finishing/oval.png) |

Select **Iris** with **1 Iris** showing. The [Defocus](../nodes/defocus/lesson.md)
preview uses a fixed scale. It shows the outline a point of light takes.
**Size** sets the long radius in pixels. **2 Round** provides the circular
comparison and **3 Lights** the sharp source.

- **Round** restores a circle. **Pentagon** and **Hexagon** use straight
  blades with a vertex pointing up. **Anamorphic** gives a tall oval.
  Each preset changes only aperture settings in one Undo step. Driven
  aperture settings disable the presets. Animated focus stays editable.
- **Blades** reveals 3–12 sides, clockwise **Rotation** in degrees and
  **Roundness** from 0 for a polygon to 1 for a circle. **Iris aspect**
  accepts 0.25–4. At 0.5 the highlight is tall, at 2 it is wide.
- **By depth** reveals **Depth layer**, **Focal plane** and **Maximum**.
  Use the same units for focus and depth. In **4 FocusPull**, the red
  channel of **Range** goes from 2 to 4. Play 1001–1041. Focus travels
  from amber to blue, holds at blue from 1018 through 1024, then returns.

## Rendering

The [sampler](../nodes/grain/match.rs) removes a fitted plane from
each channel, then measures residual RMS and horizontal and vertical
correlation at separations of 1, 2, 3, 4 and 6 pixels. A table generated
with the renderer covers sizes 1–8 px at 0.1 px intervals. The nearest
correlation profile gives size. Dividing measured RMS by model RMS gives
Black. Pairwise channel correlation estimates Shared grain.

For shared fraction r, the renderer combines each independent field X
with the sum of all three. Its own weight is sqrt(1 − r) and the weight
on the sum is (sqrt(1 + 2r) − sqrt(1 − r)) / 3. At zero each field
remains independent. At one the channels share a texture and retain
their individual amplitudes. Zero is the compatibility default.

The [aperture model](../nodes/defocus/aperture.rs) supplies the
Properties outline and both render paths. It measures the distance from
the contributing point to the output pixel. Keeping this direction
consistent makes odd-sided highlights agree with the preview. The
kernel normalises weights and accounts for aperture area. The calculation
uses the same footprint for tiles and cropped requests. A circular iris
at aspect 1 is the compatibility default.

For a positive depth z, the radius is the smaller of **Maximum** and
**Size × |1 − Focal plane / z|**. Missing or invalid distance samples use
the far limit. A sharp foreground limits how far a blurred background
can spread across it. For large focus changes, defocus separate elements
before merging so the background contains the detail behind the foreground.

## Verification

These are measurements from generated charts on Windows. The bundled
examples require no external media. The comparisons in the browser are
GPU renders, independent of any changes to a local comp.

| Check | Observed result |
|---|---|
| [Estimator](../crates/protostar-nodes/tests/grain_match.rs) | Six generated fits across different sizes, seeds and RGB sharing. Largest size error 0.3 px. Invalid, blank and hard-edge samples rejected. |
| [Grain controls](../crates/protostar-app/tests/grain_match.rs) | Review before Apply, cancel, Undo, Redo, reopen, half-resolution viewing and protection of keyed controls. |
| Saved repair, frames 1001–1024 | 144 samples per side per frame on each device. Across 3,456 samples per side, the largest relative difference in channel RMS was 1.30%. The grain changed every frame. All sampled alpha values stayed at 1. |
| [Optics](../crates/protostar-nodes/tests/defocus.rs) and [GPU comparison](../crates/protostar-nodes/tests/gpu.rs) | Odd-blade direction, 90° rotation, roundness, squeeze, tile boundaries and a depth EXR. Total light from an isolated point stayed within 0.0001 of the input in the even-blur check. |
| [Aperture controls](../crates/protostar-app/tests/aperture.rs) | A preset change preserved the keyed focus pull. Undo and Redo restored the expected shape. A preset click left a two-key Iris aspect curve and the history unchanged. |
| Saved focus pull, frames 1001–1041 | Sampled lamp centres at (86, 74) and (634, 74). Peak relative CPU/GPU difference across those probes was 0.067%. Frames 1001 and 1041 agreed, as did 1018 and 1024. |
| Combined native HD render | Two 1920 × 1080 frames of Lights with a 7-blade, 8 px iris at 23°, aspect 0.65 and roundness 0.15, followed by the matched Grain. All RGBA values were finite. Alpha stayed at 1. The largest relative CPU/GPU difference in the six RGB channel means was 0.0056%. |

A separate HD check enlarged the 720 × 404 chart with Reformat set to
Fill and Cubic. The filter sampled black outside the source at the
boundary. Minimum alpha was 0.768 after scaling and about 0.874 after
defocus. Grain preserved the defocused alpha statistics on both devices.
Check overscan before softening an enlarged plate if an edge looks dark.

The Windows release suite passed 890 tests with 11 opt-in tests ignored.
Formatting and Clippy with warnings denied passed.

## Production checks still open

Compare a real repair at delivery resolution in motion, in shadows and
highlights. One patch measures a single exposure. Compression, sharpening
and fine texture can imitate grain. Adjust Black and Intensity for a wider
range. Existing noise may need removal before matching.

Check filmed point lights and depth edges independently. A single layer
cannot reveal hidden surfaces. Lens breathing, rings and spatially varying
bokeh are outside this model. Measure memory and playback on a full-size
shot before drawing performance conclusions from the example comps.
