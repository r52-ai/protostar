# Vendored source: provenance and local changes

This file records the origin and local changes for each vendored tree.

## craft-libs

- **Upstream:** https://github.com/storytold/craft-libs
- **Commit:** `3f7267062afce1eafb44a98e4415c8008a671392`, 2026-12-11
- **Vendored on:** 2026-12-12
- **Licence:** MIT OR Apache-2.0. `LICENSE-MIT`, `LICENSE-APACHE`, `NOTICE`
  and `ATTRIBUTION.md` are upstream's, whole; most of `NOTICE` and
  `ATTRIBUTION.md` is about crates we have not taken.
- **Config:** `clippy.toml` and `rustfmt.toml` are upstream's, so the
  vendored code is checked and formatted by its own rules, not ours.

| Crate | Upstream folder | Here | Why |
|---|---|---|---|
| `craft-atomic` | `crates/atomic` | `craft-libs/atomic` | Safe saving of comp files (M1) |

`craft-atomic` has no craft dependencies; outside the standard library it
uses only `rustix` (Unix) and `winapi-util` (Windows), from crates.io.

### Local changes

1. **`atomic/Cargo.toml`: workspace values written out** (2026-12-12).
   Upstream takes its version, edition, licence, `rust-version`,
   repository and lints from craft-libs' workspace, which is not here. The
   values are copied from craft-libs' root `Cargo.toml` at the commit above,
   and `publish = false` is added. Nothing else in the crate changes.

## crates.io

Crates taken from their published crates.io sources, for EXR and colour
(ADRs 0014
and 0016). The
published `.crate` is the pinned source: its version and checksum below are
crates.io's, and the published `Cargo.toml` builds outside upstream's
workspace with no change. Their own dependencies stay normal crates.io
dependencies, locked by `Cargo.lock`. The workspace excludes
`vendor/crates.io`, so these build as dependencies and are not linted or
tested as members.

- **Vendored on:** 2026-12-12, for M3

| Crate | Version | Checksum (sha256 of the `.crate`) | Upstream | Licence | Why |
|---|---|---|---|---|---|
| `rusty_exr` | 0.2.4 | `1721f8ae084b5c5e84497a8ba474868ec66ecb0e44360795e95f3027d5ecd38e` | https://github.com/Remade-With-Rust/remade_ffmpeg_rs | Apache-2.0, with `NOTICE.md` | Reading EXR (ADR 0016) |
| `exr` | 1.74.3 | `cb29d0be702adf92c645d9b2f93472906ba83d400e59f98adb3770ce5c18c2f6` | https://github.com/johannesvollmer/exrs | BSD-3-Clause | Writing EXR (ADR 0016) |
| `ocio` | 0.3.1 | `9613df94dbc396a38c255cf3d8e8ebae092282f16f2fb3aee58df4645fa660d5` | https://github.com/doubleailes/ocio-rs | BSD-3-Clause | Colour management (ADR 0014) |

**Not taken:**
- `ocio`'s `tests/` (16 MB of test data) and its `CLAUDE.md`, `pixi.toml`
  and `pixi.lock` (upstream's own agent and tooling files);
- `rusty_exr`'s `Cargo.lock`;
- `exr`'s `Cargo.lock`.

Everything else in each published crate is here as published, including
`Cargo.toml.orig`, except for the local changes below. ProtoStar's own tests check what we rely on: OCIO
against ADR 0014's numbers, and EXR reading on the openexr-images set and
the A3_FIGHT renders.

### Local changes

1. **`rusty_exr/src/decode.rs`: a chunk can be decoded from bytes the
   caller read** (2026-12-14, M7, ADR
   0041).
   `Decoder::chunk_offset` gives where a chunk starts, and
   `Decoder::decode_chunk_from_into` decodes it from bytes given with
   their file offset, so the decoder's own data need hold only the headers
   and offset tables. `ExrFile` then reads each chunk from the file as a
   band needs it, and a viewer showing one part of a multi-part file reads
   only that part. Inside, `chunk_data` and `decode_into` take the bytes
   to read from (`chunk_data_in`, `decode_into_from`); with none given they
   read the decoder's data as before, so every other path is unchanged.
   Each change is marked `(ProtoStar)` in its doc comment. A candidate to
   offer upstream.

## crates.io: egui

The UI library and its renderer, for the app (ADRs
0039
and 0040),
taken from their published crates.io sources as the crates above. The
egui crates name each other by version, so `[patch.crates-io]` in the
workspace's `Cargo.toml` sends every one of them to the copy here. winit,
wgpu and AccessKit stay crates.io dependencies, locked by `Cargo.lock`.

- **Vendored on:** 2026-12-14, for M8
- **Upstream:** https://github.com/emilk/egui, release 0.38.0
- **Licence:** MIT OR Apache-2.0. `epaint_default_fonts` is also under its
  fonts' own licences, OFL-1.1 and the Ubuntu Font Licence; their texts
  are in its `fonts/` folder. The published crates carry no licence
  texts of their own. egui's are `LICENSE-MIT` and `LICENSE-APACHE` at the
  root of its repository.

| Crate | Version | Checksum (sha256 of the `.crate`) |
|---|---|---|
| `egui` | 0.38.0 | `e31ec8afef9124ff0d878187fc02023e61af8823e328bbefd4a4c2b112ca438b` |
| `eframe` | 0.38.0 | `3b97e2e4b2c3b6322927d71869d13046eccaf0e7c8dd6f41da503a4d5aca5278` |
| `egui-wgpu` | 0.38.0 | `aa5855839e41b3c9728fe509daa35e0c4f765216d60f93eef9c5b48290eaf63e` |
| `egui-winit` | 0.38.0 | `716ad746afba4b2d6ce5983692f33289f0b2d262fcf9a6ba08f10a420c0aa8bf` |
| `epaint` | 0.38.0 | `21e2d10b3623c6d8f717d1aade61137eda2a4c40d99d4ddb06395712d3a560ac` |
| `emath` | 0.38.0 | `38818ee44b05cd130535c99758d0c991286c052ffaccf4104d2a096698c7c906` |
| `ecolor` | 0.38.0 | `aa37fe156f296ffe69bb2a132b513cbe06075b3f8f8157179c06f9ea7b274c05` |
| `epaint_default_fonts` | 0.38.0 | `d0ae6efb3ef44405ea764cb736c6886414b9b9dc4cc0ffb6fb0fb68dbc42da64` |
| `egui_kittest` | 0.38.0 | `e17972e71994772bd2be825ab57b6578b3d8d133878d703034fb0e7fc3b4f354` |
| `egui_tiles` | 0.19.0 | `ad6c2b2093a44ff741890b8ca68a9d989c7d2eaf65ddebf5b9698901a60d7888` |

`egui_kittest` is for the app's tests only (ADR 0040: vendored with the
others when the first panel test needs it, which is M8). `egui_tiles`, the
docking panes, was added on 2026-12-15 (ADR
0052),
from https://github.com/rerun-io/egui_crates.

**Not taken:** each crate's `Cargo.lock`. Everything else in each
published crate is here as published, including `Cargo.toml.orig`.

### Local changes

On 2026-12-20, added an optional `surface_lock` to `egui-wgpu`'s
`WgpuConfiguration`. The native painter holds it during surface
configuration. ProtoStar's workers share this lock for queue submissions
so resizing a window during playback can safely wait for an idle GPU.
The default remains unlocked for users without background submitters.
