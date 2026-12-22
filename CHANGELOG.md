# ProtoStar changelog

## Unreleased · M2 colour tools

### Native display LUTs

- **Comp and Viewer.** Load a display-ready `.cube` from the view menu or
  Comp properties. Choose a named input space or follow the working space.
  Linear interpolation supports 1D and 3D cubes. Tetrahedral applies to 3D
  cubes. The display LUT replaces the ordinary view and leaves the graph's
  working pixels alone. [Follow the workflow](docs/display-lut.md).
- **Comparison and recovery.** Bypass the LUT in the Viewer, switch views or
  reload the file. Changes to the path, input and interpolation save with the
  comp and support undo. A missing or invalid cube shows a warning. File size
  or modification time changes refresh the preview. Use **Reload LUT** if
  both are unchanged. LUT-only edits can reuse scene-linear playback frames.
- **Write.** The new **Bake LUT** switch defaults off. Enable it separately
  on each PNG, JPEG, H.264 or ProRes Write. The render summary names the
  active cube. A job keeps one snapshot across its frame range. A missing
  LUT, EXR bake, explicit output space or simultaneous YouTube SDR transform
  stops a bake before output. Preflight protects the LUT, including aliases.
- **Compatibility.** Older comps open with the previous colour behaviour.
  Scripts can set `colour.display_lut` through `comp.set_settings` and the
  Write boolean `bake_lut` through `param.set`. The comp references an
  external file. This first version supports one display-ready cube per comp.
- **Verification.** Windows checks covered CPU and GPU processing, Viewer
  bypass, save and reopen, missing and replaced files, and linear EXR preservation.
  An optional comparison test uses a locally supplied OCIO view and cube.
- **Roadmap.** [See M2 through M7](docs/roadmap.md) for colour, tracking,
  integrations, camera solving and the proposed projection and deep tools.

## 2026-12-21 · M1 Creator source preview

[Source revision 765f2fa](https://github.com/r52-ai/protostar/commit/765f2fabb275fcf2326e8ef161b184c262ef999a)

This is the first public source snapshot. It includes the Windows desktop
compositor, command-line tools, [Python client](python/README.md), node
implementations, example graphs, lessons and tests. The project is pre-beta.
See the [build instructions](README.md#build-and-run) and
[Creator walkthrough](docs/creator-release.md).

### Read placement and TimeOffset

Use **Read** when every branch needs the same placement. Use **TimeOffset**
on an unplaced Read when one branch needs different timing.

- **Place at playhead** puts the first source frame at the current comp
  frame. **Place at shot start** puts it at the first frame of the shot.
  Both set the Read's active range to the length of the clip.
- **Read placement is visible in the graph.** A signed badge such as `+1000f`
  shows the shift. **Range** means the clip has a trim with zero shift.
  Hover over the node for timing details. Properties shows the active range
  and the source frame requested at the playhead.
- **Reset placement** removes the Read's trim and shift in one undoable edit,
  even when the file is offline. The comp range and animation keys stay in
  place. **Extend to shot** keeps the shift and lets **Before** and **After**
  control the ends. A trimmed Read is transparent outside its active range.
- **The timing map shares one comp timeline.** The cyan bar shows where the
  source overlaps the shot. A vertical line joins the playhead to an available
  frame. A hold, black output or missing frame gets a separate status. If the
  entire clip falls outside the shot, the source row says which side it is on.
- **Align to shot** sets the offset to the shot start minus the source start.
  It replaces the previous value in one undo step. It leaves the Read, shot
  range and Viewer assignment alone. Drag the ruler or edit **Comp** to
  scrub. Click the information icon to see the calculation.
- **Viewer routing is explicit.** If the Viewer is still on the Read, choose
  **View output** to see the shift. ProtoStar switches to an existing Viewer
  tab for that result when available. Selecting a node alone keeps the
  current comparison intact.

#### Check a 120-frame clip

With a source numbered 1–120, a shot numbered 1001–1120 and both ends set
to hold, TimeOffset calculates `input frame = comp frame − offset`.

| Offset | Comp frame | Requested input | Picture shown |
| ---: | ---: | ---: | --- |
| 0 | 1001 | 1001 | Last frame held at 120 |
| +1000 | 1001 | 1 | First source frame |
| +1000 | 1060 | 60 | Source frame 60 |
| +1000 | 1120 | 120 | Last source frame, in range |
| +1040 | 1040 | 0 | First frame held at 1 |
| +1040 | 1041 | 1 | First source frame, in range |
| −1000 | 1001 | 2001 | Last frame held at 120 |

At offset zero, the Read holds frame 120 because the requested frame 1001
falls beyond the clip. Choose **Align to shot** or enter `1000` to see frame
1 at comp frame 1001. A positive offset delays the action. The control
already subtracts the offset, so a frame-dependent expression can
unintentionally freeze the picture.

**When the map applies.** The full map needs a direct, enabled Read with a
known frame range and no placement on either node. If the Read already has
a placement, Properties reports it and warns when the shifts stack. For
animated offsets the panel shows the current request. **Set at playhead**
sets a key at the current frame and preserves other keys. An expression
stays in control of the offset. A bypassed TimeOffset passes the input
through with no shift.

See the [Read guide](nodes/read/lesson.md) and the
[TimeOffset exercise](nodes/time-offset/lesson.md).

### Movie exports

Choose a preset above **Render** in [Write Properties](nodes/write/lesson.md).
You can choose it before selecting a destination.

| Preset | Output | Intended use |
| --- | --- | --- |
| **Review & Share** | H.264 MP4 | Quick playback, review and sharing |
| **Production Master** | ProRes 422 HQ MOV | 10-bit editorial handoff with a ProRes-capable player |

- Changing presets updates the codec and filename together. For example,
  `@OUT/shot_v003.####.exr` becomes `@OUT/shot_v003.mp4` or
  `@OUT/shot_v003.mov`. Folder variables and version digits survive the
  change. Undo restores the previous Write settings in one step.
- Both presets keep the selected colour space, display, view, quality and
  audio settings. They turn off **YouTube SDR** so it will not override the
  selected view. Check the destination and colour transform before rendering.
- Neither preset carries alpha. Use ProRes 4444 or an EXR sequence for a
  cutout. Recheck sound sync after retiming a picture branch. Write copies
  the selected movie's placement once.

### Scripting

The [command API](crates/protostar-commands/src/request.rs) accepts
`clear: true` on `node.set_time`. This clears the active range and offset
together. Combining `clear: true` with `in`, `out` or `offset` returns
`invalid_value`. Send a separate command to set a new placement. Existing
requests that omit `clear` keep their previous behavior.

### Other features in this first snapshot

- **Shot building.** Build the graph in Flow, compare the image in Focus and
  animate in Motion. Inside a group, use **Up one level**, **Esc** or the
  breadcrumb path to return to a parent or the main graph.
- **Playback.** Press **P** for immediate playback or **Ctrl+P** for
  **Play when ready**. The Viewer estimates how much to cache before it
  starts, then continues rendering ahead. Use **Cache the range** for a
  fully prepared review when the range fits in memory.
- **Compositing and delivery.** Inspect a green or blue key, fit a title,
  and use Crop, TimeWarp, MatteGrade and Dissolve. Write can select a movie
  audio track or WAV. The transport plays picture only. **Listen** auditions
  sound separately with ffplay.
- **Learning.** Open one of 14 built-in lessons or create, export and import a
  [portable lesson](docs/making-lessons.md). The optional assistant can
  propose changes for review. The exercises work offline.

### Verification and scope

The desktop app and CLI built from a clean Windows checkout with locked
dependencies. All three TimeOffset UI tests and all nine time-node tests
passed in that checkout. The UI checks cover scrubbing, alignment, undo,
endpoint holds, missing frames, bypass, keyframes and Viewer routing.

This release provides source. Build the app locally to try it. Movie I/O
requires FFmpeg and ffprobe. Some integration tests need external footage
and skip when those files are absent.

## 2026-12-19 · Project introduction

[Initial README](https://github.com/r52-ai/protostar/commit/cbcab59cb09ef054529daf9f7e4f07ae2cc2041c)
introduced the learning workflow, licensing plans and
[project wiki](https://github.com/r52-ai/protostar/wiki).
