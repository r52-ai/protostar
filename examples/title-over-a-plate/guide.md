# A title over a plate

**The idea:** a comp is layers, one over the next, and the last one has to be
read.

The viewer shows the finished comp in slot 1 and the bare plate in slot 2.
Switch between them to see what was added.

## What each part does

1. **The plate.** A sky, a sun and two hills, each put over the last with a
   Merge. `AddSun` uses *plus*, because the sun is light: light adds. The hills
   use *over*, because they are things: things hide what is behind them.
2. **The shade.** A soft, dark ellipse between the plate and the words. Turn
   `Shade` off and on. The words are easier to read with it, and you don't
   notice it when it is there.
3. **The words.** White-ish, not white. Their alpha has two keys, so they fade
   in; the second line starts 16 frames after the first.

## Try it

- Change the words in `Title`, and its Tracking.
- Set `AddSun` to *over*. The sun loses its glow on the sky.
- Set the Shade's alpha to 0.9. Now you can see the trick, so it is too much.
- Replace the plate: add a Read of your own footage and connect it to
  `AddShade`'s B.
