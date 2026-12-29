# Read

Read brings an image, an image sequence or a movie from disk into the comp: an
OpenEXR file becomes an image of named layers, converted into the comp's
working colour space, at the frame the comp asks for. PNG and JPEG files
and movies come in too, as one `rgba` layer.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| File | file | The image, or the sequence with `####` (or `%04d`) for the frame number, or a movie. `@NAME` variables are expanded. |
| Colour space | input colour space | The space the file is in. Auto: the file's own tag decides, then the OCIO config's file rules; the list says which space that is. |
| Before | before | Before the first frame on disk: hold that frame, or black. |
| After | after | After the last frame on disk: hold that frame, or black. |

A one-frame sequence held both ways covers the whole shot, as a matte
painting does. A frame missing in the middle is an error naming the frame,
not a silent hold, so a failed render is noticed. The node's time range
and offset (on the timeline) shift which frame is read.

### Place stock footage

A first sequence in a new, empty comp sets its frames, size and rate.
Existing shots keep their settings. For a short clip, move to the desired
frame and choose **Place at playhead**, or use **Place at shot start**.
For example, a six-frame element starting at 1030 runs through 1035.
The timeline trims it to those frames. **Extend to shot** keeps the offset
and lets Before and After control the rest of the range.

Try placing a 120-frame movie at 1001. The Read now shows **+1000f**.
Hover over the node for timing details or open Properties and scrub.
The active range is 1001–1120. Comp frames 1001, 1060 and 1120 show
source frames 1, 60 and 120. Outside the trim the Read is transparent.
A **Range** badge means there is a trim with no shift.

**Reset placement** removes both the trim and offset from this Read.
The shot range and keys stay put. Use this before trying the same shift
with a TimeOffset downstream. Otherwise the two shifts add together.

**Change shot range** affects the entire comp. Check the count of keys
that would fall outside it. This action leaves their frame numbers intact.
If you replace a plate outside ProtoStar, press **U** to refresh held
frames, including files whose size and modification time stayed the same.

For an ST map, enable **Raw data** on its own Read. This preserves the
numbers in the file, bypasses colour conversion and skips multiplication
by alpha. Use a 32-bit float EXR. A half-float file has already lost
precision and a display LUT can change the look of a map in the Viewer.

## The ideas {#ideas}

### Channels become layers

An EXR stores a flat list of channels named `R`, `diffuse.R` or `Z`.
Compositors group them by name, as Nuke does: the text before the last dot
is the layer, the rest the channel, so `C_emission.R` is channel `r` of
layer `C_emission`. Unprefixed `R`, `G`, `B` and `A` are `rgba`, and an
unprefixed `Z` is `depth`. Multi-part files work the same way, each part's
channels becoming layers; if two parts would give the same layer name, the
later one is named after its part.

### PNG and JPEG

A PNG or JPEG is one picture: its red, green and blue (and a PNG's alpha)
become the `rgba` layer, and the display and data windows are the whole
image. Read knows the type from the file's first bytes, not its name.
Neither format has a colour space tag the config understands, so the file
rules decide: the built-in config reads them as sRGB - Display. A PNG
stores colour **straight**, not multiplied by its alpha, so Read
premultiplies it after the conversion, as the comp expects. A file with no
alpha reads with alpha 0, as an EXR without one does; a Shuffle or a
Constant sets it. JPEG's EXIF orientation is not applied yet.

### Movies {#movies}

A movie is a sequence in one file, its frames numbered from 1. ProtoStar
reads it with **ffmpeg**, a free program you install once: on Windows, type
`winget install ffmpeg` in a terminal. Read supplies picture. For sound, select the Write, open Audio and choose **Use movie sound**. Check track and offset after placing or moving the clip.

Most movies are made for watching, not for compositing:

- **They are display-referred.** A screen's curve is baked in, and anything
  brighter than white is gone. Read undoes the curve, so light adds up
  properly, but it can't bring back a clipped sky.
- **They are compressed.** H.264 keeps colour at half the sharpness of
  brightness and throws away what the eye won't miss. A key sees it, as blocky
  edges. Ask for ProRes or an image sequence when there is a choice.
- **Their label may be wrong or missing.** Log footage from a camera looks
  grey and flat: choose the camera's log space in Colour space.

A phone often records at an uneven rate. Read gives the picture that was
showing at each frame's moment.

For a long shot with many layers, writing the movie out as EXRs once and
reading those makes jumping about faster.

### Display window and data window

The **display window** is the frame, the format. The **data window** is
where pixels exist: smaller for a render cropped to its object, larger for
overscan. Read keeps both, moved so the frame starts at 0, so pixels beyond
the frame survive a later transform, and nothing is stored where there is
nothing.

### Which colour space a file is in

The best answer is the file's own: Houdini's Karma writes
`oiio:ColorSpace = lin_rec709`, OpenEXR 3.4 has `colorInteropID`. Read uses
the tag when the config knows the name. Otherwise the config's file rules
decide, and the ACES CG config calls **every** EXR ACES2065-1, so set
Colour space by hand for an untagged EXR in another space. The log spaces
of cameras are in the ACES 2.0 Studio config, which the comp's settings
offer. Layers with red,
green and blue are converted to the working space; depth and other data
layers, and alpha, are left as they are.

### Decoding only what is needed

Read decodes a file in bands of 256 rows, the height of a tile, and only
the bands a render needs. A viewer zoomed into one corner reads one corner.

## In other apps {#aka}

Nuke: Read · After Effects: Import · Fusion: Loader · Houdini COPs: File

## Checked against {#checked}

Not checked against Nuke. The A3_FIGHT renders check it against the files
themselves: every channel of ARISSA's ten-part aura, converted from its
`lin_rec709` tag, matches the decoded file; MOUNTAIN's single `lin_ap1`
frame comes through unchanged and holds across the shot. `protostar-io`
checks the decoding against OpenImageIO's statistics, and PNG and JPEG
against files written by Write. `crates/protostar-io/tests/movie.rs` writes
movies whose every frame differs and reads them back in any order: MP4, MOV,
MKV and TS, trimmed, sideways, and with frames left out.
