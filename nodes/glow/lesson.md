# Glow

Glow makes light spill out of the bright parts of an image: headlights, neon,
sun on chrome. It picks what glows, blurs it and adds it back. One Glow node
makes one band of light, and the glows you admire in films are usually three
of them, a tight one, a middle one and a wide one.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| Size | size | How far the light spreads, in pixels. |
| Gain | gain | How strong it is. |
| Threshold | threshold | Only what is brighter than this glows. 0 lets everything glow. |
| Knee | soft knee | How gradually the glow starts around the threshold. |
| Falloff | falloff | The shape: 0 stays close, 1 has a long faint tail. |
| Operation | combine | Add, as light does, or Screen, which is gentler on bright areas. |
| Tint mix, Tint | tint | Colours the glow: 0 keeps the colours of the light. |
| RGB widths | widths | Red, green and blue spreading by different amounts, for a coloured fringe. |
| Exposure | exposure | More gain, in stops. Under More. |
| Aspect | stretch | Wider than it is high, as anamorphic lenses flare. Under More. |
| Key | threshold looks at | The strongest channel, or brightness. Under More. |
| View | view | The result, the light alone, or what passes the threshold. Under More. |
| Source layer | emitter layer | The layer that glows, such as an emission pass. Under More. |

| Input | What it's for |
|---|---|
| in | The image the light is added to. |
| emitter | What glows, when it isn't the image itself. Optional. |

To chain three Glows, connect the image before them to every `emitter`.
Otherwise the second Glow spreads the first one's light again. Set the
threshold with View on What glows, then switch back. Alpha never changes.

## The ideas {#ideas}

### Why lights glow

No lens is perfect. A little of the light passing through scatters off its
glass, its dust and the film or sensor behind it, and lands beside where it
should. It happens to all light, in proportion, but a dark wall's scatter is
too faint to see. A lamp a thousand times brighter scatters a thousand times
more, and you see a halo.

So glow only looks right on an image that still knows how bright its lights
are, a scene-linear one, where a headlight is 50 and paper is 1. Once values
are cut off at 1 for a screen, the lamp and the paper glow alike.

### Picking what glows

Below the threshold nothing glows. Above it, a pixel glows by the part that
is over. A hard switch there would flicker as grain carries pixels back and
forth over it, so the soft knee bends the start into a curve:

```
below threshold − knee     nothing
in between                 (level − threshold + knee)² / (4 × knee)
above threshold + knee     level − threshold
```

### Two blurs make one band

One gaussian blur falls away too suddenly to look like light. Real scatter
has a bright middle and a long tail. So a band is two gaussians, one 0.64
times the size and one 1.48 times, mixed by Falloff.

A single band still looks like a fog of one size. Stacking three, each
about four to seven times wider than the last and fainter, comes much
closer to how light scatters in a lens, and lets you set the core and the
halo apart.

### Adding light

Light adds. Where the glow falls on something bright, the two sum, and the
highlight goes on rising past 1. Screen holds sums below 1 down, which suits
an image already made for a screen.

## In other apps {#aka}

Nuke: Glow, r52Glow · After Effects: Glow, Optical Glow · Fusion: Glow, Soft
Glow · Resolve: Glow · Unreal, Unity and Blender: Bloom

## Checked against {#checked}

r52Glow in Nuke Indie 17.1v3: its three example passes on a real frame,
sampled at 144 points each (`tests/aura_nuke_samples.txt`,
`crates/protostar-nodes/tests/glow.rs`), within 0.001. The gizmo's own
blurs were set to their full quality for it.
