# InvertAlpha

InvertAlpha turns a matte inside out: what was solid becomes empty, what
was empty becomes solid, and a soft edge stays just as soft. Use it when
you have a matte of what to leave alone, and an effect should reach
everything else.

## Using it {#using}

There is nothing to set. Connect a matte, and use what comes out.

| Input | What it takes |
|---|---|
| In | The matte to turn inside out: a Roto's, a Keyer's matte output, or what Erode, EdgeBlur or MatteOp gives. |

| Output | What it gives |
|---|---|
| Out | The inverted matte, for a mask input, or CopyMatte's matte. |

Say two lamps in a shot must keep their look while the rest is graded:

1. Draw both lamps on one Roto, each as a shape of its own.
2. Select the Roto and press **Add Invert Alpha** in Properties. A new
   node takes the Roto's matte; the Roto stays selected, so you can go on
   drawing.
3. Connect InvertAlpha's output to the Grade's **mask**.

The grade now reaches everything but the lamps. In a mask, black leaves the
picture alone, white lets the effect through, and grey lets part of it
through.

The same matte can serve both ways. Connect the Keyer's matte straight to
the mask of the subject's grade, and through InvertAlpha to the mask of the
background's. The graph then shows which is which, even when the node has
another name: its card still says Invert Alpha under it.

To find it, press Tab over the graph and type `invert`.

## The ideas {#ideas}

### What is left of one

```
out = 1 − alpha
```

Each pixel comes from the same pixel of the matte and nothing else, so no
edge moves. A pixel a quarter covered comes out three quarters covered.
Inverting twice gives the matte back.

Only the alpha is read, and the result is the same in all four channels.
The picture's colours are not turned into a negative: for that, use
Multiply's Invert.

### After the shapes join, not before

A Roto has an **Invert shape** of its own, for each shape. That is a
different thing, because it happens before the shapes join.

Take two shapes that don't touch. Together they make two white islands on
black. InvertAlpha, after them, makes two black holes in white: everything
but the two. Turn on Invert shape for both instead, and the first shape
fills the second's inside while the second fills the first's. The result is
white everywhere, and nothing is protected.

```
the Roto:       m = 1 − (1 − a) × (1 − b)
InvertAlpha:    1 − m = (1 − a) × (1 − b)
```

### Past the edges

Where the input has no pixels its alpha is 0, so the inverse is 1. The
result covers the whole frame, and any pixels the input has beyond it. An
empty Roto inverts to solid white.

### Below 0 and above 1

Nothing is held between 0 and 1, as in MatteOp: a matte of 1.25 comes out as
−0.25.

### When something else fits better

MatteOp has an Invert too, the same sum on every channel, with a garbage
matte to take away after it. To cut one matte out of another, use
[MatteOp](../matte-op/lesson.md)'s Subtract. To draw the shapes, see
[Roto](../roto/lesson.md).

A ProtoStar from before this node can't render it. For a comp that must open
there, use a MatteOp in its place: the matte into **A**, nothing in B or
Garbage, and Operation on Invert.

## In other apps {#aka}

Nuke: Invert, on alpha · After Effects: Invert on a mask or a track matte,
and the Invert effect on alpha · Fusion: Invert on a mask input · DaVinci
Resolve: the invert switch on a key or a window

## Checked against {#checked}

The sum is the one MatteOp's Invert does, which matches Nuke 17.1's Invert
on alpha to 0.00001 (MatteOp's `tests/nuke.json`). This node itself has not
been compared with another application. The cases in `tests/cases.toml` are
worked by hand, `tests/invert_alpha.rs` checks it after a Roto with two
shapes, with soft edges, past the input's pixels and at a proxy size, and
the GPU is checked against the CPU.
