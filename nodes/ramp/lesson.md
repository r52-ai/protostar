# Ramp

Ramp makes an image that changes from one colour to another, along a line or
out from a point. It is a sky, a vignette, a light falling off across a
floor, or most often a mask that fades an effect in across the frame.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| Type | shape | Linear, along the line from Start to End, or Radial, from a centre outwards. |
| Start, End | point 0, point 1 | Where the two colours are, in pixels from the top left. For Radial, the centre and a point on the rim. |
| Start colour, End colour | colour 0, colour 1 | The colours there. Before Start and past End they carry on unchanged. |
| Ease | ramp type | Even, or Smooth, which hides where the ramp starts and stops. |

As a mask: set Start colour's alpha to 0 and End colour's to 1, and connect
it to a node's `mask`. For a vignette: Radial, Start in the middle of the
frame, End at a corner, black at the end, merged over with a low Mix.

## The ideas {#ideas}

### How far along

For each pixel the node works out one number, `t`: 0 at Start, 1 at End. On
a straight ramp it is how far along the line the pixel is, whatever its
distance to the side. On a round one it is the distance from Start, with the
distance to End as 1. The colour is that share of the way from one to the
other.

### Even in light isn't even to the eye

Halfway along an even ramp from 0 to 1 the light is 0.5, and 0.5 looks much
closer to white than to black. The dark part seems squeezed into the start.
That is right for light falling off. For a ramp that looks even, put a
[Grade](../grade/lesson.md) with a Gamma of about 0.45 after it.

### Smooth ends

An even ramp changes its slope suddenly at both ends, and the eye is good at
spotting that: it sees a faint line, called a Mach band. Smooth eases in and
out with `t² (3 − 2t)`.

### Banding

A slow ramp in 8 bits shows steps. The comp holds half floats, so the steps
come from the screen or the file; a little [Grain](../grain/lesson.md) hides
them.

## In other apps {#aka}

Nuke: Ramp, Radial · After Effects: Gradient Ramp · Fusion: Background set
to Gradient

## Checked against {#checked}

Not checked against another app: worked by hand in
`crates/protostar-nodes/tests/generate.rs`.
