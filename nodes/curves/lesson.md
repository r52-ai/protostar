# Curves

Curves maps **input** brightness on the horizontal axis to **output**
brightness on the vertical axis. A point above the diagonal brightens that
part of the image. A point below it darkens it.

## Using it {#using}

1. Connect a Ramp or a Read to Curves and press **1** to view the result.
2. Choose **RGB**. Click the graph near the centre, then set **Input** to
   0.5 and **Output** to 0.65. Midtones brighten while black and white stay put.
3. Choose **Blue** and lower the middle of the curve to warm the image.
   The RGB curve runs first. Each colour curve receives that result.
4. Compare with **D** to bypass. Use **Mix** to reduce the strength or
   connect a mask to localize the correction.

Click an existing point to select it. Drag to move it, or enter exact
**Input** and **Output** values. Dragging either end moves it vertically.
To change where the curve starts or ends, edit its **Input** value.

Use the arrows to step through the points. **Add** splits the widest
interval. **Remove** deletes the selected point when three or more remain.
A dot marks each edited channel. **Reset** restores just the selected
channel. Each drag is one undo step.

Use **0–1** for a close look at the usual range, **HDR** for −1 to 4 or
**Fit points** for the full set of points. These choices change the view
of the graph only. Animate **Mix** to fade a correction in or out.
The points themselves are static.

## The ideas {#ideas}

**Smooth** rounds the transitions while keeping each segment between its
endpoint values. **Linear** connects points with straight lines.

**Outside** controls values beyond the first and last points of an edited
curve. **Keep offset** carries the end correction into the shadows and
highlights, **Extend slope** continues the last segment's slope and
**Hold ends** returns the nearest endpoint output. Unchanged diagonals
always pass through, including values below zero and above one.

For example, set the last point to (1, 0.75) and leave the first at
(0, 0). At input 2, **Keep offset** gives 1.75, **Extend slope** gives
1.5 and **Hold ends** gives 0.75.

Curves changes the scene-linear image before the display LUT. Alpha stays
unchanged. For a cutout, add Premult with **Mode** set to **Divide** before
Curves and another Premult set to **Multiply** after it to protect soft
edges. Use MatteGrade to change the matte.

## In other apps {#aka}

Look for a master or composite RGB curve and individual colour curves.
This graph shows colour values. The Curves view in the timeline shows
how animated parameters change over time.

## Checked against {#checked}

The reference tests use hand-calculated output values, a ramp and
fractional alpha. The GPU tests compare the result with the CPU for
both interpolation modes and a masked grade. The command test checks
the correction after saving and reopening a comp.
