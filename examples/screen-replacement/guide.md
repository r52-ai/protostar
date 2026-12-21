# A screen replacement

**The idea:** four corners put a flat picture into a room, and the glass in
front of it sells it.

The viewer shows the finished comp in slot 1 and the plate in slot 2.

## What each part does

1. **The plate.** A tablet, switched off, on a table. Dark is the best way to
   shoot a screen you will replace: its reflections are there to keep.
2. **The recording.** What plays, at full size and flat. It moves, and knows
   nothing of the room.
3. **Pin and match.** `PinScreen` puts its corners on the glass, just inside
   the tablet's edge. `Soften` takes it down to the plate's sharpness. `Match`
   lowers its white and lifts its black: a black screen in a lit room isn't
   black.
4. **The glass.** A soft band of the room's light. `OnGlass` keeps it inside
   the screen, and *screen* adds it as light adds, without going past white.
   Last, a little glow, because a lit screen lights what is near it.

## Try it

- Turn off `AddGlare`, then `Match`. Each one you lose makes it look more
  stuck on.
- Move `PinScreen`'s bottom right corner by 20 pixels. Perspective is easy to
  see when it is wrong.
- Replace `Picture` with a Read of a screen recording.
- If the camera moves, key the four corners: a key on the first and last
  frame, then one in the middle where it slips most.
