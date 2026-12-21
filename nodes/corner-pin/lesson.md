# CornerPin

CornerPin puts an image's four corners wherever you say, as if it were a card
turned in space. It is how a picture goes onto a phone, a television or a sign.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| Top left, Top right, Bottom right, Bottom left | to1 to to4 | Where each corner goes, in pixels from the frame's top left. |
| Solid | fill alpha | Treats the image as solid. For footage with no alpha. |

To replace a screen: look at the plate, and drag each corner in the viewer
onto the screen's corner. Drag inside to move all four; Shift locks a move
across or up. Then Merge it over the plate. Turn Solid on for a
JPEG or a screen recording.

Set the corners a pixel or two outside the screen, then cut the result with a
Roto of the screen's edge. Real screens have round corners and glass in front:
keep the plate's reflections by adding them back with a Merge set to screen.

## The ideas {#ideas}

### Perspective is one rule

A flat card in space can look like any four-sided shape with no dents. Four
corners fix every other point, because straight lines stay straight. Things
far away get smaller, so the middle of the card is not the middle of the shape
on screen. Two Transforms can't do this: they keep parallel lines parallel.

### Making things smaller

A 1920-pixel recording on a phone 200 pixels wide has nine pixels to fit in
each one. Picking one of the nine makes edges crawl when the shot moves.
CornerPin averages several reads for each pixel instead.

### Match the softness

A recording is sharper than the phone it sits on. Blur it a little until it
matches the plate's own edges, then match the black level with a Grade.

## In other apps {#aka}

Nuke: CornerPin2D · After Effects: Corner Pin · Fusion: Corner Positioner

## Checked against {#checked}

Cases worked by hand in `tests/cases.toml`, and a perspective case in
`crates/protostar-nodes/tests/generate.rs`. It isn't checked against Nuke yet;
Nuke's filters are sharper than this node's blend of four pixels.
