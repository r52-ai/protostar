# Merge

Merge combines two images, **A** and **B**, pixel by pixel and channel by
channel. Choose a layer of each and an operation, and the result is written
into a layer of the output. Every other layer of B passes through untouched.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| Operation | operation | How A and B combine (below). |
| Mix | mix | 0 leaves B as it was, 1 gives the full result. |
| A layer, B layer | A channels, B channels | Which image layer to use of each input. They list the layers its image has. |
| Write to | output | The image layer the result goes in. A new name adds a layer; an existing one keeps the channels Merge doesn't compute. |
| mask input | mask | Limits the merge to where the mask's alpha is, as mix does everywhere. |

As in Nuke, **B** is the background: the image that flows down the main line
of the graph, and what a disabled Merge passes through. **A** is what you
bring in from the side. The top of the settings says what is connected to each.

The last three are under **Image layers**. Leave them alone for an ordinary
merge: `rgba` is the picture you see, and all three start as it.

**A, B and Result** above the viewer show each input and what they make. Only
the view changes. Use them to ask: is it A that is wrong, or how it is merged?

## The ideas {#ideas}

### Premultiplied colour

Renderers write **premultiplied** colour: each pixel's colour has already
been multiplied by its alpha. A pixel at the soft edge of an object, 30%
covered by red, stores R = 0.3 and A = 0.3, not R = 1 and A = 0.3.

Premultiplied colour makes the most common operation a single line. To put A
over B, keep all of A, and let through as much of B as A doesn't cover:

```
over = A + B × (1 − a)        where a is A's alpha
```

The same formula applies to every channel, alpha included. Porter and Duff
set this out in 1984, and almost every compositor since works this way.
Merge expects premultiplied inputs. If you merge unpremultiplied colour with
`over`, edges come out too bright or too dark.

### The operations

A and B are the two values of one channel; a and b are the two inputs'
alphas.

| Operation | Formula | Typical use |
|---|---|---|
| over | A + B(1 − a) | Put a foreground on a background |
| under | A(1 − b) + B | The same, with the roles swapped |
| plus | A + B | Add light: light groups, glows, flares |
| minus | A − B | Take one pass out of another |
| from | B − A | The same, with B kept on the main line |
| multiply | A × B | Apply a shadow or occlusion pass |
| screen | A + B − AB, or max(A, B) when both are above 1 | Add light without passing white |
| max | max(A, B) | Combine mattes |
| min | min(A, B) | Intersect mattes |
| difference | \|A − B\| | Compare two images: identical pixels give black |
| atop | Ab + B(1 − a) | A over B, but only where B is |
| xor | A(1 − b) + B(1 − a) | Each where the other isn't |
| in | Ab | A, cut to B's shape |
| out | A(1 − b) | A, with B's shape cut out |
| mask | Ba | B, cut to A's shape |
| stencil | B(1 − a) | B, with A's shape cut out |

The names, formulas and the B/A convention follow Nuke's Merge, so a Nuke
artist can read the graph without translating. The last six are the rest of
Porter and Duff's set; `in`, `out` and `stencil` are how the A3_FIGHT comp
cuts elements to each other's mattes.

`screen` is defined for values from 0 to 1. A scene-linear render often has
highlights above 1, and there the formula would darken the result: 4
screened with 2 gives 4 + 2 − 8 = −2. So when both values are above 1,
screen takes the larger one instead.

### Choosing layers

A render often has its light split into **light groups**: one layer per
light, such as `key`, `fill` and `rim`, which add up to the beauty. Because
Merge picks a layer from each input, it can rebuild the beauty from them:

```
Merge1: A = key,  B = fill     plus → rebuild
Merge2: A = rim,  B = rebuild  plus → rebuild
```

Both inputs of Merge1 can be the same Read, with different layers chosen.

**Write to** can name a new layer, such as `rebuild`, which keeps the first
`rgba` untouched to compare with. Nothing seems to happen in the viewer until
you look at that layer: **View rebuild** beside the list takes you there.
B has no such layer, so with Mix at 0 it is empty.

If the footage is swapped for a render without a layer you chose, the setting
keeps its name and says it is missing. Pick the one that takes its place.

### Which alpha?

Light groups and most other AOVs are RGB only, with no alpha. For each
input Merge uses the chosen layer's own `a` channel if it has one, otherwise
the image's `rgba` alpha, which is the object's coverage, otherwise 0. So
`over` with an RGB-only AOV as A still respects the object's edges.

### Channels, windows and missing inputs

- **Channels** are matched by name across the two layers. The output layer
  has every channel either side has; one missing on one side counts as 0.
- **Windows.** The output keeps B's format; its data window is the union of
  A's and B's, so A outside B's pixels still shows.
- **Missing inputs.** With no A, B passes through. With no B, A merges onto
  nothing. With neither, the node shows an error.
- **Writing into an existing layer.** Merge replaces only the channels it
  computes: adding RGB-only light groups into `rgba` replaces R, G and B and
  keeps `rgba`'s alpha.
- **Mix and mask** blend towards B's own output layer:
  `out = B + (result − B) × mix × mask`.

## In other apps {#aka}

Nuke: Merge (and its Plus, Multiply, Screen… presets) · After Effects:
layer blend modes and track mattes · Fusion: Merge · DaVinci Resolve:
Fusion's Merge, Color page layer mixer

## Checked against {#checked}

Every operation's formula against Foundry's Merge reference, with one case
per operation in `tests/cases.toml` whose expected values come from the
formula. Not sampled from Nuke: these are definitions, not approximations.
r52Protostar's golden test rebuilt a beauty from its light groups bit for
bit with `plus`.
