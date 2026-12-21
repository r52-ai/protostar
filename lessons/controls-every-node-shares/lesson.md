# The controls every node shares

Four settings turn up on nearly every node that changes a picture. Learn
them once and you know half of every node you will ever meet.

## The ideas {#ideas}

### Mask: where {#mask}

![No mask: the whole room goes orange](everywhere.jpg)
![Masked to the window, at half strength](masked.jpg)

A mask is a picture whose alpha says where the node may work. At 1 the change
shows in full, at 0 the input comes through untouched, and between them you
get a blend. Any picture with an alpha will do: a Shape, a Roto, a key, or an
object's own alpha.

### Mix: how much {#mix}

**Mix** blends the result with what came in. 1 is all of it, 0 is none. Use
it to judge a change: drag it to 0 and back, and you see exactly what the
node does.

A good habit: push a setting until it is clearly too much, then bring Mix
down until it stops showing.

### Layer: which picture {#layer}

One wire can carry many pictures at once, such as a render's light passes.
**Layer** picks which one the node changes. The rest pass through. See
[Channels and layers](../channels-and-layers/lesson.md).

### Channels: which numbers {#channels}

**Channels** narrows it further: the colour, the alpha, or single channels.
Colour nodes leave alpha alone unless you say so, because changing the colour
of a thing shouldn't change its shape. Blur and Transform take both, because
the shape moves with the colour.

## Try it {#try}

`WarmUp` should warm only the window, but it tints the whole room. Wire
`WindowShape` into its mask. Then set its Mix to 0.5.

## In other apps {#aka}

Nuke: the mask input, *mix* and *channels* on most nodes · After Effects: an
adjustment layer with a mask, and an effect's Compositing Options · Fusion:
the Effect Mask input and *Blend*

## Check yourself {#check}

- **Is a mask at 0.5 the same as Mix at 0.5?** In that spot, yes. The two are
  multiplied together.
- **Your mask does nothing. What do you check?** Its alpha. A picture can look
  white and still have an alpha of 0.

## For developers {#dev}

`out = in + (result − in) × mix × mask`. A node gets this by declaring it in
its `node.toml`. See `design/specs/node-style-guide.md`.
