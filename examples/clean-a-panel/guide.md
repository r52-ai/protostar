# Clean a moving panel

**The idea:** remove a red marker from a moving service panel. The bright top left
corner is already marked for tracking. The shot contains 41 generated
frames at 960 × 540 and needs no external files.

1. Select **Follow**, click **Track forward**, then click **Ref 1001**.
   Under **Export motion** click **Clone Paint**. The new ClonePaint
   opens in the Viewer with a copy of all 41 poses.
2. Leave **Sample** on **Current** and **Lifetime** on **All**. Choose
   **Pick source** and click bare teal metal about four marker widths
   to the left of the red dot. At 1001 try (496, 292).
3. Click the marker centre (592, 292) once. Scrub to 1021, then 1039.
   Compare Viewer 1 with Viewer 2. The repair follows the panel while
   the lettering and trim stay intact. Toggle the stroke to compare.
4. Undo the stamp and try a different source. The marker disappears
   at 1040. Go to 1041, choose **Hold**, then pick the clean metal at
   (752, 252). Scrub back to 1001. The source cross follows the panel
   back to the red dot. Set **Lifetime** to **Range**, 1001 through
   1039, and stamp the dot. Only the repair samples the held frame.

A stroke takes its own copy of the brush settings. Select a stroke to
remove it, jump to the frame where it was drawn or load its brush again.
For an object that turns in perspective, use **Clone Paint** on a tracked
PlanarTracker instead.
