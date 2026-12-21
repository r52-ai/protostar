# Constant

Constant fills the frame with one colour. Use it as a background to judge a
key against, as a tint to merge through a matte, or as a grey card.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| Colour | colour | The colour of every pixel, alpha included. |

The image is the size of the comp. Put a [Reformat](../reformat/lesson.md)
after it for another size.

## The ideas {#ideas}

### 18% grey

The default colour is 0.18 in each channel. A surface that reflects 18% of
the light falling on it looks halfway between black and white to the eye, so
photographers set exposure from a grey card, and it is the middle that
scene-linear images are built around. On screen it shows as a medium grey,
though 0.18 sounds dark: the eye sees ratios of light, and 0.18 is about two
and a half stops below 1.

### Working space numbers

The numbers are amounts of light in the comp's working space. The same red
typed into a paint program is a different red there, since its numbers are
encoded for a screen. Pick colours by eye in the viewer rather than by
copying numbers.

### Checking a key

Edges that look clean over black can hide a bright fringe, and the other way
round. Flip a Constant under the keyed image between dark, mid grey and a
strong colour, and the edges have nowhere to hide.

## In other apps {#aka}

Nuke: Constant · After Effects: Solid · Fusion: Background

## Checked against {#checked}

Not checked against another app: one colour, read back in
`crates/protostar-nodes/tests/generate.rs`.
