# Shuffle

Shuffle moves channels about: it brings a layer such as depth or one light
into view, puts a render's shadow where a mask is looked for, or takes an
alpha from another image. The pixels aren't changed, only which channel they
sit in.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| In layer | from layer | The layer of the main input to take channels from. |
| In 2 layer | copy from layer | The layer of the Copy from input to take channels from. |
| Out layer | to layer | The layer to fill. A name that isn't there yet adds a layer. |
| Red, Green, Blue, Alpha | channel routing | What fills each channel: a channel of either input, 0 or 1. |

| Input | What it's for |
|---|---|
| in | The image. Every layer but Out layer passes through. |
| Copy from | A second image to take channels from. Optional. |

| Output | What it gives |
|---|---|
| out | The image, with Out layer filled. |
| matte | What Alpha picks, as a matte: for an Erode, a MatteOp or anything else that takes one. |

Some common ones:

- **Look at a light:** In layer `light_key`, the rest as it is.
- **Use a layer as a mask:** In layer `shadow`, Alpha set to Red, and
  connect the `matte` output.
- **Use an image's own alpha as a matte:** change nothing, and connect the
  `matte` output.
- **Give an image a solid alpha:** Alpha set to 1.
- **Take another image's alpha:** connect it to Copy from, Alpha set to
  Copy's alpha. [CopyMatte](../copy-matte/lesson.md) does this for a matte,
  and multiplies too.

## The ideas {#ideas}

### An image is a stack of channels

Red, green, blue and alpha are four greyscale pictures that happen to be
shown together. A render carries many more: depth, each light on its own,
which object is where. They travel in named **layers** of up to four
channels. Most nodes work on one layer, usually `rgba`, so getting the right
picture into the right place is half of working with renders.

### Channels go by place

Not every layer has a red. Depth's one channel is called `z`, and a
direction has `x`, `y` and `z`. Shuffle goes by position: Red is a layer's
first channel, whatever its name.

### What isn't there changes nothing

A light usually has no alpha of its own. Bring it into `rgba` and Alpha has
nothing to take, so the alpha already there stays. That is what you want:
the light's colour with the object's own edge.

## In other apps {#aka}

Nuke: Shuffle, ShuffleCopy, Copy · After Effects: Set Channels, Shift
Channels, EXtractoR · Fusion: Channel Booleans

## Checked against {#checked}

Not checked against another app: it copies values, worked by hand in
`tests/cases.toml` and `crates/protostar-nodes/tests/layers.rs`.
