# Tracker2D

Try **File → Open an example → Track a moving sign**. Select **Follow**.
Follow a detail across frames. The image passes through unchanged. Export
the measured motion when you want to move a graphic or steady the plate.

## Using it {#using}

1. Connect a plate to Tracker2D, select it and press **1**. Pause on a
   sharp frame. Click **Add point**, then click a corner in the Viewer.
   Avoid smooth areas and repeated windows.
2. The inner square encloses the **pattern**. The outer square includes
   the **search** distance. Set Search radius just above the largest move
   you expect in one frame. Check one step before a long run.
3. Track forward to Out or backward to In. The match score compares the
   patch with the starting feature. Low scores or competing matches stop
   the run. Choose **Fix frame**, move the hollow markers onto the features
   and track again.
4. Set the reference on the frame where you aligned your insert.
   Export a match move for the insert or a stabilization for the plate.
   Exports are independent animation keys. Repeat the export after edits.
5. One enabled point gives translation. Two or more also fit rotation and
   uniform scale. Match move needs an insert aligned on the reference.
   For CornerPin place four points clockwise from top left. Choose an
   existing Roto to animate a fresh copy of the reference shapes.

## The ideas {#ideas}

A corner changes in two directions. A straight edge can slide along
itself and still look the same. A patch of sky can match almost anywhere.
The tracker compares brightness patterns after removing their average
and normalizing contrast. Score measures similarity, not the chance of
a correct answer. Inspect the trail around motion blur and occlusion.

## In other apps {#aka}

Nuke Tracker · After Effects Track Motion · Fusion Tracker

## Checked against {#checked}

Generated translating features, contrast changes, missing detail and
forward and backward searches exercise the matching code. The app tests
check Viewer placement, analysis, correction, export and Undo.
