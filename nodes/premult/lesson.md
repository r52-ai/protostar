# Premult

Premult multiplies colour by alpha, or divides alpha back out. It exists for
one job: grading the soft edges of a render correctly.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| Mode: Multiply | premultiply | colour × alpha, the alpha held between 0 and 1 |
| Mode: Divide | unpremultiply | colour ÷ alpha, where alpha is between 0 and 1 |

The alpha is the layer's own A, or the image's `rgba` alpha if the layer has
none, so it works on light-group layers too. Layer, Mask and Mix work as for
every image node. Alpha itself never changes.

The usual pattern: **Premult (Divide) → Grade → Premult (Multiply)**.

## The ideas {#ideas}

### Why renders are premultiplied

A pixel at the edge of a red ball might be 30% covered by the ball. A
renderer stores the light that reached that pixel: 30% of the ball's red, so
R = 0.3, and alpha 0.3. That is premultiplied colour, and it is what makes
Merge's `over` a single line (see Merge's lesson).

### Why that matters for a grade

Ask a Grade to lift the shadows by 0.1. In the solid middle of the ball,
R goes from 1 to 1.1. On the edge pixel, R goes from 0.3 to 0.4, but the
lift should only have applied to the 30% of the pixel that is ball:
0.3 + 0.03 = 0.33. The edge comes out too bright, and a light fringe
appears around the object.

Divide first and the edge pixel becomes R = 1, the ball's own colour. Grade
it like the middle (1.1), then multiply by 0.3 again: 0.33. Right.

Multiplying by a constant is safe either way: (0.3 × 2) and (1 × 2) × 0.3
are the same. That's why Multiply and Highlights don't need this, but
Shadows, Offset and Midtones do.

### Alpha 0 can't be divided

Where alpha is 0 there is no object, so there is no colour to recover.
Dividing would mean dividing by 0. Divide leaves those pixels as they are.
That matters for light with no alpha, such as a glow or a lens flare: it
passes through Divide untouched.

### Alpha below 0 or above 1

An alpha outside 0 to 1 isn't a coverage any more; it comes from an
operation upstream, such as a matte subtracted from a smaller one. Premult
does what Nuke does with it. Multiply holds the alpha between 0 and 1
first: above 1 the colour stays as it is rather than brightening, and
below 0 it goes black rather than flipping negative. Divide works only
where the alpha is between 0 and 1 and leaves the rest alone, so solid
pixels and out-of-range ones pass through. Either way the alpha keeps its
value.

### No alpha is an error

A layer with no alpha of its own, in an image with no `rgba` alpha, has
nothing to multiply by. Premult says so rather than pass the image through,
so a missing alpha is noticed.

## In other apps {#aka}

Nuke: Premult and Unpremult · After Effects: Remove Color Matting (divide) ·
Fusion: Alpha Multiply and Alpha Divide · DaVinci Resolve: Fusion's nodes

## Checked against {#checked}

Nuke 17.1's Premult and Unpremult, sampled over 512 pixels in all four
channels (`tests/nuke.json`): 16 × 16 pixels of colour running below 0
and above 1, with an alpha from −0.5 to 1.5, 0 and 1 among them, in each
mode. The rules above match every one to 0.00001. The cases in
`tests/cases.toml` cover both modes, alpha 0, alpha outside 0 to 1, and
mix.
