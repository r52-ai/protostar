# ProtoStar

**Learn compositing by building a shot.**

ProtoStar is a node-based 2D compositor for artists, students and educators. Follow a signal through the graph, change a setting and compare the result in the viewer. Lessons sit beside the image so you can try each idea as you read.

**M2 development · Windows first.** Build the desktop app and command-line tools from this repository. The preview is pre-beta. Use a copy of your shot and a separate render folder.

[Read the changelog](CHANGELOG.md) for playback improvements, the optional EXR disk cache and the redesigned Write panel.

Try the [M2 colour workflow](docs/m2-colour.md) to grade a shot with Curves and HueCorrect, compare [display LUTs](docs/display-lut.md) and read the Viewer scopes. Use [Media & relink](docs/m2-media.md) to find missing frames, preview a folder move and undo it in one step. Follow the [roadmap](docs/roadmap.md) for upcoming work.

## What you can explore

- **Build a shot.** Combine footage, graphics and rendered layers in an editable graph. Use Flow to build, Focus to compare and Motion to animate.
- **Learn from the picture.** Work through 14 built-in lessons. In the light exercise, for example, see what happens where two lamps overlap.
- **Teach a technique.** Create and share [portable lessons](docs/making-lessons.md) as `.pslesson` files. Students can import them without rebuilding the app.
- **Work with an optional assistant.** Ask for a proposed change, inspect it against your original and decide whether to apply it. The core learning workflow works offline.

[Explore the project wiki](https://github.com/r52-ai/protostar/wiki) for the design, node catalogue, lessons and proposed roadmap.

## Build and run

Use Rust 1.96 or newer with Cargo. On Windows use the MSVC toolchain and a GPU with Vulkan or DirectX 12 support. For movies, put FFmpeg and ffprobe on your PATH. Audio audition also uses ffplay.

```sh
cargo build --locked --release -p protostar-app -p protostar-cli
cargo run --locked --release -p protostar-app
```

Open **Learn** for a built-in exercise or choose **File → Open an example** to explore a graph. The [Creator walkthrough](docs/creator-release.md) covers green screen, titles, playback and delivery.

## Try the timing map

Connect an unplaced Read covering frames 1–120 to [TimeOffset](nodes/time-offset/lesson.md) in a shot starting at 1001. Select TimeOffset and press **1** to view its output. At zero offset, the default hold repeats frame 120. Choose **Align to shot** and scrub. Comp frame 1001 now shows source frame 1, and 1060 shows frame 60.

## Review and export

Press **Ctrl+P** to check the linked media and prepare playback. For shots you revisit, enable the [EXR disk cache](docs/m2-media.md#reuse-exr-proxies-across-sessions) in the Viewer cache menu at Half or Quarter resolution.

Select a [Write](nodes/write/lesson.md) to see **Review & Share** (H.264 MP4), **Production Master** (ProRes 422 HQ MOV) and **YouTube SDR** (Rec.709 MP4). Hover over a preset to preview its settings or use **Find setting** to search by name. Check the filename, audio and frame range, then click **Render** to save locally.

## Development

The [node folders](nodes/) contain manifests, implementations and lessons. See the [Python client](python/README.md), [expression reference](docs/expressions.md) and [lesson file format](docs/pslesson-format.md).

```sh
cargo test --locked --release -p protostar-app --test graph time_offset_
cargo test --locked --release -p protostar-nodes --test time
```

This snapshot includes the example graphs, built-in lessons and generated test fixtures. Some integration tests require optional external footage and will skip when it is unavailable.

## Licensing

ProtoStar code is available under [MIT](LICENSE-MIT) OR [Apache-2.0](LICENSE-APACHE). Project documentation and original lessons are licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).

Third-party components retain their own licenses. See [vendored sources](vendor/VENDOR.md) and [bundled font licenses](crates/protostar-app/assets/fonts).
