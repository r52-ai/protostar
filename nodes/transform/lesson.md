# Transform

Transform moves, turns, scales and skews an image about a centre: a plate
nudged into line, a logo shrunk into a corner, a sign turned to match a
camera.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| Translate | move | Pixels right, and down the screen. |
| Rotate | rotate | Degrees, counter-clockwise. |
| Scale | scale | 1 keeps the size, 2 doubles it. Unlink to scale across and up separately. |
| Skew X | skew across | Slants the image: points move right by this much per pixel up. |
| Skew Y | skew up | Slants the image: points move up by this much per pixel right. |
| Pivot | centre | What it turns and scales about, in pixels from the frame's centre. |
| Filter | filter | How new pixels are made from old ones (below). |
| Mix | mix | 0 leaves the image where it was, 1 gives the full move. |
| mask input | mask | Moves the image only where the mask's alpha is. |

Every layer moves together, so a matte stays lined up with its beauty.

Positions are the engine's: pixels from the top-left of the frame, y down.
Nuke counts y up from the bottom, so a move or centre copied from a Nuke
script has its y flipped on the way in; rotate, scale and skew mean the same
in both. The centre is measured from the frame's centre, so at 0, 0 it
follows the frame whatever its size.

What moves off the frame isn't lost: the image's data window follows it, as
Nuke's bounding box does, so a later Transform can bring it back.

## The ideas {#ideas}

### Pixels don't move, they're remade

An image is a grid of samples. Move it by 3 pixels and every sample lands on
another grid point: the move is exact. Move it by half a pixel and the
samples land between the grid points, and the new grid's values have to be
worked out from their neighbours. That's **resampling**, and every move that
isn't whole pixels, every turn and every scale does it.

So Transform runs backwards. For each pixel of the output it asks where that
point came from in the input, then looks at the input pixels around there
and blends them, weighted by distance. The weights are the **filter**.

### Filters: soft, sharp, and ringing

| Filter | Looks | Use |
|---|---|---|
| Impulse | Blocky: takes the nearest pixel, no blending | Whole-pixel moves, IDs and masks that must keep exact values |
| Cubic | Smooth, a little soft | The default |
| Keys, Simon, Rifman | Sharper, with a faint bright or dark edge (ringing) | Scaling up |
| Mitchell | Between soft and sharp | A careful all-rounder |
| Parzen, Notch | Soft, no ringing | Removing fine pattern |
| Lanczos4, Lanczos6 | Sharp | Scaling down |

The sharper filters have negative weights at a distance, which is what makes
them sharp and also what makes a thin bright line overshoot. Values can
briefly go below 0 or above the brightest input next to a hard edge.

Impulse on an exact boundary between two pixels takes the left one, or the
lower one on screen, as Nuke does: a half-pixel move with Impulse jumps a
whole pixel.

### Scaling down needs more pixels

Shrink an image to a third and each output pixel covers three input pixels
across. Sampling only around its centre would skip two of the three, and
fine detail would turn into shimmering pattern (aliasing). So when the image
shrinks, the filter widens by the same amount and averages everything the
output pixel covers.

### The algorithm

1. **The matrix.** Scale, then skew (across, then up), then rotate, then
   move, all about the centre: Nuke's order, so its settings mean the same
   here.
   ```
   out = T(centre + move) · R(rotate) · Ky · Kx · S(scale) · T(−centre) · in
   ```
   It is built with y up, as Nuke's is, and flipped into the engine's y
   down.
2. **Two passes.** Any such matrix splits into a pass down each column,
   which moves pixels up and down, and then a pass along each row, which
   moves them across. Each pass filters along one line, which is fast, and
   is how Nuke resamples, so the results match it.
3. **Filter positions on a 1/64 grid.** The distance from each input pixel
   to the sample point is rounded to 1/64 of a pixel before the filter is
   applied, as Nuke does.
4. **Widening.** Each pass widens the filter by how much the whole transform
   shrinks the input along that axis. A plain turn shrinks nothing, so it
   isn't softened.
5. **Near a quarter turn** the column pass would have to stretch without
   limit, so the input's x and y are swapped first, which moves whole
   pixels and loses nothing.
6. **Tile by tile.** Each output tile maps back to a region of the input,
   widened by the filter's reach; only that region is read.
7. **Mask and mix** blend the result with the input: `in + (moved − in) ×
   mix × mask`.

### Black at the edge, fading in

Outside the input is black, and it fades in through the filter. Nuke
repeats the edge pixel for about a pixel and then cuts to black, so only
the outermost pixel or two differ.

## In other apps {#aka}

Nuke: Transform · After Effects: a layer's Transform (Position, Scale,
Rotation, Anchor Point) · Fusion: Transform · DaVinci Resolve: Transform,
the Edit page's Zoom and Position

## Checked against {#checked}

Nuke Indie 17.1v3's Transform, 30 cases rendered by `tests/nuke_check.py`
into `tests/nuke/` from a 32 × 24 image with sharp detail in every channel,
compared away from the edge (`crates/protostar-nodes/tests/transform.rs`):

- moves, scales up and by halves, skews, turns, and the cubic filters match
  within 0.00001;
- shrinking by other amounts, Mitchell, and the Lanczos filters come within
  1% of the brightest value; Nuke widens and tabulates those filters a
  little differently;
- a turn with an uneven scale is compared once both are smoothed, which
  checks that every pixel landed in the right place;
- Nuke's Sinc4 isn't offered: on a half-pixel move Nuke weights its two
  sides unequally, which no symmetric filter reproduces.

The cases in `tests/cases.toml` check that whole-pixel moves are exact, that
a half-pixel move blends two pixels evenly, and Impulse's tie-break.
