# CopyMatte

CopyMatte puts a matte into an image's alpha, and by default premultiplies
the colour by it, so the image comes out cut out and ready to merge over a
background. It is the step between building a matte and using it: the
Keyer, Erode, EdgeBlur and MatteOp shape the matte, and CopyMatte puts it
on the plate.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| Premultiply | premultiply | Multiply the colour by the new matte, so the image is cut out. On by default; turn it off when something after CopyMatte premultiplies. |

| Input | What it takes |
|---|---|
| In | The image to cut out, usually the despilled plate. |
| Matte | The matte to put in its alpha. A mask works too. |

A green-screen key ends with CopyMatte: the despilled plate into **In**,
the finished matte into **Matte**, and a Merge `over` the background
after it. Feed it the plate as it is, not premultiplied already;
premultiplying twice darkens the edges.

## The ideas {#ideas}

### Alpha and premultiplied colour

An image's alpha says how much of each pixel is covered: 1 solid, 0
empty, between for edges, hair and motion blur. Compositing works on
**premultiplied** colour, colour already multiplied by its alpha, because
then laying A over B is a single line, `A + B × (1 − a)`. A plate fresh
from the camera has colour everywhere; CopyMatte gives it its alpha and
multiplies the colour to match.

```
alpha  = matte
colour = colour × matte      with Premultiply on
```

Off, only the alpha changes, and the colour stays as it was: useful when
a grade or a filter must work on the colour first, and a Premult later
finishes the job.

### A matte below 0 or above 1

The alpha is the matte as it is. The multiply, as Nuke's Premult does,
holds the matte between 0 and 1 first: where the matte is above 1 the
colour stays as it was, and where it is below 0 the colour goes black,
though the alpha keeps the value. A matte out of range usually means an
operation upstream (a MatteOp subtract, say) needs a look.

### Other layers

Only `rgba` changes. An image without an alpha gains one; light groups
and other layers pass through untouched.

### The data window

The result covers the image's data window and the matte's together. Past
the matte's, the alpha is 0, so with Premultiply on the colour is 0 too.

## In other apps {#aka}

Nuke: Copy (rgba.alpha to rgba.alpha) and a Premult after it, or a
Shuffle; ChannelMerge into alpha · After Effects: a track matte, or Set
Matte · Fusion: Matte Control, with Post-Multiply Image · DaVinci
Resolve: a node's key input, and the alpha output

## Checked against {#checked}

Nuke 17.1's Copy, from rgba.alpha to rgba.alpha, and its Premult after
it, sampled over 512 pixels in all four channels (`tests/nuke.json`):
16 × 16 pixels of an image whose colour runs below 0 and above 1 and a
matte that does too, cropped so the pixels run past its bounding box,
with and without the Premult. The formulas above match every one to
0.00001, and the data window is the union, as Copy's is by default. The
cases in `tests/cases.toml` work through the range by hand.
