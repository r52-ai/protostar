# Erode

Erode moves a matte's edge. A positive size shrinks the matte, eating in
from every edge (an **erode**, or **choke**); a negative size grows it,
spreading out from every edge (a **dilate**, or **spread**). It is the
everyday tool for a matte that is a pixel too fat, leaving a fringe of
the old background around the subject, or a pixel too thin, cutting into
hair and fingers.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| Size | erode / dilate (choke / spread) | How far to move the edge, in pixels. Above 0 shrinks the matte, below 0 grows it, 0 leaves it alone. Fractions move it part of a pixel. |

Erode takes a matte and gives a matte: wire it after the Keyer's matte
output, or after anything else that makes one. It works on every channel
of every layer alike, so a matte stays the same in all four.

A typical key uses two: a hard, eroded matte for the solid core of the
subject, and a softer one for the edges. Erode the core by a pixel or two
so it never reaches the edge, and let the soft matte decide the edge
alone. Eroding and then dilating by the same size (or the other way round)
cleans up a matte: specks smaller than the size vanish, and small holes
fill, while big shapes keep their outline.

## The ideas {#ideas}

### The smallest value nearby

Eroding by one pixel sets each pixel to the smallest value in the 3 × 3
square around it. Anywhere a pixel touches the outside of the matte, the
outside wins, so the edge moves in by one pixel all round. Dilating takes
the largest value instead, and the edge moves out. A size of 2 looks over
a 5 × 5 square, and so on: a square of side `2n + 1`.

```
erode  1:  out = min of the 3 × 3 square
dilate 1:  out = max of the 3 × 3 square
```

Because the window is a square, corners stay square: dilating a dot gives
a square, not a circle. For a round grow, blur the matte and lift it with
a Grade instead.

### Part of a pixel

A size of 1.5 goes one pixel all the way, and the next pixel half way. The
ring of pixels just beyond the whole part counts at half strength: when
eroding, one of those pixels at value `v` counts as if it were `v` mixed
half way to white; when dilating, as `v` half way to black. The corners
of the ring count at a quarter, half in each direction.

```
erode:   out = min over the window of 1 − w × (1 − v)
dilate:  out = max over the window of w × v
w = 1 inside the whole size, the fraction in the ring beyond
    (the fraction × itself at the ring's corners)
```

So a fractional size moves a hard edge by part of a pixel, as a soft step,
and animating the size moves the edge smoothly rather than in jumps.

### The edge of the image

Past the edge of the matte's data window, its edge pixels repeat, as in
Nuke. Eroding a matte that fills the frame, such as a subject cut off by
the bottom of it, leaves it solid right to the frame's edge rather than
eating in from it. Dilating grows the data window by the size, rounded
up, so the spread isn't cut off at the old edge, but not past the frame
when it started inside it.

## In other apps {#aka}

Nuke: Erode (filter), with the filter on box; Erode (fast), which is
whole pixels only, and Dilate, both with the sign the other way round
(their positive size grows) · After Effects: Simple Choker, Matte Choker ·
Fusion: Erode/Dilate · DaVinci Resolve: Shrink/Grow in a key's Matte
Finesse

## Checked against {#checked}

Nuke 17.1's Erode (filter), with the box filter, sampled over 4096 pixels
(`tests/nuke.json`): 16 × 16 pixels of a grey pattern and of a box, at
sizes 0.3, 0.5, 1, 1.7, 2, −0.6, −1 and −2.4. The rule above matches
every one to 0.00001. Sampling it also showed the edge pixels repeating
past the data window, and the window growing by the size, rounded up
(ADR 0019). The cases in `tests/cases.toml` work through dots and edges
by hand.
