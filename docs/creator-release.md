# ProtoStar Creator walkthrough

**Windows source preview · 25 December 2026**

Use a copy of your project and a separate render folder. For a first pass, make a 24 fps, 1920 × 1080 project. Keep a copy of any original movie and any external sound mix. Movie I/O needs **ffmpeg** and **ffprobe**. Audio audition also needs **ffplay**. No network account or AI service is required.

## Try the six-minute lesson

Import [Put a presenter on a new background](../lessons/examples/creator-presenter.pslesson) from Lessons. It uses generated shapes, two lines of text and the installed fonts. It opens on frame 24 with a screen mismatch and a misplaced title. Compare slots **1** and **2**, inspect the Keyer and fix both problems. Run the lesson checks, then scrub to the start to see the title animate. The editable graph remains available throughout.

Lesson files cannot open footage or write files. Continue in a normal project for the sound and delivery steps.

## 1. Place the shot

For heavy shots, choose **Viewer → Play when ready** (**Ctrl+P**). The
Viewer holds your frame during a [fresh media check](m2-media.md#play-with-a-fresh-media-check)
and estimates how long it needs to prepare. If a source changed, inspect
the refreshed frame and press **Ctrl+P** again. Otherwise playback starts
automatically while the remaining frames render. A green line on
the ruler marks cached frames. A complex section can still slow playback.
Press **P** or click **Play now** to start immediately. **Esc** cancels
preparation and keeps the frames already cached.

The cache counter beside the ruler opens the same command and the cache
settings. If the shot won't fit, shorten the range with **I** and **O** or
switch to a half-resolution proxy, then press **Ctrl+P** again. To prepare
every frame before reviewing, choose **Cache the range**, wait for the
full green line, then press **P**. In Auto mode, **Look ahead while paused**
prepares up to eight frames during a pause. You can turn it off in this menu.

For a shot you'll revisit, enable [EXR disk cache](m2-media.md#reuse-exr-proxies-across-sessions)
in the same menu before rendering at Half or Quarter. The first pass takes
extra time to save proxy tiles. Full-resolution renders still use the originals.

Open the first movie in an empty project. Check its dimensions, source frame rate, alpha and audio track count in the picker or Read. Confirm the working colour space and the timeline range. A 60-second, 24 fps shot beginning at 1001 ends at **2440** inclusive.

For a second clip, use **Place at playhead** or **Place at shot start**. Avoid changing the whole project range just to move an element. **Extend to shot** restores Read's Before and After behaviour. A held end frame can leave a plume frozen after the effect has finished.

To shift a branch after the Read, leave the Read unplaced. Connect [TimeOffset](../nodes/time-offset/lesson.md) and choose **Align to shot**. The timing map distinguishes available frames from holds.

## 2. Get a clean foreground

1. Connect the presenter to **Keyer**. Select **Sample screen** and click an even patch away from the subject. Escape cancels. Sampling uses the original plate. With a clean plate connected, explicitly select Green or Blue.
2. In the viewer, compare **Source**, **Matte**, **White** and **Result**. Use RGB for the white and black edge checks. Scrub along the hairline, hands and blurred edges. Watch for chatter and spill.
3. Connect Keyer **out** to Merge **A** and the background to **B**. Use **Over**. Keep the finished Merge in a viewer slot so the comparison survives temporary inspection.
4. For more control, use the green-screen recipe. A Roto connected to **Holdout matte** restores the interior. A second Roto on **Garbage matte** removes unwanted objects. Inspect their overlap. Use **InvertAlpha** when the area to remove lies outside a drawn shape.
5. For an independent matte branch, grade Keyer **matte** with **MatteGrade**. Measure coverage at key frames. Adjust black and white points before gamma and softness. Reapply it to a despilled, straight foreground with **CopyMatte** and Premultiply enabled. Multiplying an already associated foreground again darkens edges.

## 3. Add titles and effects

- Pause with the Merge in the Viewer and select **Text**. Drag the gold box to move the lettering. Hold **Shift** to move along one axis or drag a corner to resize around the opposite corner. A drag is one Undo step.
- To attach a title to a moving object, try [Tracker2D](m3-tracking.md) with the [moving sign example](../examples/track-a-sign/guide.md). Adjust the original Text to leave the match move intact. For a CornerPin or retime, select Text and press **2** to edit it directly.
- To replace a screen, use [PlanarTracker](m3-planar-tracking.md). Choose **File → Open an example → Track a moving screen**. Track the teal display, select **Artwork** under **Insert** and export a **CornerPin**. Merge the foreground over the pinned graphic so the column crosses in front of it.

- Use **Text → Layout** to choose Lower third, Corner bug or End card. Enter the name and role on separate lines. Set Align to Left for a nameplate. Under **Title**, choose Slide and fade, set Duration to 96 and Ease frames to 12. At 24 fps this gives a four-second title with half-second transitions. Set the background alpha to zero to remove the panel.
- Try **Masked reveal** and **Fade**. Choose **Title guides** to see a 10% margin while editing. Change the project format to 1080 × 1920 on a copy, reframe the subject and check the lettering. The layouts fit text. Use a transparent Read plus Transform for a graphic logo.
- Use **Crop** in Black outside mode to place the box with the viewer handles. Restrict data window retains the format. Resize canvas moves the origin, so finish sizing before switching. Use Reformat for scaling.
- Use **TimeWarp** on a stock branch. For a 60000/1001 source in a 24000/1001 project, enter 60000 and 1001 in the source rate controls. Set Start at to the destination frame. A normal-speed output step spans 2.5 source frames. Use Nearest for crisp frames, Linear blend for a softer retime. For reverse, use the last input as Source start and a negative speed. For a freeze, set speed to zero. Set explicit First and Last limits for Transparent or Hold ends.
- Check alpha before choosing **Over** for a smoke cutout or **Plus** for additive light in the linear working space. Inspect the frame before entry and after exit. Record the asset's source and licence with the project.
- **Dissolve** runs from A at Mix 0 to B at Mix 1. Connect a matte to limit the transition. A missing B fades A to transparent.

## 4. Listen and deliver

Select **Write** and look for **Export preset** at the top of Properties.
Hover over a preset or focus it with the keyboard to preview the filename
and export settings. The checked tile shows the active preset. At narrow
widths the same three choices stack vertically.

| Preset | File | Use |
|---|---|---|
| **Review & Share** | H.264 MP4 | Send a compact preview using the saved colour and quality settings. |
| **Production Master** | ProRes 422 HQ MOV | Hand off a 10-bit master to an editor. Use a ProRes player such as VLC to review it. |
| **YouTube SDR** | H.264 High MP4 | Prepare a local file for upload using the default Rec.709 view. |

Click a preset to change the codec and filename together. For example,
`shot_v001.####.exr` becomes `shot_v001.mp4` or `shot_v001.mov`.
On a new Write, choose a preset first and then **Choose a file…**.
All three keep your sound settings and discard alpha. For a cutout,
choose ProRes 4444 in a MOV or use EXR. **Custom** means the current
settings fall outside the three movie presets.

**YouTube SDR** overrides the saved colour and quality settings. If
**Bake LUT** is on, review the prompt before applying. **Cancel** keeps
the original settings. **Apply preset** turns off the bake on this Write
and leaves the Viewer and comp LUT alone. **Undo** restores the whole
change in one step. For an MP4 with the LUT baked in, use **Review & Share**
and check **Colour → Bake LUT**.

**Find setting** searches the presets and available controls across tabs.
Try `youtube` to choose **Preset · YouTube SDR**, `codec` to change a movie
encoder or `offset` to adjust the soundtrack. Close the search to return
to the current tab.

Check **Output file** and the frame range before clicking **Render**.
The two MP4 presets can share a filename. Give them separate names to
keep both versions. When the footer says **No audio**, use **Add audio**
to open the Audio tab.

In **Audio**, choose **Use movie sound** or browse for an external WAV. The selected movie path and its Read placement are copied once. Subsequent edits to a picture branch do not retime sound.

| Control | What to verify |
|---|---|
| Check sound | Lists tracks and draws up to ten seconds from the current playhead inside the play range. Select a track and check again. |
| Listen | Auditions the measured section with ffplay. Stop ends it. This is a separate sound audition. The transport currently plays picture only. |
| Trim start | Skips that many comp frames from the start of the source. |
| Start offset | Places the trimmed material relative to the first comp frame. Positive delays it. Negative advances it. Subrange exports preserve alignment. |
| Mute audio | Writes video alone while keeping the saved selection. An empty Sound source also gives a silent export. |
| YouTube SDR | Uses MP4, progressive H.264 High, 4:2:0, fast start and the Rec.709 display's default view. Requires libx264 and that display in the active colour config. The selected track becomes AAC-LC stereo at 48 kHz. Export stays local. |

At 1080p **YouTube SDR** targets 8 Mb/s at 24–30 fps and 12 Mb/s at 48–60 fps. The recommendations come from [YouTube's upload guidance](https://support.google.com/youtube/answer/1722171?hl=en). Check the output against the same display and view in the viewer. Reopen the saved movie and compare sync near the beginning, middle and end. For variable-cadence phones or any change of picture speed, confirm lip sync on the actual recording. Use a conformed WAV from the editor where needed.

## 5. Hand off to an editor

Send a review MP4, a ProRes 4444 movie or numbered EXR sequence for transparency, and the original WAV or mix when applicable. Include frame range, exact fps, display transform, sound trim and offset, and whether the output is straight or premultiplied. Align audio using the first delivered frame and check sync again after import. Use the editor for cuts and mixing.

[Source preview](../README.md) · [Creator roadmap](https://github.com/r52-ai/protostar/wiki/Roadmap)
