# Sitting in the light

**The idea:** a person cut out of one shot and put over another looks pasted on,
however clean the cut is. Five small steps make the two belong together.

The viewer shows the finished comp in slot 1 and the plain cutout in slot 2.
Switch between them. Nothing about the cut itself changes.

## What each part does

1. **Focus** (`FarAway`). The camera is focused on the person, so the city
   behind is soft. Two things equally sharp look equally close.
2. **Colour** (`MatchColour`). The light is warm and behind the person. So
   their front is darker than it was, and warmer.
3. **Softness** (`MatchSoftness`). No lens draws an edge as sharp as a cut.
4. **Light from behind** (`LightAround`). Bright sky spills round the edge of
   whatever stands in front of it. Felt more than seen.
5. **Grain** (`Comp`), last, over everything, so one camera seems to have
   shot it all.

The order matters. Match the person before the merge, where you can change
them alone. Wrap and grain go after it, where the whole picture is.

## Try it

- Turn the steps off one at a time, and see which you miss most.
- Set `LightAround`'s Intensity to 4. That is the look of too much.
- Make the sky blue in `Sky`, then find the `MatchColour` that fits it.
- Replace the person: key a shot, by hand or with an AI keyer, and connect it
  to `MatchColour` and to `Cutout`'s A.
