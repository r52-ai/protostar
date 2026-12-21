# Crop

## Using it {#using}

Set **Black outside** and drag the centre to place the box. Pull a corner to change its size. Hold Shift to keep its proportions. Use **Restrict data window** to reduce EXR storage or **Resize canvas** to make a smaller output. Return to Black outside to adjust the handles.

## The ideas {#ideas}

Position is measured from the input centre. An edge falls on a pixel boundary. Resize moves the top left of the box to pixel zero. A crop never stretches the picture. Use Reformat for scaling.

## In other apps {#aka}

Crop or Region of Interest.

## Checked against {#checked}

The generated inputs and expected pixels in `nodes/crop/tests/cases.toml` can be run offline with the creator node tests.
