# Track a moving screen

**The idea:** replace a display as it turns behind a passing column. All
41 frames are generated locally. The column also supplies a moving matte.

1. At 1001 view `Surface` and choose **Draw surface**. Click the outer
   corners of the teal screen clockwise from the top left. They are at
   (168, 124), (704, 124), (704, 424) and (168, 424).
2. **Step forward** and check the grid against the rim. **Track forward**
   through 1041. Scrub to 1021. The grid should remain on the screen while
   `Foreground` covers its centre. Look for the support reading to dip.
3. Choose `Artwork` under **Insert** and press **CornerPin**. Create a
   Merge with the new pin on A and `Background` on B. Add a second Merge
   with `Foreground` on A and the first Merge on B. Compare with `Plate`.
   In the finished shot the column should pass in front of NORTHBOUND.
4. For a different view, select `Surface` and click **Stabilize plate**.
   View the new CornerPin. The teal screen should stay at its initial pose
   while the background moves. Transparent edges are expected.

## Repair a frame

Pause on a frame, choose **Show plate** and drag a corner onto the edge
of the display. **Redraw here** replaces the four corners at that frame.
Track again from the correction. An export is independent, so create a
fresh CornerPin to use the new measurements.
