# Dissolve

## Using it {#using}

Connect the outgoing image to A and the incoming image to B. Key Mix from 0 to 1 for a crossfade. Leave B empty to fade a title to transparent. A matte limits the change to its white areas. Animate the matte edge for a wipe.

## The ideas {#ideas}

Halfway between two quarter-opacity images, opacity stays one quarter. Both colour and coverage are interpolated in the working space. Match the image layers before blending.

## In other apps {#aka}

Dissolve or Crossfade.

## Checked against {#checked}

The generated inputs and expected pixels in `nodes/dissolve/tests/cases.toml` can be run offline with the creator node tests.
