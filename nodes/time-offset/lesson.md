# TimeOffset

To show source frame **1** at comp frame **1001**, type **1000**.
TimeOffset moves a whole input branch by a fixed number of frames.
A positive value moves action later. A negative value moves it earlier.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| Time offset | later by | Enter the destination frame minus the original frame. |

### Try it with a 120-frame movie

1. Use a comp running from **1001 to 1120**. Connect a Read of frames
   **1 to 120** to the **in** port of TimeOffset. Leave the Read unplaced.
   If it already has an offset or trim, use **Reset placement** on that Read
   before trying this method on its own.
2. Go to **1001** and select **TimeOffset**. At zero offset the requested
   frame is 1001. The clip ends before the shot starts. With **After** set
   to hold, **Holding frame 120** explains why the picture is still.
   Click **Align to shot** to set **+1000f**, or type **1000** in
   **Time offset** and press **Enter**. Typing works beyond the slider ends.
3. Keep TimeOffset selected and press **1** to put its output in Viewer 1.
   You can also click the eye on TimeOffset to use the current Viewer slot.
   Check the highlighted Viewer tab. Selecting a node for editing leaves the
   Viewer on its previous output.
4. Scrub to **1002**, **1060** and **1120**. Properties should show input
   **2**, **60** and **120**. The **+1000f** badge marks the shift.
5. Compare with the original. Select the Read and press **2** to assign it to
   Viewer 2. Click the numbered Viewer tabs to compare without reassigning
   them. With **After** set to hold, the unshifted Read stays on frame 120.

### Reading the timing map

Both rows use the comp timeline. Drag the ruler or edit **Comp** to move
the playhead. Click the information icon beside **Time offset** to see
the calculation at that frame.

- The cyan bar covers the part of the source that falls inside the shot.
  A vertical line joins the playhead to an available source frame.
- At **+1040f**, the first source frame lands at **1041**. At **1040**
  the Read requests frame 0. The **Before** setting decides whether to
  hold frame 1 or return black. Neither result gets a connector.
- **Align to shot** sets the offset to the shot start minus the source
  start. It leaves the Read, Viewer routing and comp range alone. Undo
  restores the prior offset.

The map uses the range of a directly connected, unplaced Read. If the
Read already has a placement, check its timing before adding another shift.
For an animated offset, the map shows the current request. **Set at playhead**
sets the shift at the current frame and preserves the other keys. Expressions
stay under your control.

### Which sign?

Choose one recognizable frame and decide where you want to see it.

```
offset = destination frame − original frame
```

- Frame 1 should appear at 1001. Enter **1000**.
- Frame 1001 should appear at 1. Enter **-1000**.
- An impact at 1060 should happen at 1055. Enter **-5**.

## The ideas {#ideas}

### What does the Viewer ask for?

The Viewer starts at the comp frame and works back toward the Read.
TimeOffset subtracts the offset for you.

```
input frame = comp frame − time offset
```

| Comp | Offset | Input requested | Read 1–120 with After set to hold |
|---|---|---|---|
| 1001 | 1000 | 1 | First picture |
| 1001 | 0 | 1001 | Holds 120 |
| 1001 | -1000 | 2001 | Holds 120 |
| 1060 | 1000 | 60 | Picture 60 |

### Do I need an expression?

Use a plain number for this shift. ProtoStar expressions use `frame`,
without an @ sign. Entering `=frame - 1000` would change the offset
every frame. At 1001 the offset would be 1. At 1060 it would be 60.
Both requests land on input 1000, so the movie appears frozen.

### If the image is still or transparent

- Check the active Viewer tab first. Viewing the Read bypasses TimeOffset.
- Check **Before** and **After** on the Read. Out-of-range requests can
  hold the nearest frame or return black.
- Check for a second shift. If a Read is placed at 1001 and you add
  another 1000 downstream, its start moves to 2001. A trimmed Read
  returns transparency outside its active range.

TimeOffset shifts footage, keys and other animation upstream of it.
Other branches connected to the same Read keep their original timing.
Use Read placement to trim a clip or TimeWarp to change playback speed.

## In other apps {#aka}

Nuke · TimeOffset
After Effects · Move a layer along the timeline
Fusion · Time Stretcher

## Checked against {#checked}

The tests in `crates/protostar-nodes/tests/time.rs` render numbered frames
to check the requested frame and clip range. No cross-application comparison
has been made.
