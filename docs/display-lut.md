# Using a display LUT

Use a display-ready `.cube` when you need the Viewer and a review export to
show the same look. ProtoStar converts the image to the LUT input space and
runs the cube **once**, in place of the normal view. The working image stays
scene-linear. A creative LUT that still needs a display transform needs a
different workflow.

## Set the look

1. Open the view menu at the top of the Viewer and choose **Load display LUT…**.
   Alternatively, click an empty area in the Graph and use **Comp → Display LUT**.
2. Pick a local `.cube`. The Viewer shows the filename. In Comp properties,
   select the **LUT input** specified by the LUT author. **Working** follows
   the comp working space. Select a named space to keep the input fixed.
3. Start with **Linear** interpolation. For a 3D cube, **Tetrahedral** is
   also available. Use the interpolation specified by the creator of the look.
4. In the Viewer menu, choose **Bypass LUT** to compare with your normal
   view. **Use display LUT** restores the look. Picking an ordinary view
   also bypasses the cube. Bypass affects this Viewer only.
5. Save the comp. It stores the path, input space and interpolation. The
   cube remains an external file. Keep it with the shot when moving machines.
   The Viewer starts with the saved LUT active when you reopen the comp.

Click the filename in Comp properties to replace it. **Clear** removes the
LUT from the comp. Undo restores the previous settings. A Write that needs a
LUT will ask you to select one again or turn **Bake LUT** off.

## Choose the delivery

| Goal | Write settings | Expected result |
| --- | --- | --- |
| Scene-linear master | EXR, automatic colour space, empty display and view | The working pixels stay in the EXR. |
| Review with the LUT | PNG, JPEG, H.264 or ProRes, **Bake LUT** on | The selected cube supplies the display pixels. |
| Review with the regular view | **Bake LUT** off | The Write follows its usual colour settings, even while you preview a LUT. |

For a baked MP4 review, choose **Review & Share**. In the Write node’s
**Colour** tab, clear any explicit output colour space and enable
**Bake LUT**. The footer shows the LUT filename. **YouTube SDR** uses its
own Rec.709 view and asks before turning off an active bake.

Check that **Display** matches the output encoding of the LUT. This
supplies the usual PNG or movie tags when supported. The cube file does not tell ProtoStar which tags to choose.

For a visual comparison, use the RGB view with neutral Viewer gain and gamma.
Viewer-only adjustments, guides and overlays stay out of the export. When
checking an already baked review, bypass the LUT to avoid applying it twice.

## Check a changed file

While active, the Viewer checks file size and modification time about every
750 ms. It discards its LUT passes after a detected change. Use **Reload LUT**
after replacing a file with the same size and timestamp. Reload also enables
the LUT. **LUT unavailable** opens the error details. Check the path, input
space and interpolation. Use **Bypass LUT** to keep working with the usual view.

Each new bake reads a fresh snapshot before writing. All frames in that job
use that snapshot. Start a new job to pick up a replacement. The first
implementation accepts regular `.cube` files up to 96 MiB. Initial parsing
and GPU setup happen on first use. Keep the file local for responsive review.

## Automate the same choices

The following example sets the entire colour block for a built-in ACEScg
comp. When editing an existing comp, preserve its config and working space.
A path can use a comp variable such as `@LOOKS` if it is already defined.

```json
{
  "cmd": "comp.set_settings",
  "colour": {
    "config": "builtin:aces-cg",
    "working": "ACEScg",
    "display_lut": {
      "path": "@LOOKS/review.cube",
      "input": "ACEScg",
      "interpolation": "linear"
    }
  }
}
```

An empty `input` follows the working space. The other interpolation value is
`tetrahedral`. Omit `display_lut` when replacing the colour block to remove
the look. For a review Write, set the non-animated boolean `bake_lut` to
`true` with `param.set`. Existing comps and Writes default to no LUT and no bake.
