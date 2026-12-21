# Keyer

Keyer cuts a subject out of a green or blue screen. For every pixel it asks
how much the plate leans towards the screen's colour, compared with the
screen itself, and turns the answer into a matte: 0 where you see screen, 1
where you see the subject, and in between at soft edges, hair and motion
blur. It gives two things: `out`, the subject with the screen taken out of
its colour, ready to go over a background, and `matte`, the matte on its
own, for nodes that shape it further.

## Using it {#using}

Select **Sample screen**, then click a well-lit, even part of the source.
Escape cancels. Use **Source**, **Matte**, **White** and **Result** to
compare the original, coverage, edges over white and the cutout over black.
Switch to the Merge to review the final background. With a clean plate
connected, compare **Clean** and choose the correct screen channel.

The green-screen recipe has optional Garbage and Holdout matte inputs.
White on Garbage removes detail. White on Holdout restores coverage.
Where the two overlap, Garbage wins.

| Setting | Also called | What it does |
|---|---|---|
| Screen colour | screen colour | The colour of the screen. Pick it from an even, well-lit part of it. |
| Screen type | screen | Green or blue. Left on From the screen colour, the Keyer looks at which is stronger. |
| Red weight | red weight | How much red counts against the screen. Lower it if red or orange edges look dark or see-through. |
| Blue or green weight | blue/green weight | The same for the remaining colour: blue on a green screen, green on a blue one. |
| Screen subtraction | subtract the screen | On by default: takes the screen's colour out of the edges, which also removes most spill. Off, the plate is simply multiplied by the matte. |
| Clip black | clip black | Matte values at or below it become 0. Raise it until the screen is clean. |
| Clip white | clip white | Matte values at or above it become 1. Lower it until the core is solid. |

Connect a **clean plate**, a frame of the same screen with nothing in front
of it, to the second input and it takes the place of the screen colour,
pixel by pixel. A real screen is never one colour: it is brighter in the
middle, darker at the edges and creased where the cloth folds. Against a
clean plate each pixel is compared with its own bit of screen, so the key
holds across all of that. Choose **Green** or **Blue** to match the clean
plate. **From the screen colour** chooses the channel from the stored
swatch even with a clean plate connected. This keeps the selected channel
consistent across a shot.

In Properties, switching between Green and Blue changes the starter
swatch to match. A custom sample stays yours. If the sample cannot key
that channel, resample a well-lit part of the screen. Clip black and
Clip white adjust the keyed colour with the matte so cleared pixels
leave the background unchanged.

Wire **out** into a Merge over your background. Wire **matte** into the
nodes that clean up a matte: a MatteOp to add a garbage matte, an Erode to
choke it, an EdgeBlur to soften it, then a CopyMatte to put it back on the
despilled plate. A common setup is two Keyers on the same plate: a hard one
for the solid core of the subject, and a soft one for the edges.

## The ideas {#ideas}

### Colour difference

A green screen is green because its green is well above its red and blue.
Skin, hair and clothes rarely are. So the Keyer measures how far each pixel
leans to green, its green less a share of its red and blue:

```
lean = g − red weight × r − other weight × b
```

The screen leans a long way; a grey shirt not at all. The matte is how much
less the pixel leans than the screen does:

```
matte = 1 − lean(pixel) / lean(screen)
```

On the screen the two are equal and the matte is 0. Off it, the pixel leans
less and the matte rises towards 1; anything that doesn't lean to green at
all, or leans away from it, is solid. A blue screen swaps the roles of
green and blue. This is the **colour difference** key, the method of Nuke's
IBK and of keyers since the photochemical days of film.

The weights decide how much red and blue count. At 0.5 each, a pixel must
lean to green by more than the average of its red and blue to start
becoming see-through. Lowering a weight lets more of that colour stay solid:
if the edge of a red jacket keys too far, lower the red weight.

### Taking the screen out of the edges

At a soft edge the camera saw part subject and part screen. Multiplying the
plate by the matte would keep that green tint. **Screen subtraction** takes
away the screen's share instead:

```
colour = plate − screen × (1 − matte)
```

What is left is the subject's own contribution, already multiplied by its
matte. Compositors call that **premultiplied**: put it over a background
with a Merge set to over, and the background shows through by exactly the
amount the screen did. Most green spill goes with it, because spill is the
screen's colour where it shouldn't be. Values below 0, where the screen was
brighter than the guess, are held at 0.

### Keeping what is brighter than the screen

Hair lit from behind, a glint on a glass, or a light in shot can be bright
and still lean to green, and the difference alone would key it away. So the
matte is never less than the brightness (**luma**,
`0.2125 r + 0.7154 g + 0.0721 b`, Rec. 709's weights as Nuke rounds them)
of what screen subtraction left. A pixel
that kept a lot of light after the screen was taken out stays as solid as
that light is bright.

### Why the screen colour matters

Every matte value is a ratio against the screen. Pick the screen colour too
dark and parts of the real screen lean further than it, and the background
comes out solid in patches. Pick it too bright and soft edges go thin. Pick
from a clean, middle-brightness area, or better, give the Keyer a clean
plate.

### Clip black and clip white

No screen is perfect. Where it is lit a little less than the colour you
picked, it keys to a little above 0, and noise speckles it; inside the
subject, noise and a colour that leans slightly to green leave the matte a
little below 1. **Clip black** and **Clip white** clean both up:

```
matte = (matte − clip black) / (clip white − clip black), held to 0..1
```

Look at the matte, raise Clip black until the screen is black all over,
then lower Clip white until the subject is white all through. Each costs
something: clip black thins soft edges and hair, and clip white hardens
them, so go no further than the screen and the core need. At 0 and 1 they
change nothing. If they have to go far, the screen colour is likely wrong,
or the screen needs a clean plate.

### Two outputs

`out` has every layer of the plate, with `rgba` replaced by the keyed colour
and the matte as its alpha. `matte` is the matte alone, in all four channels
of `rgba`, so whatever channel a node's mask reads, it gets the matte.

## In other apps {#aka}

Nuke: IBKGizmo with IBKColour · Nuke and After Effects: Keylight ·
Nuke: Primatte · Premiere Pro: Ultra Key · DaVinci Resolve: Delta Keyer and
3D Keyer · Fusion: Ultra Keyer

## Checked against {#checked}

Nuke Indie 17.1v3's IBKGizmo (IBKGizmoV3): 171 pixels, 19 plate colours
through nine sets of settings (green and blue screens, a picked colour and
a clean plate, four pairs of weights, screen subtraction on and off), every
channel within 0.001% (`tests/nuke.json`, sampled by `tests/nuke_check.py`).
IBKGizmo's luminance match, autolevels and background controls aren't part
of the Keyer and aren't checked. Clip black and Clip white aren't IBK's
(Nuke users clamp IBK's alpha with a Grade after it); at 0 and 1 they
change nothing, and the cases check what they do. Shot 1's generated
plate keys cleanly with them through the CLI
(`crates/protostar-cli/tests/shot1.rs`). IBKColour, which builds a clean plate from
the screen itself, isn't built yet; a shot clean plate or a picked colour
stands in for it.
