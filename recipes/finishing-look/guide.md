# Finishing look with a three-part glow

This recipe is for a shot whose comp is done and which now needs a look. It
balances the colour, sets contrast and saturation, then makes the bright
lights glow with three glows of different sizes added together. Four ready
looks, Aura, Soft, Hot and Anamorphic, set the glow; the grade stays yours.

Use it on night streets, signs, screens, sun on water, anything with real
highlights. On a flat, evenly lit shot leave the glow amounts at 0 and use
only the grade.

## Before you start {#before}

- **Are the highlights still there?** Sample a lamp. In a scene-linear
  shot it should read well above 1: 5, 20, more. If every lamp reads exactly
  1, the highlights were cut off earlier, and the glow will be weak and
  grey. Go back to the camera's own files if you can.
- **Is the comp finished?** A look goes on last. Glow over a bad edge makes
  it worse.
- **Judge it through the display's view,** not as raw linear values. The
  recipe's output stays scene-linear; the viewer and the Write node turn it
  into display colours. Don't add a display conversion before the glow.

## 1 · Balance the shot {#balance}

Balance multiplies red, green and blue, which in scene-linear is exactly
what a coloured filter on the lens, or a longer exposure, does. Use it to
make a grey look grey and to match the shot's brightness to its neighbours.

What to look at: something you know the colour of, such as a white shirt or
skin.

## 2 · Set the contrast {#grade}

Contrast pushes values away from a middle point, the pivot. In scene-linear
that feels wrong: the darks barely move and the lights run away, because
eyes judge light by ratios. So the recipe converts to **ACEScct**, a log
encoding in which equal steps look equal, sets the contrast there, and
converts back. The pivot, 0.4136, is mid grey (0.18) in ACEScct, so mid
grey stays where it is.

**Saturation** then moves colours away from or towards grey, and **Floor**
cuts off values below 0, which more contrast and saturation can both make
and which a glow would spread.

What to look at: the darkest parts of the picture you still want to see
into. Contrast of 1.1 to 1.3 is a lot already.

## 3 · Make the lights glow {#glow}

Light scatters inside a lens, in the air and in film, so a very bright
thing leaks light around itself. The leak is strong close by and reaches
far very faintly, and no single blur has that shape. Three added together
come close:

- **Core** is a tight glow that makes the light itself look hot.
- **Bloom** is the glow you notice.
- **Halo** is wide and faint and lifts the air around the light.

All three take their light from the graded picture, not from each other, so
a change to one doesn't feed the next.

**Threshold** is how bright something must be to glow. Lower it and more of
the picture joins in; too low, and everything turns to fog. **Halo RGB widths**
spreads red, green and blue by different amounts, which gives the halo a
coloured edge. **Aspect** widens the glow sideways, as an anamorphic lens
does, and **Tint** colours it.

What to look at: turn the halo off and on. If you can see the glow as a
shape of its own, it's too strong. Then look at the blacks beside a light:
they may lift, but shouldn't go grey all over the picture.

## What to check before you hand it off {#handoff}

The checks look for missing frames, negative and broken pixels, and a
picture washed out by glow. When they pass, still look at:

- **The shot playing.** A light that flickers makes its glow flicker over
  half the picture.
- **The shots on either side,** with the same look. A look is for a scene,
  not for one shot.
- **On the display it's meant for.** Glow in a dark room on a bright screen
  looks much stronger.

Hand off with the look you started from, the knobs you changed, and the view
you judged it through.
