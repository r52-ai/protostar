# Spreading pixels

In a real lens, light doesn't stay where it landed. It spreads, and eyes
expect that. Three nodes do it, each for its own reason.

## The ideas {#ideas}

### Blur: an even smear {#blur}

[Blur](../../nodes/blur/lesson.md) averages each pixel with its neighbours.
It softens shadows, mattes and things that must match a soft plate. It
doesn't look like a lens.

### Defocus: a lens out of focus {#defocus}

Out of focus, each point of light becomes a **disc**, not a smudge. So a
street lamp turns into a clean bright circle. Use
[Defocus](../../nodes/defocus/lesson.md) for anything that should look
photographed.

It works only on linear light. A lamp of 20 stays bright when it is spread
over a hundred pixels. A lamp cut off at 1 turns to grey mush.

### Glow: light that spills {#glow}

![A sign that is bright but lights nothing](before.jpg)
![With glow, the light reaches the wall](after.jpg)

Very bright things leak a little light around themselves, in the lens and in
the air. [Glow](../../nodes/glow/lesson.md) takes the light above a
**Threshold**, spreads it and adds it back.

- **Threshold** says what is bright enough to glow. Set it first.
- **Size** says how far the light reaches.
- **Gain** says how much there is.

Too much glow is the most common beginner's mistake. Turn it up until you
notice it, then take half away.

## Try it {#try}

The neon sign lights nothing. Raise the Gain of `SignGlow` to about 1, until
the wall near the letters catches some light. The wall further off should
stay dark.

Then try Size at 10 and at 150. Small looks like haze on the glass. Large
looks like fog. Put it back to 45.

## In other apps {#aka}

Nuke: Blur, Defocus and ZDefocus, Glow · After Effects: Gaussian Blur, Camera
Lens Blur, Glow · Fusion: Blur, Defocus, Soft Glow

## Check yourself {#check}

- **Distant lights should be out of focus. Blur or Defocus?** Defocus. Blur
  would make them smudges.
- **The whole picture glows. Which setting is wrong?** Threshold is too low,
  so ordinary surfaces count as bright.

## For developers {#dev}

A blur of a big size is done on a smaller picture. How, and how close it
comes, is in [Glow](../../nodes/glow/lesson.md#ideas).
