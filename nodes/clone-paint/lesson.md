# ClonePaint

Remove a blemish, marker or wire by borrowing nearby texture.

## Using it {#using}

1. Connect the plate to **in** and view the ClonePaint node. For a moving
   shot use **Clone Paint** under **Export motion** on a completed Tracker2D
   or PlanarTracker. This copies the measured motion into the paint node.
2. Choose **Pick source** and click clean texture. **Alt-click** picks a
   new source directly. Click once to stamp or drag across the defect.
   Release to apply one stroke. Escape cancels a stroke in progress.
3. Use **Current** to sample every frame, or **Hold** to borrow one clean
   frame while the rest of the plate continues moving. The optional
   **Clean** input takes a separate image of the same format.
4. Set **Lifetime** to **Frame**, **All** or **Range** before painting.
   Each stroke remembers its own settings. Toggle a stroke to compare,
   or remove it independently. Undo restores a removed stroke.
5. Use the node mask to protect passing objects. Choose **Invert mask**
   if white marks the region to protect. Inspect the result at full size.

## The ideas {#ideas}

The source cross follows the tracked surface as you scrub. During a stroke it
moves with the brush. A stroke always samples the original image, so it
cannot smear its own output. Newer strokes composite over older ones.
A tracked stroke follows the original feature or plane only inside its
measured span. A held sample also follows this motion back to its chosen
frame. After changing a track, export a new paint node.

## In other apps {#aka}

Clone stamp, paint, cleanup, wire removal, retouch.

## Checked against {#checked}

Compare a repair to the clean plate at its centre. Check the first and
last frames of its lifetime and scrub across a moving surface.
