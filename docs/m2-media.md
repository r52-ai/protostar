# Check and relink Read media

Open **File → Media & relink…**. Each row shows the Read name, its enclosing
groups, the file or pattern saved in the comp and the last check. Hover over
a path to see the full location after variable expansion.

## Check a revision

1. Open a shot and leave the Viewer on the frame you are checking. If a
   plate has been replaced, choose **Check now** to scan immediately.
2. Look for **Changed**, **Unavailable** or a missing-frame count. For
   example, a sequence with files 1001, 1002 and 1004 reports one missing
   frame, 1003. The numbers are source frames, before placement and retiming.
3. If the picture changes on disk, ProtoStar stops playback, drops the old
   frame and refreshes the preview. Use **Review media** to see which sources
   changed. **Dismiss** hides the notice. File changes are external to the
   comp and do not add an undo step.
4. Choose **Reload media** or press **U** with the dialog closed if a copy
   retained its size and timestamps. This forces a fresh read. Compare the
   revised shot at full resolution before exporting.

A check starts when the shot opens, when a Read dependency changes, and
when the app regains focus or playback starts. Periodic checks run about
five seconds after the previous scan finishes. The worker checks each
distinct expanded path once per scan. It reads directory membership and
file metadata in the background. Immediate playback can begin during a scan.
The relink editor pauses polling while you review replacements.

## Play with a fresh media check

Use **Viewer → Play when ready** (**Ctrl+P**) when a plate may have
changed since you last cached the shot. In a regular comp, **Checking media…**
means the Viewer is waiting for a scan started after your request. This
also applies to a fully green timeline. The check covers assigned Reads
throughout the graph, including groups. It does not decode every frame.

- If the inventory is unchanged, preparation continues automatically.
- If a change is detected, playback stays paused. Check the refreshed
  picture or choose **Review media**, then press **Ctrl+P** again.
- **Esc** cancels automatic start. Opening **Media & relink…** during
  preparation cancels it too. **P** or **Play now** starts immediately.
  The background check can still stop playback if it finds a change.
- A previously known gap or offline Read keeps its warning. An unchanged
  warning on an unused branch doesn't prevent review of another branch.

## What a scan can detect

The first scan establishes the baseline for this session. Sequences
in the same folder share a directory listing during a check. **Check now**,
**Ctrl+P** and **Apply relink** each request a fresh inventory. Stills
and movie files are checked directly. A slow or disconnected share can
still delay an individual filesystem call.

The monitor uses file size and available creation and modification
times. It does not hash contents or record old versions in the comp.
Movie monitoring checks the container file. Sequence checks cover gaps
between the first and last files on disk. If the first or last file is
missing, compare the reported endpoints with the intended range.
A trimmed source can be valid.

## Repair one Read

1. Choose **Relink…** on its row. Enter a file or sequence path or use
   **Browse…**. A numbered file like `hero.1001.exr` becomes
   `hero.####.exr`. Type the exact filename to keep it as a still.
2. Choose **Preview**. Check **From** and **To**, source range and new
   dimensions. Preview checks every matched file's presence and size and
   opens the first image or movie header. It does not decode every frame
   or change the picture. Check channel layout and timing after replacement.
3. Choose **Apply relink**. The app rechecks the proposed files before
   changing any paths. If a destination disappears or changes, preview again.
   Unavailable files, empty files and interior gaps block the change.
4. Scrub the first, middle and last frames. Check the Viewer, Read timing,
   colour, masks and any auxiliary channels. Undo restores the original
   path. It cannot restore an overwritten file.

## Move a plate tree in one undo step

Choose **Replace folder…** and set both roots. For example, replacing
`D:/show/v1` with `E:/show/v2` changes `D:/show/v1/fx/smoke.####.exr`
to `E:/show/v2/fx/smoke.####.exr`. A sibling named `v10` is left alone.
Check the count and scroll through the proposed paths before applying.

Matching uses whole path components of the expanded Read location. Use
the same spelling and case as the displayed root. If the old path used
`@PLATES`, typing a literal destination saves that literal path. Enter
an existing variable such as `@NEW_PLATES` as the new root to keep a
variable reference. The variable definitions stay unchanged.

One **Relink media** history entry covers every affected Read, including
nested groups. The edit preserves timing, frame range, masks, grading,
connections and Write destinations. **Back** abandons a preview. A change
to the Read list made by another client requires a fresh preview.

## Reuse EXR proxies across sessions

Use this option for a shot you expect to revisit. Building the cache adds
work on the first pass. Short, one-off reviews can be faster with it off.

1. Open the **Playback cache** counter beside the Viewer ruler. Turn on
   **EXR disk cache**. Choose a limit from **2** to **64 GB**. It starts
   at **8 GB** and is off by default. This is separate from GPU **Size**.
2. Choose **½ proxy** or **¼ proxy** in the Viewer. Use **Cache the range**
   to prepare the entire range, or **Ctrl+P** to watch while it fills.
   Only newly rendered tiles are written. If the whole shot was already
   in memory, press **U** to refresh and run the range again.
3. Check the counter again. **Saving proxies…** means background writes
   are still pending. Reopen the comp with the same sources and proxy scale.
   The **tiles reused** count shows hits during this app session. Hover
   over the count to see saved, missing and skipped tiles. A tile is a
   256 × 256 piece of a Read image. Many tiles contribute to one frame.
4. Turn the checkbox off to keep the files for later. **Purge proxies**
   turns caching off and removes local proxy tiles for all shots on this
   user account. **Clear cache** only clears in-memory previews.

On Windows the files live under `%LOCALAPPDATA%\ProtoStar\EXR-proxies`.
Hover over the checkbox for the exact location. The files contain reusable
image data. Purge them when required by your media retention policy.
The quota and switch live in this machine's layout. Sending a comp or
lesson to someone else does not send the cache.

Full resolution always bypasses the disk store. EXR files over 512 MiB,
requests for more than four layers at once, PNG, JPEG and movies also
bypass it. A missing source still needs relinking. Source checks read
the original file, so this feature cannot replace local media for
offline work. If a replacement kept its original dates and size, use
**U** to reopen the file. The next disk lookup checks its contents.

For a multipart EXR, viewing one layer can skip the image data for
unrelated passes. ProtoStar checks all headers, all offset tables and
the selected part's encoded data. A multi-layer request still checks
the whole file. Network access to the source is required on a share.

If the cache is unavailable, hover over the warning. Another ProtoStar
instance may own it, or storage may be full. The shot still renders
from its sources. Close the other instance or free space, then toggle
the setting off and on to retry.

## Export a review from a multipart plate

For a PNG, JPEG or movie review, leave **Layers** at its default to
write `rgba`, or pick a named layer. Write asks upstream nodes for that
layer and its dependencies, including masks. An operation that needs
every layer can still request them. For an EXR master, **Layers → all**
keeps the complete set of passes. Full-resolution exports bypass proxies.

## Scope and verification

This tool covers assigned Read paths in the current comp. Display LUTs
have their own [reload controls](display-lut.md). Check separate audio
paths and external colour configurations independently. Let active exports
finish before replacing their source files. Checking a path cannot freeze
its contents for an ongoing render.

The Viewer retires in-memory proxy frames, queued work, thumbnails, scope
samples and cached image information. Full-resolution exports read the
linked sources. The optional EXR disk store reuses tiles only when the
source fingerprint and render settings still match.

Run these checks from the repository root on a GPU-equipped Windows build.

```powershell
cargo test --release --locked -p protostar-engine --test worker
cargo test --release --locked -p protostar-app --lib media::tests
cargo test --release --locked -p protostar-app --test media
cargo test --release --locked -p protostar-nodes --lib proxy_store::tests
cargo test --release --locked -p protostar-nodes --test read
cargo test --release --locked -p protostar-app --test timeline disk_proxies
cargo test --release --locked -p protostar-app --test media small_shot_after_relink -- --ignored --nocapture
cargo test --release --locked -p protostar-app --test media uhd_shot_after_relink -- --ignored --nocapture
```

The opt-in tests use five 1920 × 1080 inputs or twelve 3840 × 2160 inputs
and an animated matte. Each test relinks at half resolution, writes 48
full-size frames, reopens the saved comp in a fresh app instance, renders
again and compares every decoded RGBA pixel. Each adjacent pair must differ.

To compare two revisions of your own footage, set `PROTOSTAR_PLATE_OLD`
and `PROTOSTAR_PLATE_NEW` to distinct absolute EXR sequence paths with
matching dimensions. Use a frame pattern such as `beauty.####.exr`.
Set `PROTOSTAR_PLATE_FROM` to the first of 48 consecutive frames available
in both sequences. Use a GPU and allow space for two full-size exports.

```powershell
cargo test --release --locked -p protostar-app --test media production_plates_after_relink -- --ignored --nocapture
```
