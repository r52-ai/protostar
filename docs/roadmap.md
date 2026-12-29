# ProtoStar roadmap

## Feature priorities

The order below guides development. M6 and M7 remain proposals.

| Priority | Feature set | Target |
| --- | --- | --- |
| 1 | Native LUT controls, Curves, HueCorrect, scopes | M2 |
| 2 | Tracker2D, PlanarTracker, stabilization, clone paint | M3 |
| 3 | LensDistortion, STMap, grain matching, optical defocus | M3 |
| 4 | OFX hosting and third-party integrations | M4 |
| 5 | CameraTracker, CameraSolve, LiDAR and point clouds | M5 |
| 6 | Project3D, textured cards, geometry and projection rendering | Proposed M6 |
| 7 | DeepRead, DeepMerge, DeepHoldout, DeepToImage | Proposed M7 |

**M2 colour tools passed user testing on 21 December 2026.** The source preview includes [native display LUTs](display-lut.md), [Curves, HueCorrect and Viewer scopes](m2-colour.md).

**M2 media tools passed user testing on 22 December 2026.** [Media & relink](m2-media.md) detects changed Read sources and missing frames, previews replacements and refreshes cached images. A 48-frame 1080p test matched a fresh render after relinking five inputs at half resolution.

**M2 playback and export preview · 22 December 2026.** The Viewer can [check media before playback](m2-media.md#play-with-a-fresh-media-check) and [reuse EXR proxy tiles across sessions](m2-media.md#reuse-exr-proxies-across-sessions). Tests on generated five-input HD and twelve-input UHD shots matched all 48 frames against fresh exports after relinking.

The [Write panel](creator-release.md#4-listen-and-deliver) now shows three movie presets, searchable settings and a preview of the destination and encoding. YouTube SDR prepares a local MP4 for upload.

**M2 user testing passed on 23 December 2026.** The review covered playback, caching and the Write presets. Testing on native UHD footage, shared storage and clean installations remains open.

## M3 · Point tracking, title placement and screen replacement

**Point tracking and tracked titles passed user testing on 25 December 2026.** Use [Tracker2D](m3-tracking.md) to measure motion and export a match move, stabilized plate, four-point CornerPin or animated Roto copy. The [moving sign exercise](../examples/track-a-sign/guide.md) shows how to attach a title. [Text handles](../nodes/text/lesson.md#place-a-title-in-the-viewer) let you adjust placement while retaining the tracking keys.

**PlanarTracker passed Windows user testing on 25 December 2026.** The [moving screen exercise](../examples/track-a-screen/guide.md) demonstrates a foreground exclusion, a CornerPin insert and perspective stabilization. See the [guide and measured results](m3-planar-tracking.md#verification-and-next-work) for the 41-frame shot.

**Clone Paint passed Windows user testing on 25 December 2026.** Try both repairs in [Clean a moving panel](../examples/clean-a-panel/guide.md). See the [guide and measured results](m3-clone-paint.md#verification).

**LensDistortion, STMap, grain matching and optical defocus are ready for user testing.** Try [Check a lens](../examples/check-a-lens/guide.md), [Match grain on a repair](../examples/match-grain/guide.md) and [Shape out-of-focus lights](../examples/shape-bokeh/guide.md). The [lens](m3-lens.md#verification) and [finishing](m3-finishing.md#verification) checks use generated images.

Production checks for M3 still include filmed plates, lens charts and point lights, fast moves, repeated texture, motion blur, occlusion and longer sequences.
