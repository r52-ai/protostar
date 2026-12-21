# Noise

Noise makes smooth random clouds. On its own it is fog or smoke; used as a
mask it breaks up anything too even, such as a flat haze, a clean edge or a
light that should flicker.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| Type | kind | Soft clouds, or billowy lumps with dark creases. |
| Size | size | How big the largest lumps are, in pixels. |
| Octaves | octaves | How many layers are added, each finer than the last. |
| Roughness | gain | How strong the finer layers are. |
| Contrast | contrast | How far it swings from the middle. |
| Evolution | speed | How fast the pattern changes shape. 0 is still. |
| Dark colour, Bright colour | colour 0, colour 1 | The colours of the lowest and highest places, alpha included. |
| Translate | offset | Moves the pattern. Key it to make it drift. Under More. |
| Lacunarity | lacunarity | How much finer each layer is. Under More. |
| Seed | seed | Another pattern of the same kind. Under More. |

For fog: merge it over the plate with a low Mix, Evolution around 0.02 and a
slow keyed Translate. As a mask: set Dark colour's alpha to 0. For film grain
use [Grain](../grain/lesson.md), which has a film's own settings.

## The ideas {#ideas}

### Random, but smooth

A random number for every pixel is the snow of an old television. Nature is
random and smooth: a cloud's brightness here is close to its brightness just
beside. Ken Perlin's noise gets there by placing random **slopes** on a
grid and blending them in between. Size is the space between grid points.

### Octaves

One layer looks like soft blobs. Real clouds have big shapes, with smaller
ones on them, and smaller still on those. So the node adds layers, each
half the size and half as strong as the one before:

| Octave | Size | Strength |
|---|---|---|
| 1 | 200 px | 1 |
| 2 | 100 px | ½ |
| 3 | 50 px | ¼ |

Roughness sets the strength step and Lacunarity the size step. A layer finer
than two pixels can't be drawn, so it is left out.

### Soft or billowy

The noise swings above and below 0. Soft keeps that, around a middle grey.
Billowy flips what is below to above, which folds the pattern along every
line where it crossed 0. Those folds are the sharp creases between the puffs
of a smoke cloud.

### Changing over time

The noise has three dimensions and the image is one slice through it. Evolution
moves the slice, so shapes grow and melt rather than slide. The same frame
and seed always give the same image.

## In other apps {#aka}

Nuke: Noise · After Effects: Fractal Noise, Turbulent Noise · Fusion: Fast
Noise

## Checked against {#checked}

The noise itself is the one [Grain](../grain/lesson.md) checks against
Nuke's. The sum of the octaves isn't checked against another app, since each
app scatters and scales them its own way; its range, its repeatability and
its agreement between CPU and GPU are in
`crates/protostar-nodes/tests/generate.rs`.
