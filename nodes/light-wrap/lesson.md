# LightWrap

LightWrap lets light from the background spill over the edge of the
subject, as real light does. Someone standing in front of a bright window
has a rim of that light around them; a keyed subject merged over a bright
plate has a hard, clean edge instead, and looks cut out. LightWrap puts
the rim back.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| Intensity | amount | How bright the wrapped light is. 0 adds nothing. |
| Diffuse | spread | How far the light reaches into the subject, in pixels. |
| FG blur | edge width | How wide a band inside the edge takes the light before it spreads, in pixels. |
| BG blur | background blur | Softens the background first, so its detail doesn't show on the subject. |
| Luminance wrap | bright parts only | Wrap only the background's bright parts, more of the brighter. On by default. |
| Luma tolerance | threshold | With Luminance wrap, how bright the background must be to wrap at all. |
| Saturation | saturation | The light's colour: 0 grey, 1 the background's own. |
| Enable glow | glow outside | Let the light spread outside the matte too, so the edge seems to glow. |
| Wrap only | generate wrap only | Output the light alone, to grade it and add it back with a Merge plus. |

| Input | What it takes |
|---|---|
| In | The comp: the subject already merged over the background. |
| Matte | The subject's matte, the one CopyMatte used. |
| Background | The plate behind the subject, before the merge. |

LightWrap comes right after the Merge in a key: the comp into **In**, the
finished matte into **Matte**, the background plate into **Background**.
Diffuse and Intensity work together. Start with a small spread to see what
comes through, set the amount, then widen the spread and adjust the
amount again. Subtle is usually right: the wrap should be felt more than
seen.

## The ideas {#ideas}

### The inside edge

The light falls on a band just inside the subject's edge. LightWrap finds
it by blurring the matte a little and keeping what the blur lost:

```
e = a × (1 − blur(a, edge width))
```

Deep inside the subject the blur changes nothing, so `e` is 0; at the
edge it is highest; outside the subject `a` is 0. A wider edge width gives
a wider band.

### The light that spills

Not all of the background spills: a bright sky does, a dark wall barely.
With Luminance wrap, each background pixel counts by its brightness,
from 0 at the threshold to all of it at 1:

```
k = clamp((luma − threshold) / (1 − threshold), 0, 1)
L = blur(background × k, background blur)
```

The light on the band is spread into the subject by a wide blur, made as
bright as Intensity says, and kept inside the matte:

```
wrap = blur(L × e, spread) × amount × a
out  = in + wrap
```

Only the colour changes; the comp's alpha stays as it was.

### Why after the merge

Nuke's LightWrap goes on the foreground before the merge. Because the
wrap lies inside the matte and `over` adds the foreground's colour as it
is, adding it after the merge gives the same pixels, and the comp stays
one line.

### The edges of the frame

Each blur repeats its image's edge pixels past its data window, as Nuke
does, so a bright plate that fills the frame wraps evenly right up to the
frame's edge.

## In other apps {#aka}

Nuke: LightWrap · After Effects: no built-in effect; a blurred copy of
the background, masked to the subject's inside edge, in Add mode, or a
plug-in · Fusion and DaVinci Resolve: built the same way from a Blur, a
mask and a Merge, often as a macro

## Checked against {#checked}

Nuke 17.1's LightWrap gizmo, its graph read from `LightWrap.gizmo` and
sampled over 4608 pixels in all four channels (`tests/nuke.json`): a soft
disc over a background running above 1, with the default settings, with
every blur, threshold, saturation and amount changed, with Bright parts
only off, with Enable glow, and with the wrap added rather than alone.
Luma is Rec. 709's there; the node uses the working space's, as Despill
does. Every case matches to 0.00001 but one: a spread of 25, where
Nuke's Blur shrinks the image for speed (its quality, 15) and this blur
doesn't. A Blur at quality 1000 matches this one exactly, so that is the
only difference, under 2%. The cases in `tests/cases.toml` work through
constant images by hand.
