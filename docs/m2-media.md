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
file metadata in the background. Playback can begin before a check finishes.
The relink editor pauses polling while you review replacements.

The first scan establishes the baseline for this session. The monitor
uses file size and available creation and modification times. It does
not hash contents or record old versions in the comp. Movie monitoring
checks the container file. Sequence checks cover gaps between the first
and last files on disk. If the first or last file is missing, compare the
reported endpoints with the intended range. A trimmed source can be valid.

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

## Scope and verification

This tool covers assigned Read paths in the current comp. Display LUTs
have their own [reload controls](display-lut.md). Check separate audio
paths and external colour configurations independently. Let active exports
finish before replacing their source files. Checking a path cannot freeze
its contents for an ongoing render.

The Viewer retires in-memory proxy frames, queued work, thumbnails, scope
samples and cached image information. Full-resolution exports read the
linked sources. No persistent proxy files are created.

Run these checks from the repository root on a GPU-equipped Windows build.

```powershell
cargo test --release --locked -p protostar-engine --test worker
cargo test --release --locked -p protostar-app --lib media::tests
cargo test --release --locked -p protostar-app --test media
cargo test --release --locked -p protostar-app --test media small_shot_after_relink -- --ignored --nocapture
```

The opt-in test builds five 1920 × 1080 inputs and an animated matte.
It relinks at half resolution, writes 48 full-size frames, reopens the
saved comp in a fresh app instance, renders again and compares every
decoded RGBA pixel. It also checks that each adjacent pair differs.
