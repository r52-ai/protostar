# Moving pixels

Moving a picture sounds simple. But a picture is a grid of samples, and once
you scale or turn it, the samples no longer land on the grid. What happens
next decides whether it stays sharp.

## The ideas {#ideas}

### Translate, scale, rotate, around a pivot {#transform}

![A poster, as big as the whole picture](before.jpg)
![Scaled to 40% and moved into the frame](after.jpg)

[Transform](../../nodes/transform/lesson.md) does all of them. **Translate**
moves, in pixels: right is positive, down is positive. **Scale** 1 is full
size, 0.5 is half. Scaling and turning happen around the **Pivot**, which
starts at the middle of the picture.

Work in this order: size it, turn it, then place it.

### Pixels are made again {#resampling}

Move a picture by half a pixel and every new pixel falls between two old
ones. Its value has to be worked out from its neighbours. The **Filter** says
how. Cubic is a good default. Sharper filters keep more detail, and can draw
a faint bright or dark line beside a hard edge.

### Every move costs a little {#softening}

Each Transform makes the pixels again, so each softens the picture slightly.
Two in a row soften twice. Where you can, do it all in one Transform.

Scaling up can't bring detail back. If a small thing must end up big, start
from a bigger picture.

### Corners, when it isn't flat to you {#corner-pin}

A screen seen at an angle isn't a rectangle any more. For that, drag the four
corners with [CornerPin](../../nodes/corner-pin/lesson.md).

## Try it {#try}

The poster covers the whole wall. Hang it in the frame with `Move`. Scale it
to 0.4, then set Translate to 180 across and -60 down. Minus means up.

## In other apps {#aka}

After Effects: a layer's Position, Scale, Rotation and Anchor Point, which is
the pivot. Its scale is in percent. Nuke: Transform, where up is positive.
Fusion: Transform, with positions from 0 to 1 across the picture.

## Check yourself {#check}

- **You scale to 0.4 and then back up to 1 in another node. Is it the same
  picture?** No. The detail was thrown away at 0.4.
- **Why does a poster turned by 1 degree look softer?** Nearly every pixel
  now falls between old ones.

## For developers {#dev}

The sampling, and how it was checked against Nuke, is in
[Transform](../../nodes/transform/lesson.md#ideas).
