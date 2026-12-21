# Channels and layers

A photo has red, green and blue. A render can have a hundred channels: the
light from each lamp, depth, motion, and which object is where. They let you
change a render long after it was made.

## The ideas {#ideas}

### Channels come in layers {#layers}

A **channel** is one number per pixel. A **layer** is a named group of them.
`rgba` is the one you look at. Others have names like `key`, `depth` or
`motion`. One EXR file can hold them all, and one wire carries them all.

Pick the layer to look at above the viewer. A setting that uses a layer, such
as a Grade's Layer or a Merge's A layer, lists the ones its image has.

### Light comes apart {#light-groups}

![The key light alone](key.jpg)
![The fill light alone](fill.jpg)
![Added up, with the key warmed](rebuilt.jpg)

Light adds up. So a renderer can save each lamp on its own, and adding them
gives the finished picture back exactly. These are **light groups**.

Now you can warm one lamp, dim another, and add them again. No waiting for a
new render.

### Layers that aren't pictures {#data}

**Depth** holds distance. **Normals** hold which way a surface faces. Ids say
which object it is. They are numbers to use, not colours to look at. Never
blur them, colour-correct them or convert their colour space: halfway between
two distances is a place where nothing is.

## Try it {#try}

`Render` holds a ball and its two lights, `key` and `fill`. `Rebuild` adds
the two. `WarmKey` should warm the key light, but it is changing `rgba`,
which `Rebuild` never reads.

Set the Layer of `WarmKey` to `key`. The bright side warms and the shadow
side stays cool.

## In other apps {#aka}

Nuke has layers and channels just like this, and Shuffle to move them. After
Effects needs EXtractoR or a similar effect to bring each one out to a layer
of its own. Fusion's Loader lets you assign channels by hand.

## Check yourself {#check}

- **You warm `rgba` instead. How does it differ?** Both lights warm, so the
  cool shadow side goes too.
- **Why must the lights be joined with Plus?** Because that is what light
  does. Over would let one hide the other.

## For developers {#dev}

[Shuffle](../../nodes/shuffle/lesson.md) moves channels between layers.
[Merge](../../nodes/merge/lesson.md#choosing-layers) picks a layer for each
of its inputs.
