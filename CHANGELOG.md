# ProtoStar changelog

## Unreleased · M3 Grain matching and optical defocus

**26 December 2026 · Windows desktop UAT pending**

- **Sample Viewer** on [Grain](nodes/grain/lesson.md) measures an opaque
  RGB patch from the current Viewer at full resolution before display
  processing. Click for 128 × 128 pixels or Shift-click for 64 × 64.
  A background worker checks for blank patches, edges, missing channels
  and invalid data. The panel flags approximate matches.
- Compare equal-gain **Plate** and **Proposed** swatches. **Apply match**
  sets Amount, Size, Shared grain, Irregularity, Intensity and Black in
  one Undo step. Seed, Minimum, Through alpha, mask and mix stay in place.
  The comp stores applied settings. The temporary swatches stay in the UI.
- **Shared grain** controls how much texture the RGB channels have in
  common on CPU and GPU. Existing comps default to independent channels.
  One sample estimates strength at one exposure. Check other brightness
  levels by eye and adjust Black and Intensity as needed.
- [Defocus](nodes/defocus/lesson.md) gains a live aperture outline and
  Round, Pentagon, Hexagon and Anamorphic presets. Set 3–12 blades,
  clockwise Rotation, Roundness and Iris aspect in even or depth mode.
  The outline and both render paths use the same aperture model.
  A circle at aspect 1 preserves the original default.
- Presets change only the aperture in a single Undo step, keeping
  animated focus, depth and radius in place. Both preset and grain
  actions protect keyed and expression-driven target settings.
- Added [Match grain on a repair](examples/match-grain/guide.md) and
  [Shape out-of-focus lights](examples/shape-bokeh/guide.md) under
  **File → Open an example**. Both generate all imagery locally. The
  [offline comparison](design/ux/protostar-finishing.html) includes
  a draggable split, four aperture shapes and three focus positions.
- [Verification](docs/m3-finishing.md#verification)
  covered both saved exercises, a 24-frame texture comparison and a
  41-frame focus pull. Each channel's measured grain strength was within
  1.3% of the reference. At two lamp centres the largest CPU/GPU relative
  difference was 0.067%. Filmed material and delivery-size performance
  still need review.

## Unreleased · M3 LensDistortion and STMap

**25 December 2026 · Windows desktop UAT pending**

- Added [LensDistortion](nodes/lens-distortion/lesson.md) with manual
  K1, K2 and lens centre, pixel aspect, overscan and a straight Viewer
  grid. Use Undistort before tracking. Use Redistort with the same
  coefficients after compositing. Inspect missing coverage with Valid
  area, then switch back to Image.
- **Add redistort** and **Create ST map** link the coefficients and centre
  to the selected lens. **Apply to source** connects the map and plate.
  Each action creates one node. One Undo also restores the Viewer slot.
- Added [STMap](nodes/st-map/lesson.md) with named Source and Map inputs,
  layer and channel selection, two UV origins, edge or centre coordinates
  and optional map alpha. Both nodes run on CPU and GPU with Nearest,
  Bilinear and Bicubic filtering. Invalid lens projections are transparent.
- Added **Raw data** on Read for coordinate EXRs. It bypasses colour
  conversion and premultiplication and keeps a separate proxy cache.
  STMap flags a directly connected colour-managed Read. Use a dedicated
  Read when other branches need the regular colour pipeline.
- Added **File → Open an example → Check a lens** with a grouped chart,
  four ready-to-compare Viewer slots, a [practice guide](examples/check-a-lens/guide.md)
  and an [interactive walkthrough](design/ux/protostar-lens.html).
- [Verification](docs/m3-lens.md#verification)
  covered a synthetic round trip within 0.000183 px, GPU identity, a
  full-float EXR with overscan and saved comps. Filmed lens charts and
  third-party maps still need validation. Automatic calibration is outside
  this preview.

## Unreleased · M3 Clone Paint

**25 December 2026 · Windows desktop UAT passed**

The artist accepted the moving marker cleanup workflow. Filmed material
and physical tablet pressure remain separate checks.

- Added [ClonePaint](nodes/clone-paint/lesson.md) as a standalone node
  and an **Export motion** action on Tracker2D and PlanarTracker. Point
  tracks carry translation, rotation and uniform scale. Planar tracks
  carry perspective. Each repair keeps a copy of the measured motion.
  Re-export after a track correction. Unmeasured frames pass through.
- Use **Pick source** or Alt-click to sample clean texture. The cyan cross
  follows the surface as you scrub. Stamp once or drag the amber brush.
  Escape cancels the draft and releasing commits one undoable stroke.
  The brush reads pressure when the input device supplies it.
- Choose the plate or a separate **Clean** input. Use **Current** for
  moving texture or **Hold** for a particular clean frame. Each stroke
  can cover one frame, an inclusive range or the whole available span.
  Source and destination follow the track even when sampled at different
  times. Channel selection, mix and masks limit the repair.
- Added a newest-first stroke list with individual visibility, jump to
  draw frame, brush reuse, opacity, lifetime, sample timing and removal.
  Stroke data survives saving and reopening. Brush changes for a new
  stroke leave previous repairs intact.
- The renderer prepares active brushes once per frame and shares repeated
  held-frame requests. It samples original pixels across tile boundaries
  and scales brush coordinates for proxies. GPU sessions currently run
  the brush on CPU tiles.
- Added **File → Open an example → Clean a moving panel** with a
  [two-method walkthrough](examples/clean-a-panel/guide.md) and an
  [offline browser study](design/ux/protostar-clonepaint.html).
  [Windows checks](docs/m3-clone-paint.md#verification) covered both
  tracker exports, Undo, cancellation, save and reopen. Both repairs
  removed the marker at its centre on all 39 affected frames of the
  generated shot. Filmed plates and a physical tablet remain to be tested.

## Unreleased · M3 PlanarTracker and screen replacement

**25 December 2026 · PlanarTracker design accepted and Windows UAT passed**

The artist accepted the desktop [screen replacement workflow](examples/track-a-screen/guide.md).
Validation on filmed footage remains open.

- Added [PlanarTracker](nodes/planar-tracker/lesson.md) for a single textured
  plane. Set four clockwise corners, move the outline or reshape it, and
  check a perspective grid against the plate. Use the optional **Exclude**
  input for a moving foreground matte. The output preserves the source image.
- Added bidirectional step and track controls, an adjustable search radius
  and match threshold, and a live reading of how many anchor patches agree.
  A weak fit stops at the last reliable pose. **Fix frame** leads to the
  missing pose for correction. Manual poses survive subsequent passes.
- Reused the existing track storage, background jobs and Undo. A run applies
  as one edit. Cancelling or changing the source during analysis discards
  stale work. Trim keys on either side or clear a surface and start again.
- **CornerPin** fits a full-frame insert to the measured corners.
  **Stabilize plate** bakes the inverse motion relative to a chosen frame.
  Each export has independent editable keys. A corrected track needs a new
  export. A foreground exclusion still needs a separate foreground merge.
- Added **File → Open an example → Track a moving screen**, an offline
  [practice shot](examples/track-a-screen/guide.md) with an animated column,
  plus an [interactive browser study](design/ux/protostar-planartracker.html).
- The [native test](docs/m3-planar-tracking.md#verification-and-next-work)
  measured 0.2077 px median and 0.9511 px maximum error over 164 corner
  comparisons on the generated 960 × 540 display. Verified both exports,
  masked loss, recovery, cancellation, Undo and reopening. Full occlusion
  needs manual intervention.

## Unreleased · M3 point tracking and tracked titles

**25 December 2026 · Windows source preview**

### Track motion

- **Track a feature.** Select Tracker2D on the Transform shelf, view it and add a point on a sharp corner. The inner square marks the pattern and the outer square shows the search area. Step or track in either direction. Analysis runs on full-resolution input in the background.
- **Correct a weak match.** Low or ambiguous scores stop the run at the last reliable frame. Use **Fix frame**, move the hollow marker onto the feature and resume. You can trim, disable or remove individual tracks. A completed run is one Undo step.
- **Export editable keys.** One point gives translation. Two or more points can also drive rotation and uniform scale. Match move an insert, stabilize the plate, send four clockwise points to CornerPin or animate a copy of a Roto. Export again after changing observations.
- **Save and reopen.** Tracker2D passes the image through unchanged and saves observations inside the comp. Older builds need the new node to evaluate those comps. A tracker supports 32 points and 100,000 observations, with up to 10,000 frame advances per run.

### Position text in the Viewer

- **Place the title over the shot.** Pause, display the Merge and select the upstream Text. Drag inside the gold box to move it, hold Shift to lock an axis or drag a corner to resize around the opposite corner. The downstream Transform keeps its motion keys.
- **Preserve animation.** One drag is one Undo step. Keyed controls update at the playhead. Position expressions lock placement and Size expressions hide the corners. Handles stay out of playback, comparisons and exports. View Text directly before a CornerPin, retime, reformat or masked Transform.
- **Fix cached Viewer samples.** Probing a background pixel could hide nearby letters on a later sample. The engine now fills the required area of each new cache tile. A regression test checks both sample orders against a fresh render.

### Try it

Open **File → Open an example → Track a moving sign**. The [41-frame exercise](examples/track-a-sign/guide.md) uses generated images. The match move and title controls passed artist testing on 25 December. See the [tracking guide](docs/m3-tracking.md), [Text lesson](nodes/text/lesson.md#place-a-title-in-the-viewer) and [remaining M3 work](docs/roadmap.md).

## Unreleased · M2 Write presets and playback

**22 December 2026 · Windows source preview**

### Export from Write

- **Choose a preset.** Review & Share, Production Master and YouTube SDR
  appear together, stacking vertically in narrow docks. Each shows its
  codec and container. A check marks the active choice. Image sequences
  and ProRes 4444 show **Custom**.
- **Preview the change.** Hover or focus to see the destination and
  encoding. One click updates the codec and extension together while
  preserving directories, version names, variables and audio settings.
  The file picker suggests the selected extension on a new Write.
  Rendering stays a separate action.
- **Prepare a local YouTube file.** Select YouTube SDR directly from a
  ProRes Write. The footer shows the H.264 High target bitrate and Rec.709
  view. If Bake LUT is active, confirm before disabling it on this Write.
  Cancel keeps the bake and one Undo restores the previous setup.
  Use distinct filenames to keep both MP4 versions.
- **Find a setting.** Search presets and controls across the format,
  Colour and Audio tabs. Try `youtube`, `codec` or `offset`. **Add audio**
  opens Audio. The footer groups the render range with output checks.
- [Creator walkthrough](docs/creator-release.md#4-listen-and-deliver) ·
  [Write lesson](nodes/write/lesson.md)

### Playback and storage

- **Check media before playback.** **Ctrl+P** waits for a fresh inventory
  of assigned Reads, including grouped nodes. A detected change stops
  automatic start and refreshes the picture. **P** still starts immediately
  and **Esc** cancels preparation.
- **Reuse EXR previews.** The optional disk cache stores lossless Half
  and Quarter Read tiles between sessions. It defaults to off, with an
  8 GB initial quota adjustable from 2 to 64 GB. The first pass takes extra
  time. Full-resolution exports always read the original media.
  **Purge proxies** removes local tiles and disables the store.
- **Reduce file access.** Sequences in one folder share a listing per
  scan. Adjacent EXR scanlines can share reads. A single-layer multipart
  lookup checks the headers, offset tables and selected part. Multiple
  layers still require whole-file validation. Press **U** after replacing
  media that kept its size and timestamps.
- **Render selected layers.** Image and movie reviews request the chosen
  layer and upstream dependencies. EXR masters set to **all** still
  include every layer. GPU uploads now convert half-float data in batches.
- [Playback controls, storage limits and repeatable tests](docs/m2-media.md)

### Verification

The Windows development build passed 844 regular tests. A separate
15-test Write run included a 1920 × 1080 production comp walkthrough.
Short test exports verified H.264 High with Rec.709 tags, 10-bit ProRes
422 HQ and stereo AAC at 48 kHz. After relinking, generated HD and UHD
shots matched fresh exports across all 48 frames. Native UHD footage
and shared storage still need qualification.

## Unreleased · M2 media reliability

**22 December 2026 · Media workflow approved in user testing.**

### Read checks and relinking

- **Check the shot.** Open **File → Media & relink…** to inspect assigned
  Reads, including those inside groups. The app checks file size, timestamps
  and sequence membership in the background. A notice identifies missing
  media and changed sources. Gaps use source frame numbers. **Check now**
  starts an immediate scan. **Reload media** or **U** forces a refresh when
  a file was replaced with identical metadata.
- **Preview a repair.** Relink one file or replace a folder across the graph.
  Compare old and proposed locations, source range and new dimensions.
  The app checks the first image, rejects unavailable or gapped replacements
  and checks again at Apply. Undo and redo cover the complete transaction.
  Other comp settings and Write paths are preserved.
- **Refresh the picture.** Detected revisions stop playback and invalidate
  cached previews and in-memory proxies. Retiring an old job also discards
  pending results. New playback uses a separate frame store. Scopes,
  thumbnails, layer lists and Read timing probes refresh with the image.
- **Verification.** Tested a missing still, a middle-frame gap, a destination
  that disappeared between preview and apply, grouped paths, undo/redo and
  replacing a plate at a cached frame. A two-second 1080p24 test with five
  inputs and an animated mask matched a fresh render on all 48 frames
  after relinking at half resolution. The Windows release suite passed
  827 tests and five additional opt-in checks. The sole remaining ignored
  case measures EdgeBlur timing.
- [Media workflow, limits and reproducible checks](docs/m2-media.md)

## Unreleased · M2 colour tools

**21 December 2026 · Colour tools approved in user testing.** The Windows
release build passed 449 standard tests, three opt-in shot tests and one
playback stress test. Strict Clippy and formatting checks passed.
Small-shot media qualification remains open.

### HueCorrect and Viewer scopes

- **Selective colour.** Add HueCorrect after Curves. Independent saturation,
  hue shift and luminance curves use the input hue and wrap across red.
  Rotation and saturation preserve working-space luminance. Exposure is in
  stops. Near-neutral pixels are protected, alpha is preserved and RGB is
  unclipped. Use the layer, mask and animated Mix controls to isolate the look.
- **Source sampling.** Pick a hue on the upstream layer before the display
  transform. Picking previews a handle without changing the grade. The
  first edit on a neutral curve brackets the pick at ±30° when possible.
  Precise degree and value fields, point dragging, reset and undo use the
  same parameter commands as scripts. A neutral sample prompts another pick.
- **Scopes.** Open the Viewer’s Scopes panel for waveform, RGB parade,
  logarithmic histogram and vectorscope. Choose a single plot or all four.
  Working reads the image layer. Display follows the active view, exposure,
  channels, LUT and gamma. Compare HDR excursions and displayed endpoints
  using the percentages below the plots.
- **Playback.** The optional asynchronous sampler reads up to 384 × 216
  visible positions at up to 10 Hz. It excludes the letterbox and overlays,
  measures A in a wipe and shows the sampled frame. Zoom and proxy affect
  the sample. A sampled trace may omit very small highlights.
- **Verification.** Tested hue wrapping, neutral protection, HDR, partial
  transparency, masks, precise edits, undo, Keyer sampling, GPU agreement,
  colour bars, LUT bypass and scope refresh. A graded test shot
  rendered 120 distinct H.264 frames at 1920 × 1080 and 24 fps. The GPU
  harness played a complete loop with scopes open and 120 resize steps.
- [Colour workflow and scope guide](docs/m2-colour.md) ·
  [HueCorrect lesson](nodes/hue-correct/lesson.md)

### Curves

- **Where to start.** Add **Curves** from Colour or search for it in the
  graph. View the result and select the node. In **RGB**, press **Add** and
  set **Input** to 0.5 and **Output** to 0.65 to lift the midtones. The
  [built-in lesson](nodes/curves/lesson.md) explains the scales, endpoint
  choices and how to grade a cutout.
- **Processing order.** The master RGB curve runs first, followed by
  independent red, green and blue curves on the selected layer. The graph
  stores the correction in working space. Both the Viewer and a Write
  with **Bake LUT** apply the display look after it. Alpha stays unchanged.
  Use a mask to limit the effect and animate Mix to fade the grade.
- **Editor.** Click to insert or select, drag to move and use Input and
  Output for precision. Endpoint drags keep the input fixed. Use the arrows
  to step through points. Remove deletes a point and Reset restores the
  active curve. A dot marks each edited channel. The plot fits above the
  point controls in Flow and stacks above the settings in narrow panels.
  **0–1**, **HDR** and **Fit points** change the plot scale only.
- **Rendering.** Smooth uses shape-preserving cubic interpolation. Linear
  joins points with straight segments. Outside the edited range, keep the
  endpoint difference, extend its slope or hold its output. An unchanged
  diagonal preserves negative values and HDR highlights in every mode.
  The CPU, GPU and editor share the same point and tangent data.
- **Storage and automation.** `protostar.curves@1` accepts 2–64 static
  `[input, output]` pairs per curve. Inputs must increase and remain
  distinct at render precision. Invalid point lists leave the existing
  correction intact. [See the command example](docs/m2-colour.md#script-a-correction).
  Open comps containing Curves with a build that includes this node.
- **Verification.** Tests cover masked and partial corrections, alpha,
  negative and HDR samples, smooth transitions, CPU/GPU agreement, live
  Viewer updates, one undo step per drag, precise entry, undo/redo and
  reopening a saved comp. A negative display cube checks the processing
  order with animated Mix.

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
