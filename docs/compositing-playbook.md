# Compositing playbook

How to take a shot from footage to a finished frame in ProtoStar, for an
agent or a person new to it. Each step says what to do, why, and how to see
that it worked.

## 1. Look before you build {#look}

Ask `footage.info` what each piece of footage holds: its frames, size, rate
and colour space. A movie's frames are numbered from 1. Read each with a Read, then look at it: `frame.sheet`
shows how a shot moves, `frame.thumbnail` one frame, `frame.stats` its
range. Set the comp's `format`, `fps` and `frames` from the main plate's with
`comp.set_settings`. Ask what the shot should feel like if nobody said.

## 2. Build the simplest comp that could work {#build}

`graph.build` adds many nodes in one call, connected by name:

```json
{"nodes": [
  {"name": "Plate",  "type": "read",  "params": {"path": "plate.####.exr"}},
  {"name": "Logo",   "type": "read",  "params": {"path": "logo.png"}},
  {"name": "Place",  "type": "transform", "inputs": {"in": "Logo"}, "params": {"scale": [0.5, 0.5]}},
  {"name": "Comp",   "type": "merge", "inputs": {"a": "Place", "b": "Plate"}},
  {"name": "Out",    "type": "write", "inputs": {"in": "Comp"}, "params": {"path": "out.####.exr"}}
]}
```

- `node.types` with `brief` lists what there is. `find` looks a type up by
  what another app calls it. `node.types` with `find` alone gives ranges.
- **Merge puts A over B.** A is the foreground, B the background.
- Positions are in pixels from the top left, y down.
- Name nodes for their job, such as SkyGlow, so the artist can read the graph.
- If a recipe fits the shot (`recipe.list`), start from it.

## 3. Keep the rules of light {#light}

- **Colours are scene-linear light.** Mid grey is 0.18, not 0.5. Doubling a
  value is one stop brighter.
- **Merge wants premultiplied colour**: colour already multiplied by alpha.
  Dark or bright fringes usually mean it was multiplied twice or not at all.
- **Grade unpremultiplied colour**, then premultiply again.
- Keep one long line of B from the plate to the Write. Branches join it as A.

## 4. Make it belong {#belong}

A cut-out look comes from mismatches. Compare the element with the plate
and fix these in order:

1. **Black level and white level** (Grade). Nothing in the element should be
   blacker than the plate's blacks at that distance.
2. **Colour of the light** (Grade's gain).
3. **Sharpness** (Defocus or Blur). Match the softness of things at the same
   distance, usually 1 to 3 pixels.
4. **Edges**: a soft matte, a little LightWrap against a bright background.
5. **Grain**, last: add it to what has none.
6. **Shadow or contact**, when the element touches something.

## 5. Look, measure, change one thing {#check}

After every change look at the result, and at the edges close up: give
`frame.thumbnail` a larger `size`. Use `frame.sheet` for the whole range,
since a setting that suits one frame can fail on another. `frame.sample`
compares the element with the plate in numbers. Don't call a shot done
until the first, middle and last frames have been looked at.

## 6. Hand it over {#handoff}

Save the comp and render its Write with `render.range`: an `.mp4` path gives
a movie to show, `####.exr` frames to work on. Tell the artist
what you built, which three or four settings to try first and what each
does, and what still isn't right. The graph is the deliverable as much as
the frames: the artist will take it from there.
