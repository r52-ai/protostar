# Blur

Blur softens an image by averaging each pixel with the pixels around it. It
is the simplest filter, and the base of glows, soft mattes and shadows.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| Size | size | How far the blur spreads, in pixels, across and down. Unlink the two to smear one way only. 0 doesn't blur that way. |
| Filter | filter | The shape of the average: Gaussian (the usual), Quadratic, Triangle or Box. |

Layer, Mask and Mix work as for every image node, with one difference:
**Channels starts at Colour and alpha**, since a cut-out's colour and alpha
have to spread together. For a lens out of focus use
[Defocus](../defocus/lesson.md), which keeps highlights as crisp discs; for
a matte's edge alone, [EdgeBlur](../edge-blur/lesson.md).

## The ideas {#ideas}

### A weighted average

Each new pixel is the sum of the pixels around it, each times a weight. The
weights follow a curve, the **filter**, highest at the centre. They add up
to 1, so a flat area keeps its brightness and only edges and detail spread.

### Size is the width at half height

For a gaussian, a size of 10 makes a curve 10 pixels wide where it is half
as tall as at the centre. It goes on, ever thinner, to 1.5 times the size,
where it is cut off at about 0.2% of its peak. Maths books give a
gaussian's width as σ instead: `σ = size / 2.3548`.

| Filter | Shape, with t = distance ÷ size | Reaches |
|---|---|---|
| Gaussian | `e^(−t² / 2σ²)`, σ = 1 / 2.3548 | 1.5 × size |
| Quadratic | `¾ − t²` to t = ½, then `½ (1.5 − t)²` | 1.5 × size |
| Triangle | `1 − t` | the size |
| Box | 1 inside a box the size wide | half the size |

### Across, then down

A gaussian in two dimensions is one across times one down, so blurring
every row and then every column gives the same image as doing both at once.
A blur reaching 150 pixels then costs 600 multiplies a pixel instead of
90,000.

### Why alpha blurs too

A cut-out's edge colour has already been scaled by how much of the pixel
the object covers. Blur the colour alone and it spreads to where alpha
still says "nothing here", and the merged edge glows or goes dark. Blur
both and the result is still a correct cut-out.

### Past the edges

Pixels past the image's edges repeat the nearest one, as in Nuke, so a
bright sky at the top of frame doesn't fade to black.

## In other apps {#aka}

Nuke: Blur · After Effects: Gaussian Blur, Box Blur · Fusion: Blur

## Checked against {#checked}

Nuke Indie 17.1v3's Blur, at a high `quality`: all four filters on a
one-pixel line at whole and in-between sizes, and at the frame's edge,
within 0.000001 (`crates/protostar-nodes/tests/blur.rs`). At its default
quality Nuke shrinks the image for sizes over 15 and enlarges the result,
which is faster but not exact; ProtoStar always blurs at full size.
