# Mattes

A **matte** is a black and white picture that says what to keep. White
stays, black goes, grey is in between. Every cutout rests on one, and people
judge the cutout by its edge.

## The ideas {#ideas}

### Where mattes come from {#sources}

- **A render** brings its own, in alpha.
- **Cryptomatte** holds one for each object in a render. You click what you
  want. See [Cryptomatte](../../nodes/cryptomatte/lesson.md).
- **A drawing**: [Roto](../../nodes/roto/lesson.md) is a shape you draw and
  move over time, and Shape is a simple one.
- **AI tools** cut out people and green screens well. Bring in what they
  make as a picture, and use it like any other matte.
- **A key** makes one from a colour. See [Keyer](../../nodes/keyer/lesson.md).

Wherever it came from, the work after that is the same.

### The edge is the work {#edge}

![Filmed on a bright wall](footage.jpg)
![The matte is 5 pixels too big: a bright rim](rim.jpg)
![Shrunk and softened](clean.jpg)

A matte a little too big brings some of the old background along. You see it
as a bright or dark rim.

[Erode](../../nodes/erode/lesson.md) shrinks a matte by a number of pixels.
Go just past the rim and stop: too much and hair and fingers go too.

### Soft, as the camera saw it {#soft}

No camera draws an edge one pixel wide.
[EdgeBlur](../../nodes/edge-blur/lesson.md) softens only the edge of a matte
and leaves the inside solid. One to three pixels is usual. Look at other
edges in the plate, and match them.

### Check it on its own {#look}

Look at the matte by itself, as black and white. A person should be solid
white, with no grey holes. The background should be solid black. Grey where
you don't expect it is a ghost waiting to appear.

## Try it {#try}

The person has a bright rim from the wall they were filmed on. Raise the Size
of `Shrink` until it is gone: the matte is 5 pixels too big, so 6 does it.
Then give `Soften` a Size of 2.

## In other apps {#aka}

Nuke: Erode, EdgeBlur, FilterErode · After Effects: Simple Choker, Refine
Soft Matte, and a track matte to use it · Fusion: Erode/Dilate, Matte Control

## Check yourself {#check}

- **Why shrink before softening?** Softening first spreads the old wall
  further in, so you would have to shrink more.
- **The rim shows only in dark parts of the new scene. Is it fixed?** No. It
  is hiding. Check it over black and over white.

## For developers {#dev}

[CopyMatte](../../nodes/copy-matte/lesson.md) puts a matte into a picture's
alpha and multiplies the colour by it.
