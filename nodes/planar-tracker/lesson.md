# PlanarTracker

Use this to replace a moving screen or hold a painted sign steady.

## Using it {#using}

1. View **PlanarTracker** and pause on a sharp frame. Connect the plate to
   **in**. For a passing hand, connect its animated matte to **exclude**.
   White alpha tells the tracker to ignore that area.
2. Choose **Draw surface**. Click top left, top right, bottom right and
   bottom left around a textured plane. Drag a handle to adjust a corner.
3. **Step forward** once and inspect the grid. Use **Track forward** or
   **Track back**. Support shows how much of the starting texture still
   agrees with one plane. If tracking stops, check the last good frame.
   Choose **Fix frame**, drag the outline and adjust its corners, then resume.
4. Pick a full-frame graphic under **Insert** and click **CornerPin**.
   Merge it over the shot. Put the foreground back above the insert in the
   composite. The exclusion input affects analysis only.
5. For cleanup choose **Stabilize plate**. This makes a second CornerPin
   that brings the plane back to the reference pose. Check the outer edges.
   Both CornerPin exports use independent editable keys.
6. To repair the moving surface directly, choose **Clone Paint** under
   **Export motion**. Pick a source on the same plane, then paint the
   defect. The stroke follows the measured perspective. Protect passing
   objects with the paint node's mask. Export again after a correction.

## The ideas {#ideas}

A screen changes shape as the camera moves. Its four corners can be blank.
The tracker compares many small patches inside the outline and keeps the
ones that agree about perspective. It needs detail spread across one flat
surface. Reflections, repeated stripes or an empty green screen can defeat it.
Try a fresh reference or track two sections when the appearance changes.

## In other apps {#aka}

Planar tracking, surface tracking, screen replacement, perspective stabilization.

## Checked against {#checked}

The generated moving screen changes perspective while a foreground object
crosses it. Compare the grid against its rim at the start, middle and end.
