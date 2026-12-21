# CG over a plate

This recipe puts a rendered object into footage shot with a camera. A
render comes out cleaner, sharper and blacker than any footage, and lit by
lights that only roughly match the day. The recipe closes those gaps one at
a time: it lines up the frames, balances the render's lights, changes the
colour of one object if you ask, matches focus and blacks, lays the
render's shadow on the ground, puts the two together and adds grain.

Use it for a car, a creature, a prop or a building rendered with its parts
kept apart as layers. The render's movement must already match the
camera's: that is matchmoving, done before rendering, and no comp fixes it.

## Before you start {#before}

Look at what the renderer gave you. A multi-layer EXR holds the finished
picture, the **beauty**, in its `rgba` layer, and beside it the passes, also
called AOVs, it was made from. This recipe uses:

- **Light groups:** the picture lit by one light at a time. Light adds up,
  so key, fill and rim together make the beauty.
- **Depth:** how far away each pixel is.
- **Shadow:** where the object's shadow falls on the ground.
- **Cryptomatte:** which object each pixel belongs to.

The first pass finds the layers by looking for `key`, `fill`, `rim`,
`depth` and `shadow` in their names. If yours are called something else,
type the names into the layer knobs.

**If a pass is missing,** disable what uses it. Without light groups,
disable all six nodes of stage 2: the beauty goes through unchanged.
Without a Cryptomatte, disable ObjectColour. Without depth, disable Focus.
Without a shadow, disable ShadowOnPlate.

The render must be **premultiplied**, its colour already multiplied by its
alpha, as nearly every renderer writes it.

## 1 · Line up the frames {#timing}

Renders are often numbered from 1, and plates from 1001 or wherever the
camera was. TimeOffset plays the render later, so its first frame meets the
plate's first. The first pass works it out from both files' frames.

What to look at: the first and last frames. If the render belongs in the
middle of the shot, set the number by hand.

## 2 · Balance the lights {#relight}

Each light group is multiplied by its own colour, and the three are added up
again. Because light adds, this gives exactly the picture the renderer would
have made with those lights, without rendering again.

Decide where the sun is in the plate and how strong it is beside the sky.
**Key light** is the sun, **Fill light** the sky's light in the shadows,
**Rim light** the one from behind. Judge the ratio between them first, then
the colours: on a sunny day the key is warmer and the fill bluer.

What to look at: something in the plate like your object. How bright is its
lit side beside its shaded side? Match that. If the render has lights in no
group, the sum is darker than the beauty: compare the two with every light
at 1.

## 3 · Change one object {#object}

A Cryptomatte stores, for every pixel, which objects are in it and how much
of it each covers, so it gives a clean matte for any of them, soft edges
included. Type names into **Object to change**, separated by commas, with
`*` for any text: `wheel_*` is all the wheels. **Object colour** then
multiplies just those.

Multiplying is safe on a premultiplied image: an edge pixel stays in
proportion to its alpha. That is why this stage needs no Premult.

What to look at: view PickObject's matte on its own to check the names.

## 4 · Match the focus {#focus}

The render is sharp at every distance; the lens wasn't. Defocus turns each
point into a disc that grows with its distance from the **Focal plane**.
Sample the depth layer on the part that should be sharp and type that
number; then raise **Defocus** until a distant part of the render is as soft
as the plate at the same distance.

It is done here, on the render alone, because the plate already has its
focus. Defocus starts at 0.

What to look at: the render's edges beside plate edges at the same depth.

## 5 · Match the blacks {#blacks}

Nothing in a photograph is truly black. Air, haze and the lens put a
little light everywhere, so a render's black, which is 0, looks like a
hole. **Black level** raises the render's 0 to the plate's darkest value and
leaves its white alone. The first pass measures the plate.

Raising blacks is an addition, and adding to a premultiplied image would
brighten its empty pixels too. So the stage first divides by alpha, grades,
then multiplies by alpha again. Whenever a correction does more than
multiply, do it between a divide and a multiply.

What to look at: raise the viewer's exposure, so that only the darks are
visible. The render should have no hole blacker than the plate.

## 6 · Lay the shadow down {#shadow}

Without a shadow, an object floats. The shadow layer becomes a matte, and the plate is darkened through it. The render's shadow is drawn behind the
object too, so no bright line shows where the two meet.

**Shadow density** says how far towards black the shadow goes. A real one is
never black, since the sky still lights it.

What to look at: a shadow already in the plate. Match how dark it is, and
how soft its edge is.

## 7 · Put it over the plate {#comp}

Merge set to over puts the render on top: where its alpha is 1 the render
shows, where it is 0.4 the plate comes through by 0.6. The render's alpha,
focus included, also goes out as the recipe's matte, for the grain and for
anything you do afterwards.

What to look at: the edges. A dark line means the render was multiplied by
its alpha twice; a bright one, not at all.

## 8 · Match the grain {#grain}

The plate brings its own grain; the render has none. Grain is added through
the matte, so only the render gets it. The first pass sets the amount from
the plate's noise.

What to look at: a flat part of the render beside a flat part of the
plate, at 100% and playing.

## What to check before you hand it off {#handoff}

The checks look for frames that either side lacks, a render that isn't in
the picture, broken and negative pixels, blacks that don't match and grain
that doesn't. When they pass, still look at:

- **Contact:** where the object touches the ground. This is what eyes go to
  first.
- **The light's direction:** the render's highlights and shadow against the
  plate's.
- **What should be in front:** a lamp post in the plate that the object
  drives behind needs a roto; this recipe puts the render on top of
  everything.
- **Reflections:** a shiny object should show the place it stands in.

Hand off with the knob values you changed and why, the layers you used, any
check that fails, and anything the plate needs that the render can't give.
