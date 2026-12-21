# MatteOp

MatteOp combines two mattes into one, or turns one inside out, and can
take a rough garbage matte away from the result. It is how a key is built
from parts: a hard matte for the subject's core and a soft one for its
edges, joined; a roto shape added where the key fails; a rig cut out.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| Operation | operation | How A and B combine. Max keeps the more solid of the two at each pixel; Min the less solid; Multiply keeps only what both hold; Subtract takes B away from A; Invert turns A inside out and ignores B. |

| Input | What it takes |
|---|---|
| A | The main matte, and what a disabled MatteOp passes through. |
| B | The matte to combine with A. Left unconnected, it counts as empty. |
| Garbage | A rough shape to take away from the result: rigs, the edges of the screen, anything the key can't. |

Each input takes a matte: the Keyer's matte output, Erode or EdgeBlur
after it, or a roto shape. The result is a matte, for CopyMatte to put
into an image's alpha or for another matte node.

A typical key joins a hard core and a soft edge with **Max**: the core
keeps the subject solid where the soft matte is thin, and the soft matte
gives the edge its detail. **Min** keeps only the part of a matte inside
another, such as a key limited to a hold-out shape. **Subtract** cuts one
matte out of another, and **Multiply** does the same for soft shapes,
fading where B fades. **Invert** makes a matte of the background, for
working on everything but the subject.

## The ideas {#ideas}

### Per pixel

Each pixel of the result comes from the same pixel of A and B and nothing
else, so MatteOp never moves or softens an edge.

```
max:       out = max(a, b)
min:       out = min(a, b)
multiply:  out = a × b
subtract:  out = a − b
invert:    out = 1 − a
```

Max and Min are the matte versions of "or" and "and": for mattes of only
0 and 1 they are exactly that, and for soft mattes they keep the softer
edge's shape. Multiply is "and" for soft mattes: where both are half
solid, the result is a quarter.

### Garbage

A garbage matte is drawn loosely, well clear of the subject, around
whatever must go. MatteOp takes it away last, whatever the operation:

```
out = result × (1 − garbage)
```

The garbage is held between 0 and 1 first, so a garbage matte above 1
removes everything there and no more, and one below 0 removes nothing.

### Below 0 and above 1

Nothing else is held between 0 and 1, as in Nuke. Subtracting a matte
from a smaller one goes below 0, and inverting a matte above 1 does too.
A matte below 0 makes the image it cuts out show through as negative
light, so where that can happen, follow MatteOp with something that holds
it in range, or use Multiply with an inverted B, which can't go below 0
when both are in range.

### The data window

The result covers both A's data window and B's. An invert covers the
whole frame: where A is empty, its inverse is solid.

## In other apps {#aka}

Nuke: ChannelMerge on alpha (`max`, `min`, `multiply`, `minus` for
subtract), Merge on the alpha channel, Invert; a garbage matte with
ChannelMerge's `stencil` · After Effects: track mattes, and a layer's
masks set to Add, Subtract, Intersect · Fusion: Matte Control, Channel
Booleans, a garbage matte input on most keyers · DaVinci Resolve: the Key
Mixer, and a node's key input

## Checked against {#checked}

Nuke 17.1's ChannelMerge and Invert, on alpha, sampled over 2560 pixels
(`tests/nuke.json`): 16 × 16 pixels of three patterns that run below 0 and
above 1, for each operation, with and without a garbage matte through a
Clamp into ChannelMerge's stencil. The formulas above match every one to
0.00001. The cases in `tests/cases.toml` work through each operation and
the garbage matte's range by hand.
