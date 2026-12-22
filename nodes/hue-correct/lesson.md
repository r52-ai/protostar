# HueCorrect

Change one family of colours while keeping the rest of the shot in place.

## Using it {#using}

1. Connect the plate to HueCorrect. View its output and choose **Saturation**.
2. Click **Sample hue** and pick the green spill in the Viewer. Pick a coloured pixel, as grey has no useful hue.
3. Lower the selected point from 1 toward 0 by dragging or typing **Scale**. The pick is a preview until your first edit. On a neutral curve that edit adds guard points 30° to either side, where space permits. Add closer points at 1 to narrow the correction. Check the skin and hair.
4. Try **Hue shift** to rotate a colour or **Luminance** to change its brightness in stops. Compare with **D** and fade the effect with **Mix**.

## The ideas {#ideas}

The horizontal axis follows RGB hue in degrees. Red at 0° and 360° is
one colour. Each adjustment wraps smoothly across this boundary.
All three curves use the original hue. Rotation and saturation preserve
working-space luminance. One stop doubles the linear light. Near greys
are protected, alpha passes through and HDR values stay unclipped.
Use the mask input to limit the correction to a region. A hue selection
alone cannot distinguish two objects of the same colour.

## In other apps {#aka}

Look for Hue vs Hue, Hue vs Saturation and Hue vs Luma. This editor
adjusts colour in the working space, before any display LUT.

## Checked against {#checked}

Reference tests cover the red seam, neutrals, partial alpha, HDR colour,
masked adjustments and GPU agreement.
