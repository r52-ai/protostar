# Green or blue screen key

This recipe takes a subject shot in front of a green or blue screen and
puts it over a new background. It removes the screen's colour from the
subject, pulls a matte (the black and white image that says what is
subject and what is screen), cleans and softens that matte, cuts the
subject out with it, puts it over the background, wraps a little of the
background's light round its edges, and adds grain so the two look shot
by the same camera.

Use it for people, props and anything else shot on a screen. It is not
for footage without a screen: that needs a roto or a different key.

## Before you start {#before}

A good screen is evenly lit, saturated (strongly green or blue, not
pastel) and well away from the subject, so little of its colour bounces
onto them. Look at the plate before you key it:

- **How even is it?** A screen that is brighter in the middle and darker
  at the edges keys cleanly in the middle and leaves grey at the edges.
  Clip black cleans that up, at a small cost to soft edges.
- **What else is on it?** Tracking markers, stands, the screen's own
  edges and the studio beyond. A key can't remove what isn't screen
  coloured: draw a rough Roto around the subject, invert it, and plug it
  into the Garbage matte slot.
- **Does the screen show through the subject?** Draw a second Roto
  just inside the affected area and connect it to Holdout matte.
  The larger coverage wins. Garbage is applied last and still cuts
  away anything covered by both masks.
- **What colour is the subject?** Green clothes on a green screen key
  away. Yellows and some greys lean towards green and key a little thin;
  Clip white makes them solid again.

The recipe's first pass measures the plate and sets the Screen colour,
Clip black and Grain match for you. Check them, then adjust.

## 1 · Remove the spill {#despill}

Light bounces off the screen onto the subject, tinting hair, skin and
the edges of clothes green. That is **spill**. Despill holds the screen's
channel at or below the average of the other two: green can't be greener
than the average of red and blue. What it takes away it adds back as
grey, so the subject keeps its brightness.

What to look at: skin and hair should look natural, not magenta, and
clothes should keep their own colour. Olive, khaki and yellow are a
little greener than the average of red and blue, so they count as spill
and turn brown. Set **Spill limit** to the stronger of the other two: it
takes out the least, and leaves them alone. If skin still looks wrong,
the Screen colour is likely wrong.

## 2 · Pull the matte {#matte}

The Keyer compares each pixel with the screen colour: how much less does
it lean to green than the screen does? The screen gives 0, the subject
1, and soft edges, hair and motion blur fall in between. Then:

- **Clip black** turns the dim, grey parts of the screen to 0. Raise it
  until the screen is clean; going further thins hair.
- **Clip white** turns the subject's nearly solid parts to 1. Lower it
  until the core is solid; going further hardens edges.
- **The garbage matte** takes away what isn't screen and isn't subject.
- **Choke** shrinks (positive) or grows (negative) the matte by pixels,
  to lose a dark or bright line round the subject.
- **Edge softness** blurs the matte's edges only, never the solid core
  or the clean screen, so the edge sits into the background.

What to look at: view the matte output on its own. The core should be
white all through, the screen black all over, and the edges soft but
not haloed.

## 3 · Put it over the background {#comp}

The despilled plate is multiplied by the matte (premultiplied), so
where the matte is 0.4 the subject gives 40% of its colour, and Merge
set to over lets the background through by the rest. Light wrap then
adds a little of the background's bright parts just inside the
subject's edge, as light from behind would spill round a real subject.

What to look at: the edges against bright and dark parts of the
background. A dark line means choke a little; a bright line, grow. A see-
through part of the subject, such as a veil or motion blur, keeps some of
the despilled screen's grey in it: if it looks dull, a little more
Clip black or a lighter despill helps.

## 4 · Match the grain {#grain}

Every camera adds grain, and a clean background under a grainy subject,
or the other way round, gives the comp away. Grain adds grain to the
whole result; Grain match sets how much. The first pass sets it from the
difference between the plate's noise and the background's.

What to look at: a flat area of the subject beside a flat area of the
background, at 100% and playing. They should crawl alike.

## What to check before you hand it off {#handoff}

The checks measure the core for holes, the screen for bits left behind,
the edges for chatter between frames, green left on the subject,
negative and broken pixels, and whether the grain matches. When they
pass, still look at:

- **The whole range, not five frames.** The checks sample frames; a
  fast move or a lighting change between them can still go wrong.
- **Fine detail:** hair, motion blur and anything see-through.
- **Edges against the brightest and darkest parts of the background.**
- **What the garbage matte covers,** as the subject moves.

Hand off with the knob values you changed and why, any check that
fails and what you tried, and anything you looked at that the checks
don't measure.
