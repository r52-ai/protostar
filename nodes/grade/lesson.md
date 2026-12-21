# Grade

Grade is the standard colour correction: set what counts as black and white
in the input, where they should end up, and how the middle bends between
them. Every setting can be set per channel, so the same node warms, cools or
balances an image, and with Channels set to alpha alone it shapes a matte.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| Blackpoint | blackpoint | The input value that should become black. |
| Whitepoint | whitepoint | The input value that should become white. |
| Lift | shadows | Where the black point ends up. Raises or lowers the darks. |
| Gain | highlights | Where the white point ends up. Brightens or darkens the lights. |
| Multiply | multiply | Scales the result. |
| Offset | offset (Nuke: add) | Adds to the result. |
| Gamma | midtones | Bends the middle: above 1 brightens, below 1 darkens; 0 and 1 stay put. |
| Contrast | contrast | Spreads values away from the pivot, or draws them in. |
| Pivot | contrast pivot | The value contrast leaves alone, mid grey (0.18) by default. |
| Black clamp | below 0 | Clamps to 0, on by default. |
| White clamp | above 1 | Off by default, because scene-linear light goes above 1. |

Each setting has one value for all channels until you split it into R, G, B
and A: Gain at R 1.1, G 1, B 0.9 warms the image. Layer, Channels,
Mask and Mix work as for every image node: by default Grade changes colour
and leaves alpha alone; **Alpha only** grades a matte in place.

## The ideas {#ideas}

### A straight line through two points

The heart of Grade is a straight line that sends blackpoint to lift and
whitepoint to gain:

```
A = multiply × (gain − lift) / (whitepoint − blackpoint)
B = offset + lift − A × blackpoint
v = A × in + B
```

With `in = blackpoint`, `v = lift`; with `in = whitepoint`, `v = gain`. So
"black point 0.05" means "the darkest thing in my plate, at 0.05, should be
black", and "Gain 1.2" means "white should be 20% brighter".

### Gamma, and what happens above 1

Gamma bends the values between 0 and 1 without moving either end:
`out = v ^ (1 / gamma)`. Gamma 2 is a square root: 0.25 becomes 0.5.

Scene-linear images have plenty of values above 1: lights, skies,
highlights. A power curve would run away there (gamma 0.5 would turn 10 into
100), so above 1 Grade continues in a straight line with the slope the curve
has at 1: `out = 1 + (v − 1) / gamma`. The pieces meet with the same slope,
so there is no kink. Nuke's Grade does the same; it isn't on Foundry's page,
and was found by sampling Nuke (gamma 0.5 turns 3 into 5, not 9).

### Contrast about a pivot

Contrast is applied to the input first, as Nuke's ColorCorrect does:
`in = pivot × (in / pivot) ^ contrast` for values above 0. Below 0 there
are no stops to count, so values there are only scaled, by
`pivot ^ (1 − contrast)`, again as ColorCorrect does. The pivot stays
put; values above it move up and values below it move down, evenly in stops,
which suits scene-linear light. Contrast 2 turns 0.36 (one stop over mid
grey) into 0.72 (two stops over). On a matte, a strong contrast with the
pivot near 0.5 hardens a soft edge.

### Grade in linear light, and mind premultiplied edges

In scene-linear values, doubling is one stop brighter, so Multiply and
Gain behaves like exposure. Renders are premultiplied: Multiply and
Gain are safe on premultiplied colour, since scaling commutes with
multiplying by alpha, but Lift, Offset, Gamma and Contrast change a
soft edge differently from the solid object. Unpremultiply first for those.

### Finite in, finite out

Equal black and white points would divide by zero, so the gap never falls
below 0.000001; gamma and the pivot have the same floor; and a result too
large for a float is held at the largest one, never infinity.

## In other apps {#aka}

Nuke: Grade (and ColorCorrect for contrast) · After Effects: Levels, Lift
Gamma Gain · Fusion: Color Corrector · DaVinci Resolve: Lift, Gamma, Gain

## Checked against {#checked}

Nuke Indie 17.1v3's Grade: 40 values, eight inputs from −0.2 to 3 through
five sets of settings, every knob but contrast, within 0.001%
(`tests/nuke.json`, sampled by `tests/nuke_check.py`). Contrast against
Nuke's ColorCorrect, whose master contrast is the same control: 40 values,
ten inputs from −0.2 to 20 at four contrasts from 0.5 to 2, within 0.001%,
with the black clamp off since ColorCorrect has none. ColorCorrect has no
pivot setting; its centre is 0.18, Grade's default, so other pivots are
ProtoStar's own.
