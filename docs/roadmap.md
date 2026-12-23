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

Next steps include testing native UHD footage and shared storage, and reviewing the Write controls in production use.
