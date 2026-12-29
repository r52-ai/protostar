# LensDistortion

Straighten a plate for tracking and compositing. Restore its original lens
after the work is done. This is a manual radial model.

## Using it {#using}

1. Connect your plate and choose **Undistort**. Start with **Distortion K1**.
   For straight lines bowing outward try −0.1. For lines bowing inward
   try +0.1. Use **Edges K2** to fine-tune the corners.
2. Adjust **Lens centre** if the effect is uneven. Zero means the film
   centre. **Pixel aspect** at zero follows the input format.
3. Inspect **Valid area**. White means the filter has source pixels.
   Increase **Overscan** on the correction if useful pixels lie beyond
   the frame. Return to **Image** before compositing.
4. After compositing use **Redistort** with the same coefficients and
   centre. Keep the finishing overscan at zero to return to shot size.
   Compare the result against the original plate.
5. To share the warp choose **ST map**. Connect it to **Map** on STMap
   and the original image to **Source**. Use the default bottom-left
   origin, image edges and Red / Green. For interchange write a 32-bit
   float EXR in the working space with no view or LUT.

## The ideas {#ideas}

The model measures radius in units of half the aspect-corrected diagonal.
It maps a straight radius r to r × (1 + K1 × r² + K2 × r⁴). Undistort
looks up the recorded pixel. Redistort solves the same equation backwards.
Keep the coefficient signs. Beyond a fold the result is transparent.
A second filter pass can soften detail. Use the original plate for the
final background where possible.

## In other apps {#aka}

Lens correction, barrel distortion, pincushion, lens warp, UV export.

## Checked against {#checked}

Compare a labelled grid before and after both directions. Match a generated
ST map to the direct warp and inspect the valid area of both passes.
