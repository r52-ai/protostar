# Track a moving sign

**The idea:** one point on the sign gives you the movement to attach a title
or steady the shot. The generated plate has 41 frames. There are no media files.

1. At frame 1001 select `Follow` and click **Add point**. Click the outer
   top left corner of the cyan rim, near X 240 and Y 232.
2. Click **Step forward**. The point should move about 8 pixels right and
   4 pixels up. Click **Track forward** to reach 1041. Scrub the result.
   The corner travels 320 pixels right and finishes at its starting height.
3. Click **Stabilize plate**, select the new Transform and press **1**.
   Play the shot. The sign should stay still while the background moves.
4. For a match move, select `Follow`, choose `Title` as the insert and click
   **Match move**. Connect the resulting Transform to Merge A and `Plate`
   to Merge B. View the Merge. The title should ride with the sign.
5. For a moving matte, select `Mask` in the Roto menu on `Follow` and click
   **Track Roto copy**. Inspect the new shape keys. The original stays put.

## Try a correction

Use **Show plate**. At 1021 drag the marker onto the corner, then
**Track back** to 1001. An automatic match has a score. A hand correction
says **Manual** and provides a new pattern for the next run. Undo once
to undo the run. Undo again to undo the correction.

For CornerPin, add four points clockwise from the top left, all on the
same frame. Track them together. Choose a full-frame graphic as the insert
and click **CornerPin**. The graphic fills the tracked quadrilateral.
