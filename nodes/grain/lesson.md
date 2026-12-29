# Grain

Grain adds film grain: a fine, random texture, different in red, green
and blue and on every frame. Film footage has grain and computer images
don't, so a CG element or a clean keyed plate laid into a filmed shot
looks too smooth and floats on top of it. Grain matches the element to
the shot's texture.

## Using it {#using}

### Match a plate

Select the Grain on the repair and show the original plate or a composite
in the Viewer. Pause, choose **Sample Viewer**, then click a flat, opaque
area at similar brightness to the repair. The square measures 128 × 128
full-resolution pixels. Hold Shift for 64 × 64. Escape cancels the pick.

Compare **Plate** and **Proposed**. Both show the grain with equal gain.
Click **Apply match** to set Amount to 1, Irregularity to 0.6, Intensity
to zero and use the measured Size, Black and Shared grain. Undo restores
all six settings. Seed, Through alpha, Minimum, mask and mix stay as set.
A keyed or linked setting blocks replacement. Clear sample dismisses
the comparison. The applied settings stay with the comp.

One sample measures a constant level of grain at one exposure. Adjust
Black and Intensity for a broader range. Detailed patterns, compression
and sharpening can all mislead a single-frame estimate. Check playback
at full size. Try **File → Open an example → Match grain on a repair**.

| Setting | Also called | What it does |
|---|---|---|
| Amount | grain amount | How strong the grain is overall: 0 none, 1 as the settings below give it. |
| Size | size | How big the grain is in red, green and blue, in pixels. |
| Shared grain | RGB grain correlation | 0 keeps independent colour patterns. 1 uses a common texture at each channel's own strength. |
| Irregularity | irregularity | How uneven the grain is. At 0 a faint grid can show; higher hides it. |
| Intensity | intensity | How much grain each channel takes, in proportion to its brightness. |
| Black | black | Grain added everywhere, even in black, on top of Intensity's. |
| Minimum | minimum | The lowest a channel may go, so grain can't push black below it. |
| Seed | seed | Change it to give two Grains with the same settings different patterns. |
| Through alpha | apply only through alpha | Add grain only where the image has alpha, in proportion to it. |

Grain goes on the element before it is merged into the shot, so it has
grain where it is solid and none where it is transparent; that is what
Through alpha does. Match it by eye against the shot's own grain, one
channel at a time: view red alone, set its size and intensity until the
two look alike, then green and blue. Blue usually has the biggest and
strongest grain, as on film. The defaults are Nuke's, a medium-speed
Kodak stock.

## The ideas {#ideas}

### Noise

The grain is Perlin noise: smooth random hills and dips over the image,
about Size pixels across. Two layers are added, the second twice as fine
and half as strong, which gives the clumps film grain has; at a size of 2
pixels or less only one layer is used, as a finer one would be smaller
than a pixel.

Noise is made on a grid, which can show. Irregularity turns the noise
space by up to 45 degrees, so the grid runs at an angle through the image
and no longer lines up with its pixels.

### Each channel, each frame

Red, green and blue each read the noise at a different depth, so they get
different patterns, and the depth moves on by one each frame, so the
pattern changes completely every frame while each frame's grain is still
smooth. The seed moves the depths too:

```
depth = frame + k × seed + irregularity / 2        k = 1, 2, 3 for r, g, b
```

The same frame and seed always give the same grain, whatever part of the
image is drawn and on any machine.

With Shared grain above zero, a weighted sum of all three fields
contributes to each channel. The weights preserve the expected variance
for independent fields of similar strength. Frame and Seed still
determine the texture.

### How much

Film grain shows more in the bright parts of the image, so the grain is
in proportion to the value, plus Black's share everywhere:

```
out = max(minimum, c + amount × noise × (c × intensity + black))
out = c + (out − c) × alpha                  with Through alpha
```

## In other apps {#aka}

Nuke: Grain (Grain2), ScannedGrain · After Effects: Add Grain · Fusion:
Film Grain · DaVinci Resolve: Film Grain (Resolve FX)

## Checked against {#checked}

Nuke 17.1's Grain gizmo, its graph read from `Grain2.gizmo` and sampled
(`tests/nuke.json`). Nuke's noise is Perlin's improved noise: given the
gradients Nuke's noise has at a cell's corners, Perlin's formula gives
Nuke's value inside it, to 0.00001, in 24 cells. Grain's formula with
Nuke's own noise in it gives the gizmo's pixels to 0.0001, at the default
settings, with Black and Minimum, and at alpha 0.5. Which gradient each
grid point gets comes from a table, and Nuke's is Foundry's own, so this
node uses Perlin's published table instead: the pattern differs from
Nuke's, as a different seed's would. The grain itself matches: for each of
Nuke's six Kodak presets, over 96 × 96 pixels, each channel's grain is as
strong as Nuke's within 4% and as coarse, its neighbouring pixels as
alike to 0.06. The cases in `tests/cases.toml` check what must leave the
image alone.
