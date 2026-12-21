# ColourSpace

ColourSpace converts an image from one colour space to another, through the
comp's OCIO config: an sRGB texture into ACEScg to comp with, a log plate
into linear, or a comp out to sRGB for a PNG.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| In | from | The space the image is in now. Empty: the space the image says it is in, the working space after a Read. |
| Out | to | The space to convert to. Empty: the comp's working space. |

Both empty, the node changes nothing, so it is safe to add. Names, aliases
and roles all work: `ACEScct`, `acescct_ap1` and `compositing_log` are the
same space in the ACES CG config. Layer, Mask and Mix work as for every
image node; alpha is never converted, because it measures coverage, not
colour. The image that comes out says it is in **Out**, so a later
ColourSpace with **In** empty converts from there.

| Space | Primaries | Curve | Use |
|---|---|---|---|
| ACEScg | AP1 | linear | The working space. Comp here. |
| ACES2065-1 | AP0 | linear | The ACES archive and exchange space. |
| ACEScct | AP1 | log | Grading, where a log curve feels even. |
| Linear Rec.709 (sRGB) | Rec.709 | linear | What most renderers call linear (Karma's `lin_rec709`). |
| sRGB Encoded Rec.709 (sRGB) | Rec.709 | sRGB | PNG, JPEG, the web, most monitors. |
| Gamma 2.4 Encoded Rec.709 | Rec.709 | power 2.4 | Rec.709 video on a Rec.1886 display. |

## The ideas {#ideas}

### Three numbers mean nothing on their own

An RGB triple says how much of three lights to mix, but not which lights,
which white, or how the numbers are stored. A colour space pins down all
three: its **primaries** (the exact red, green and blue, and the white
point) and its **curve** (linear, or bent to give the darks more of the
values, as sRGB and log curves do).

### What a conversion does

It undoes the source's curve, changes primaries with one 3 × 3 matrix
(adapting the white when the whites differ), and applies the destination's
curve. OCIO builds that chain from the config, so the same names give the
same numbers in ProtoStar, Nuke, Houdini and any other OCIO app.

### Why comp in a linear, wide space

Light adds in linear values: two lights are the sum of each. Blurs, merges
and grades then behave as optics do. ACEScg's primaries are wide enough to
hold almost every real colour without negative values, which keeps maths
like screen and keying stable.

### Why log is kept at full precision

Between GPU nodes ProtoStar stores images as half floats, which round
each value by a tiny, fixed share of itself: fine for linear values. A log
value is different: it is the exponent of the light, so a small rounding
of it becomes a much bigger change once it goes back to linear, about 12
times for ACEScct. So when ColourSpace converts into a log space (one the
config marks as log), it keeps that image at full precision until a
ColourSpace brings it back out, and the round trip loses nothing you
could see.

## In other apps {#aka}

Nuke: OCIOColorSpace (and Colorspace) · After Effects: OCIO effect · Fusion:
OCIO Colorspace · Houdini COPs: OCIO Transform

## Checked against {#checked}

Nuke 17.1v3's OCIOColorSpace with its bundled CG config: six colours, from
negative to 2.5, through twelve conversions between ACEScg and ACES2065-1,
ACEScct, linear Rec.709, sRGB and gamma 2.2 and 2.4 Rec.709, all 72 within
0.001% (`tests/nuke.json`, sampled by `tests/nuke_check.py`). The OCIO maths
itself matches PyOpenColorIO bit for bit (`protostar-color`).
