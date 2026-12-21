# Roto

Roto draws a matte by hand: closed shapes made of curves, filled with
white, their edges as sharp or as soft as you set. Where a key can't
reach, roto does: a garbage matte that throws away rigs, stands and the
edges of the screen, a hold-out for something in front of the subject,
or a whole matte drawn frame by frame when there is no screen at all.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| Shapes | shapes | The closed curves the matte is drawn from, as many as you need on one Roto. Each has its own feather, opacity and Invert shape. |

Each shape has:

| Field | Industry term | What it does |
|---|---|---|
| points | control points | The corners and curve points, in pixels from the top left. `[x, y]` is a sharp corner; `[x, y, in_x, in_y, out_x, out_y]` adds tangents for a curve. |
| feather | feather | Softens the whole edge: positive grows a soft edge outward, negative inward, in pixels. |
| feather_points | feather point offsets | Moves single points' feather out or in, for an edge soft in one place only. |
| feather_type | feather falloff type | How the soft edge fades: `linear`, `smooth0`, `smooth1` or `smooth`. |
| falloff | feather falloff | Bends the fade: above 1 fades sooner, below 1 holds on longer. |
| opacity | opacity | How solid the shape is, 0 to 1. |
| invert | invert | **Invert shape**: fills outside this shape instead of inside, before the shapes join. |
| enabled | visible | Off, the shape draws nothing. |

| Input | What it takes |
|---|---|
| In | Optional: any image, to give the matte its size. Without it the matte is the comp's size. |

Select the Roto and show the plate in the viewer. A new Roto is ready to
draw on: click to place points, or drag to curve them. Click the first
point, or press Enter, to close the shape. Backspace takes the last point
back and Esc drops the shape. A garbage matte needs only a few corner
points well outside the subject.

Once a shape is closed, drag its points, or drag its outline to move all of
it. A click on the empty picture starts nothing.

### Round a corner or soften an edge

Select a square point. Shift-click to select more. The viewer shows
**Round**, **Smooth** and **Corner**. You can also right-click a point or
open **More** on a narrow viewer.

- **Round** replaces a sharp corner between straight sides with two points
  and a curved segment. It trims a quarter of the shorter side from both
  edges. Drag the round ends of the handles to refine the bend. Undo restores
  the original corner.
- **Smooth** keeps the point in place and gives it two aligned Bézier handles.
  Drag a circle to change the curve. Alt-drag one circle to move it independently.
  **Corner** removes the handles from the selected points.
- To shape the curve directly, drag while placing a new point, or Alt-drag
  from an existing square to pull out both handles.

**Feather** softens the whole shape. Try 12 px and look for the dashed
boundary. Positive values soften outward, negative inward. **Falloff** changes
the fade. For local softness, Ctrl-drag a square and then drag the white
diamond. Right-click it and choose **Put the feather back** to reset the
local adjustment. The overall Feather stays in place.

Round, Smooth, Corner and the local feather reset affect every shape key
on the selected outline. Handle drags, local feather drags and the Feather
value follow the current frame's keying rules. If a corner already has a
curve at one key, adjust its handles instead of rounding it again.

### More than one shape

Press **+ Add shape** for each one more, above the picture or in
Properties. Two lamps, or a person and what they carry, can each have a
shape on the same Roto, and one wire takes them all to a mask.

Properties lists the shapes. Click one there, or its outline in the
picture, to edit it: only that one shows its points. The box beside a name
turns the shape on or off, and a double-click renames it. Under the list are
the picked shape's Opacity, Feather and Falloff, **Invert shape** and
**Delete shape**. With Properties hidden, **More** above the picture has the
same settings.

### Use the matte

The Roto draws nothing on the picture by itself. Connect its square output
to a **mask** input: the effect then reaches only where the matte is white.
Properties says so until the matte is connected.

To keep the effect off the shapes and let it reach everything else, press
**Add Invert Alpha** in Properties and connect the new node's output to the
mask. See [InvertAlpha](../invert-alpha/lesson.md).

### Over time

**Auto key** is on at first: drawing sets a key at that frame, and moving
the shape at another frame sets one there. So go to a frame where the
shape no longer fits, move it, and go on; between keys every point moves
smoothly. The keys are the diamonds under the frame numbers, and Shift+←
and Shift+→ go from one to the next. With Auto key off, a shape with no
keys stays the same at every frame.

A key holds the whole list of shapes, so **Key shapes** keys all of them
together. A shape you add is put at every key there is, and the others stay
as they were; move it at another frame and it gets a key there. Opacity,
Feather and Falloff are set at the frame you are on. A shape's name, whether
it is on, Invert shape and its number of points are the same at every key.

Keys whose shapes don't match hold until the next key. Only `param.set` can
make such keys; the app leaves them alone and says so when a change would
have to reach them all.

## The ideas {#ideas}

### Curves from points

Each piece of a shape runs from one point to the next as a cubic Bezier
curve, pulled by the first point's out tangent and the next point's in
tangent. With no tangents the piece is a straight line; with tangents
along the line between the points it is still straight. A circle is four
points with tangents 0.552 of its radius long.

### Edges

A shape's edge rarely falls on a pixel boundary. Each pixel takes the
share of its area the shape covers, so an edge a third of the way into a
pixel leaves it at two thirds. That keeps edges smooth without blurring
them.

### Feather

The feather is a second curve, the shape's own moved outward or inward.
Between the two curves the matte fades from 1 on the inner curve to 0 on
the outer, evenly across:

```
a = core + (1 − core) × curve(ramp)^falloff
```

`core` is the share of the pixel inside both curves; `ramp` is how far
the pixel's centre lies across the band. At a sharp corner, moving the
edges outward opens a gap, which is closed with a straight bevel; moving
them inward they cross, and are cut where they meet. Feather points move
the second curve at single points, so the fade can be wide in one place
and hard in another.

### Many shapes

Shapes combine as Nuke's do: each adds what the others leave,
`out + a − out × a`. Two half-solid shapes overlapping make three
quarters, not one.

### Inverting one shape, or all of them

**Invert shape** fills outside one shape before the shapes join. Take two
shapes side by side. Invert both, and the first fills the second's inside
while the second fills the first's: the matte is white everywhere, with no
holes. [InvertAlpha](../invert-alpha/lesson.md) after the Roto inverts the
joined matte instead: white everywhere but the two shapes.

Inverting one shape of several doesn't cut it out of the others either, for
the same reason: shapes only add. To cut a hole, draw it in its own Roto and
take it away with [MatteOp](../matte-op/lesson.md)'s Subtract.

### The output

The matte fills all four channels of `rgba`, as every matte does, ready
for CopyMatte, MatteOp or a mask input.

## In other apps {#aka}

Nuke: Roto, RotoPaint · After Effects: masks drawn on a layer, with Mask
Feather · Fusion: Polygon and BSpline masks · DaVinci Resolve: curve
Power Windows on the Color page, and Fusion's masks

## Checked against {#checked}

Nuke 17.1's Roto, drawing the same 14 cases in a 64 × 64 format and
reading every pixel back (`tests/nuke.json`). Straight edges match: a
square, with feathers outward and inward, an L-shape's inside corner,
Nuke's four feather types and falloffs, opacity, invert and two shapes
overlapping, all to 0.001 or better, and a slanted edge to 0.003. On a
circle the edge differs by 0.017 a pixel on average (0.09 at most) and
the area by 0.3%; with a feather, by 0.004 on average. Three places
differ more, and are recorded rather than copied:

- A sharp corner falling inside a pixel: Nuke gives the smaller of the
  two edges' shares (0.6), this node the area (0.42).
- The outer edge of a feather where a curve turns tightest: up to 0.08.
- The thin end of a single point's feather: up to 0.09.

The cases in `tests/cases.toml` work through squares by hand.
