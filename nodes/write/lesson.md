# Write

Write saves an image to a file: an EXR for the next step of the pipeline, a
PNG, a JPEG or a movie to show someone. In the graph it passes its input through, so
nodes can follow it; rendering the Write writes the file.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| Output file | file path | Where to save. `####` or `%04d` is the frame number, `@NAME` a comp variable. |
| File type | format | EXR, PNG, JPEG or a movie; by default, from the file's extension. |
| Movie codec | codec | H.264, ProRes 422 HQ or ProRes 4444; by default, H.264 for `.mp4` and ProRes 422 HQ for `.mov`. |
| Bake LUT | display LUT | Apply the comp's display LUT to a review export. Off by default. |
| Colour space | colorspace | The colour space written. |
| Display, View | display, view transform | Writes through a display and view instead, as the viewer shows it. |
| Datatype | precision | EXR: half float, full float, or each layer's own. |
| Compression | compression | EXR: how the file is packed. |
| Layers | channels | EXR: all, or one layer. The others: one layer, `rgba` unless named. |
| Bit depth | depth | PNG: 8 or 16 bits a value. |
| Unpremultiply | straight alpha | PNG and ProRes 4444: divide colour by alpha first, as they expect. |
| Quality | quality | JPEG and H.264: 1 is smallest, 100 is best. |

Select the Write and choose an **Export preset** in Properties. Hover over
a preset or focus it with the keyboard to preview the change. A check mark
shows the active choice. **Custom** means the current format and settings
fall outside these three movie choices.

- **Review & Share** makes an H.264 MP4 with your saved colour and quality settings.
- **Production Master** makes a ProRes 422 HQ MOV for editing.
- **YouTube SDR** makes a local H.264 High MP4 using the default Rec.709 view.
  If Bake LUT is on, **Apply preset** turns it off for this Write. Cancel keeps the bake.

Choosing a preset updates the filename and codec together. It keeps your
audio settings. Use **Undo** once to restore the previous setup. Check
**Output file** before rendering. Both MP4 choices can use the same name.

Use **Find setting** to search presets and controls across tabs. Try
`youtube`, `codec` or `offset`. **Close** returns to the tab. **Add audio**
opens the Audio controls.

**Display LUT.** Load a display-ready cube in Comp properties and check
the Viewer. For a matching MP4 choose **Review & Share**. For PNG, JPEG
or a movie, open **Colour**, leave Colour space at Auto and enable
**Bake LUT**. The cube replaces the view once. Display supplies the output
tags. Viewer bypass leaves Write unchanged. Keep Bake LUT off for EXR.

Press **Render 1001 to 1100** in the Write footer or press F7. It renders the play range, which I and O set. **Render
this frame** writes one. A strip under the header shows how far it is, and
you can work on while it runs. Give an image sequence a frame pattern such
as `shot.####.png`. Use one file for a movie. Match the file type to the
extension. ProRes requires `.mov`.

Check the filename, format, size, rate and count in the footer. Hover over
the summary for the full destination. Movies start silent. In **Audio**,
choose **Use movie sound** or browse for a WAV or movie in **Sound source**. H.264 and ProRes 422 HQ discard alpha. Use ProRes 4444
to retain it. An odd movie dimension rounds down by one pixel.

A render checks upstream Read paths before writing, including later frames
and direct frame exports. Use a separate output folder. A Read elsewhere
in the project can still point to a previous render for comparison.
Stopping a movie leaves the previous take in place. Stopping an image
sequence leaves completed frames on disk.

From a script, rendering a frame (`render.frame`) or a range (`render.range`) writes the
files; the folder is made if it's missing, and each file appears whole, never
half-written.

## The ideas {#ideas}

### EXR is for work, PNG and JPEG for looking

An EXR keeps what the comp made: values above 1 (a light, a highlight),
below 0 (a colour outside the screen's range), every layer, at half or full
float. It also keeps the data window, so pixels a Transform moved outside
the frame survive for the next artist. The next pipeline step gets the real
numbers.

PNG and JPEG keep 0 to 1 in 8 or 16 bits, one layer, encoded for a screen.
Writing one is a one-way trip: clamped, rounded, curved for a display. Good
for review, not for further comping.

### Movies {#movies}

A path ending in `.mp4` or `.mov` makes one movie of every frame, through
the **ffmpeg** you install once (`winget install ffmpeg` on Windows).

In **Audio**, **Check sound** lists the tracks and plots up to ten seconds
from the playhead. Click **Listen** to audition with ffplay. **Trim start**
skips source material. **Start offset** moves the trimmed sound relative
to the first comp frame. Positive values delay it. Exporting a subrange
preserves this alignment. Verify the track again after an edit or retime.
**Mute audio** keeps your settings and exports a silent movie.

For a local SDR upload file choose **YouTube SDR**. The preset
uses the Rec.709 display's default view, H.264 High and a rate based on
size and cadence. It needs libx264. Selected sound becomes 48 kHz stereo
AAC. The preset never uploads anything.

- **H.264** (`.mp4`) makes a compact preview for playback and sharing.
- **ProRes 422 HQ** (`.mov`) makes a 10-bit master for editing. Open it
  in a player with ProRes support such as VLC.
- **ProRes 4444** keeps the alpha too, for a title or an element that goes
  over something else.

A movie is all or nothing. It appears when the last frame is in; stop the
render, and any movie already there stays as it was. If a long render might
fail, write PNGs or EXRs: what is done stays done, and one bad frame can be
rendered again alone.

### The output colour

The comp works in its working space, ACEScg by default. On the way out,
colour layers (red, green and blue, perhaps with alpha) are converted; data
layers such as depth, positions and normals are written as they are.

- **Colour space** names the space the file holds: for an EXR delivered to
  another facility, say, or ACES2065-1 for an archive.
- **Display and view** write what the viewer shows: the scene-referred
  image through a view transform onto a display such as sRGB. By default
  that is Un-tone-mapped, the display's encoding alone; pick the ACES view
  for its roll-off in the highlights. That's what a PNG or JPEG for review wants.
- **Neither set:** an EXR keeps the working space; a PNG or JPEG goes
  through the config's default display and view.

An EXR is tagged with its colour space (`oiio:ColorSpace`), so a Read takes
it back in without being told, and with the comp's frame rate
(`framesPerSecond`), which a new comp takes from its first footage.

### Half float

A half float has 16 bits: about three significant digits, values to 65504.
It's plenty for colour (the eye sees steps of about 1%) and halves the file.
Depth, positions and other data need full float. Datatype **Each layer's
own** writes each layer as the comp holds it: half for colour, full float
for data layers that asked for it.

### Unpremultiply

Comp images are premultiplied: colour is already multiplied by alpha. PNG
stores colour and alpha separately (straight), so colour is divided by alpha
before writing, or edges come out dark in every other program. JPEG has no
alpha at all: the colour is written as it is, which is the image over black.

## In other apps {#aka}

Nuke: Write · After Effects: the Render Queue's output module · Fusion:
Saver · DaVinci Resolve: the Deliver page

## Checked against {#checked}

`crates/protostar-nodes/tests/write.rs`: an EXR written and read back gives
the same pixels, data window and colour space; half float keeps three
digits; a PNG's grey is the config's display and view transform of the
comp's grey, and the file is marked sRGB; PNG alpha comes out straight; a
JPEG is written whole; frame numbers and `@NAME` variables name the file.
The encoders are `rusty_exr`, `png` and `jpeg-encoder`, whose output any
reader takes. Movies are checked by `crates/protostar-io/tests/movie.rs` and
`crates/protostar-commands/tests/render.rs`: colours come back within 1% of
full scale, and a stopped render leaves the movie that was there.
