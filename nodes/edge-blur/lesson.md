# EdgeBlur

EdgeBlur softens a matte along its edges and leaves the rest of it alone.
A key often comes out with an edge that is too hard, or that chatters
from frame to frame as noise in the plate flips pixels in and out. A
plain blur would soften that edge, but it would also soften everything
else: fine holes fill in, thin strands go grey, and the solid core picks
up dips from any speck. EdgeBlur blurs only where the matte is changing,
so the edge softens while the core stays solid and the background stays
clear.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| Size | edge blur size | How far the edge softens, in pixels, across and down. Unlink the two to soften one way more than the other, as for motion along one direction. 0 doesn't blur that way. |
| Filter | filter | The blur's shape: Gaussian (the usual), Quadratic, Triangle or Box. |
| Edge mult | edge width | How much of the edge's slope is softened. Higher blurs further into the core and the background; lower softens only the middle of the edge. |

EdgeBlur takes a matte and gives a matte. In the green-screen setup it
comes last on the matte side, after the Erode that chokes the matte, and
its output is the matte everything else uses: the CopyMatte that cuts
the subject out and the LightWrap that wraps the background around it.
Choke first and soften second: softening spreads the edge both ways, so
an edge that was in the right place is still centred on it.

## The ideas {#ideas}

### Finding the edge

EdgeBlur first blurs the matte, giving `b`. Where the matte is solid,
the blur is still 1; where it is clear, still 0; only near an edge does
it land somewhere between. That makes `b` itself a good measure of
where the edge is. The edge amount

```
e = 4 b (1 − b)
```

is 1 where `b` is one half, right on the edge, and falls smoothly to 0 as
`b` reaches 0 or 1. The output is the matte mixed towards its blur by
that amount:

```
out = a + e × (b − a)
```

In the middle of the edge the matte takes the whole blur; towards the
core and the background it takes less and less of it, and none at all
once the blur no longer reaches an edge.

### Edge mult

Edge mult bends the edge amount: `e` becomes `(4 b (1 − b))` to the power
of one over the edge width. At 1 it is the curve above. At 2, the default,
it is the square root, which lifts the small values: more of the slope on
either side of the edge takes the blur. Higher still, nearly everything
the blur reaches is blurred fully, and EdgeBlur comes close to a plain
blur. Below 1 the curve narrows to a thin line along the middle of the
edge.

### The blur

The blur is Nuke's, with its four filters. Each is a curve, highest at
the centre, sampled at whole pixels and scaled so its weights add up to
1, with `t` the distance over the size:

| Filter | Shape | Reaches |
|---|---|---|
| Gaussian | e^(−t² / 2σ²), so the size is its width at half height | 1.5 × the size |
| Quadratic | ¾ − t² to t = ½, then ½ (1.5 − t)²: close to a gaussian | 1.5 × the size |
| Triangle | 1 − t | the size |
| Box | 1 across a box the size wide, partly at its edges | half the size |

A gaussian of size 3 reaches 4 pixels each way. The blur runs across each
row and then down each column, which gives exactly the same result as
blurring over the whole square at once (each weight is the product of
one across and one down) but reads `2 (2r + 1)` pixels for each instead
of `(2r + 1)²`: 122 instead of 3721 at a size of 20.

### The edge of the image

Past the edge of the matte's data window, its edge pixels repeat, as in
Nuke. A matte that fills the frame, such as a subject cut off by the
bottom of it, stays solid right up to the frame's edge instead of
softening along it. The data window grows by the blur's reach, so a
matte smaller than the frame can soften outwards, but not past the
frame when it started inside it. A matte with a black border, as Nuke's
Crop leaves, repeats that black, and softens at its edge.

## In other apps {#aka}

Nuke: EdgeBlur, with the matte's alpha as its control channel,
`edge_mult` as Edge mult, and `crop` on · After Effects: Refine Soft Matte, Matte
Choker's softness · Fusion: the Blur in a keyer's matte controls ·
DaVinci Resolve: Blur Radius in a key's Matte Finesse

## Checked against {#checked}

Nuke 17.1's EdgeBlur (quality 100 so that it never shrinks the image),
in `tests/nuke.json`:

- with the alpha both blurred and its own control channel, gaussian,
  3072 pixels: 16 × 16 of a grey pattern and of a box, at sizes 1, 2.5,
  3 and 6.3 and edge widths from 0.5 to 5. The formulas above match every
  one to 0.00001.
- a single pixel blurred with each filter, at sizes 3, 4.3, 2.5 and 5
  across by 1.5 down, read across and down from it: 320 pixels, matched
  to 0.000001.

- the grey pattern inside a window smaller than the format, and filling
  it: a row and a column across Nuke's whole bbox, 204 pixels, matched to
  0.00001, and the bbox itself, which shows the edge pixels repeating
  past the data window and how far the window grows (ADR 0019).
 The cases in `tests/cases.toml`
work through dots, a matte's edge, one direction alone and the box filter
by hand.
