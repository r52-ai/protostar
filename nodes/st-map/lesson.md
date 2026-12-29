# STMap

Use a coordinate image to place pixels from another image. Each map pixel
tells the node where to look in the source.

## Using it {#using}

1. Connect the footage to **Source** and the coordinate image to **Map**.
   For an imported map, open a separate Read, enable **Raw data** and use
   a 32-bit float EXR. Avoid grading or applying a LUT to coordinates.
2. Choose **Map layer** and the pair of channels holding horizontal and
   vertical positions. A LensDistortion ST map uses **Red / Green**.
3. Start with **Bottom left** and **Image edges**. Try **Top left** for
   an upside-down result. If a map addresses the first and last pixel
   centres with zero and one, choose **Pixel centres**.
4. Turn off **Use map alpha** if the file carries unused black alpha.
   A map with no alpha is fully valid. With Blue / Alpha, alpha carries
   the second coordinate. Select **Bicubic** for a sharper image or
   **Nearest** for discrete values.

## The ideas {#ideas}

The map supplies the output format and data window. Source supplies the
image layers. Coordinates can reach overscan. Outside the source window
pixels are transparent. Image edges puts the first horizontal pixel centre
at 0.5 divided by the source width. To test the setup, feed the Map input
an ST map from a LensDistortion with both coefficients at zero.

## In other apps {#aka}

ST map, texture coordinates, UV remap, lens map, distortion pass.

## Checked against {#checked}

Compare an identity map to the original at all four corners, then compare
a nonzero lens map with a direct LensDistortion at the same settings.
