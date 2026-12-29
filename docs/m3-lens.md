# LensDistortion and STMap

**M3 Windows preview · 25 December 2026 · Desktop UAT pending**

[Try the example](../examples/check-a-lens/guide.md) · [Follow a pixel in a browser](../design/ux/protostar-lens.html) · [LensDistortion](../nodes/lens-distortion/lesson.md) · [STMap](../nodes/st-map/lesson.md)

Straighten a plate, work on the flat image and return the composite to
the original lens. When the lens department supplies a coordinate map,
use STMap to sample the plate directly.

| 2 · Plate | 1 · Correct |
| --- | --- |
| ![Bowed lines on the generated plate](images/lens/plate.png) | ![Straightened chart with missing corners](images/lens/correct.png) |

## First comparison

Open **File → Open an example → Check a lens**. Click the numbered
Viewer tabs at frame 1001. All six top-level nodes are local to the comp.
Open the Grid group to see how the chart is made.

| Compare | What to look for |
| --- | --- |
| 2 Plate and 1 Correct | The top and bottom lines straighten. The corners now fall outside the plate. |
| 3 Restore and 2 Plate | The rings return to their photographed positions. Two passes of filtering can soften fine lines. |
| 4 ViaMap and 1 Correct | The two corrections coincide. Changing Origin on ViaMap to Top left swaps the top and bottom letters. Return it to Bottom left. |

On a shot, insert tracked artwork between the two lens operations. For a
cleaner background, redistort the new artwork alone and merge it over the
original plate. Check overscan before trimming to the delivery format.

## Viewer and Properties

Pause on **Correct**, select it in the graph and enable **Viewer grid**.
The straight lines are a viewing aid. They disappear during playback and
comparisons and never render. The grid follows the viewed lens. If another
node is displayed, view the selected lens to compare it with the grid.

- **Undistort** straightens the photograph. Set **Distortion K1** for the
  overall bend, **Edges K2** for the outer edges and **Lens centre** for
  an off-axis lens. The example uses +0.22 and −0.02. Start at zero on
  both controls to see the untouched input.
- **Redistort** restores the photograph's geometry. Keep both signs.
  **Pixel aspect** at zero follows the input format. Set the actual
  width-to-height ratio of a pixel if the format carries square pixels
  for anamorphic material.
- **Image** outputs the warped layers. **Valid area** outputs white where
  the source data window supports the filter. Transparent artwork inside
  the window can still have valid coverage. Switch back to **Image**
  when done. **ST map** outputs source coordinates for reuse.
- **Add redistort** or **Add undistort** connects the opposite warp below
  the lens with zero finishing overscan. **Create ST map** adds a parallel
  lens reading the original source. It starts with the same direction and
  overscan. Both actions link K1, K2 and centre through expressions.
  Filter and pixel aspect are copied and can be changed independently.
- Select the generated map and choose **Apply to source** to connect the
  original plate and the coordinates to a new STMap. Each action adds one
  node and shows it in the active Viewer slot. Undo removes the addition
  and restores that slot. Existing downstream connections stay intact.

## Coordinates and coverage

The radial model uses the display centre plus the full-resolution offset
in pixels, positive right and down. Scale horizontal distances by pixel
aspect and normalize radius by half the aspect-corrected display diagonal.
At a straight radius `r`, the recorded radius is
`r × (1 + K1 × r² + K2 × r⁴)`. Undistort asks where a straight output
pixel was recorded. Redistort solves the reverse lookup on the first
monotonic branch. Unresolvable coordinates are transparent. This manual
model does not estimate calibration from footage.

Overscan extends the data window by the selected number of pixels on each
side. The format, lens origin and UV normalization stay fixed. A larger
window can keep pixels displaced past an edge. It cannot recover missing
photography. Proxies scale the pixel controls with the image. Both nodes
support Bilinear, Bicubic and Nearest sampling with black outside the data
window. Bicubic can overshoot high-contrast edges.

### Import and export

1. Write the **ST map** output to a full 32-bit float EXR in working space
   with display processing and LUT baking off. Preserve its data window.
   For a zero-based pixel index `(x, y)` from the top left, the identity
   map stores `R = (x + 0.5) / width` and `G = 1 − (y + 0.5) / height`.
   Overscan coordinates can extend outside 0–1. Invalid projections carry
   zero alpha. A valid projection can still sample outside the plate.
2. Import that file with a dedicated Read and enable **Raw data** to
   bypass colour conversion and premultiplication. On a directly attached
   Read, **Enable raw data** in STMap changes that Read for every consumer.
   Keep colour footage on a separate Read.
3. Connect the image to **Source** and the coordinates to **Map**. Check
   both names in Properties. The output uses the map's format and data
   window and keeps the source layers. A map can address any source pixel,
   so budget for the complete source window on large shots.
4. Choose **Map layer** and the coordinate pair. ProtoStar defaults to
   Red / Green, Bottom left and Image edges. Other maps can use Blue /
   Alpha, U / V, X / Y or S / T. Choose Top left for maps measured down
   from the top. Choose Pixel centres when zero and one denote the first
   and last pixel centres. Disable **Use map alpha** for unused black
   alpha. Missing alpha and alpha used as a coordinate skip this weighting.

## Verification

These are synthetic Windows release checks. Position error is measured
in pixels. Channel error is the absolute difference between sample values.

| Check | Result |
| --- | --- |
| CPU round trip on a 960 × 540 coordinate ramp, 96 px overscan, K1 −0.16, K2 +0.045, centre (+14, −7), pixel aspect 1.25 | 8,040 supported points, maximum 0.000183 px. Target below 0.5 px. |
| Native GPU identity and both warp directions | Identity preserved every chart pixel. Peak channel difference between direct and mapped warps was 0.00048828125. |
| Raw EXR on disk | Tagged colour and named UV inputs preserved coordinates. A generated full-float map retained its values and 32 px overscan through Write and Read. |
| Reopened finished, zeroed and imported-map comps | Sampled 945 positions per image on CPU and GPU. Disk and live map results agreed exactly at the sampled GPU positions. |
| Desktop | Verified grid and output changes, linked branches, single-step Undo, rename, save and reopen. |

See the [renderer tests](../crates/protostar-nodes/tests/lens.rs) and
[desktop test](../crates/protostar-app/tests/lens.rs). For production
qualification, compare a filmed calibration grid and an independently
generated lens EXR at delivery resolution. Inspect edge coverage, fine
detail, animated coefficients and GPU memory use at shot scale.
