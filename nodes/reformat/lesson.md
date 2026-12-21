# Reformat

Reformat gives an image a new frame size: a UHD plate down to HD, a square
logo into a wide frame, a 4K render cropped to 2K.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| Width, Height | format | The new frame's size in pixels. |
| Resize type | resize | Fit, Fill or None (below). |
| Filter | filter | How new pixels are made, as in Transform. |

| Resize type | resize | Where the shapes differ |
|---|---|---|
| Fit | Scales until the whole image fits | Black bars (letterbox or pillarbox) |
| Fill | Scales until the frame is covered | The overflow is cropped |
| None | Keeps every pixel its size | Pads with black, or crops |

The image stays centred. There is no mask: a new size applies to the whole
frame. Every layer is reformatted together.

## The ideas {#ideas}

### A format is a frame, not a picture

Going from UHD (3840 × 2160) to HD (1920 × 1080) is an exact half: same
shape, every pixel from four. Going from a square to HD isn't the same
shape, and something has to give: either the picture shrinks to fit inside
the frame and bars fill the rest, or it grows to fill the frame and its top
and bottom are cut off. Fit keeps everything; Fill keeps the frame full.

### None: pixels stay pixels

With None nothing is resampled. A 1920 × 1080 image in a 2048 × 1080 frame
gains 64 black pixels each side; in a 1280 × 720 frame it's cropped to its
middle. When the difference is odd the extra pixel goes on the right or the
top, as in Nuke, so pixels stay on whole positions and nothing gets soft.

### The algorithm

1. **The scale.** Fit takes the smaller of `new width / width` and
   `new height / height`, Fill the larger, None 1.
2. **The matrix.** Scale about the input's centre and put that centre on the
   output's: `T(new size / 2) · S(scale) · T(−size / 2)`. For None, a move
   by whole pixels, rounded down. Built with y up, as Nuke's, and flipped.
3. **Resample** into the new size with Transform's two-pass filter, which
   widens when shrinking.
4. **Crop** the data window to the new frame, as Nuke does unless told to
   keep the bounding box.

### Why not Width, Height and Distort?

Nuke's Reformat also scales to match only the width or only the height, or
stretches to fill exactly. Fit and Fill cover nearly every use; the others
can come back if they're missed. Off-centre framing is a Transform's job.

## In other apps {#aka}

Nuke: Reformat · After Effects: composition settings, "Fit to comp" ·
Fusion: Resize and Letterbox · DaVinci Resolve: Output scaling, Input
sizing

## Checked against {#checked}

Nuke Indie 17.1v3's Reformat ("to box", centred, black outside), 10 cases
rendered by `tests/nuke_check.py` into `tests/nuke/` from Transform's test
image, compared away from the edge
(`crates/protostar-nodes/tests/reformat.rs`):

- fit and fill up, and padding and cropping with None, including an odd
  difference, match within 0.00001;
- shrinking comes within 1% of the brightest value, as in Transform;
- shrinking with Impulse isn't compared: there Nuke's Reformat picks pixels
  by a rule that differs from its own Transform's, which this matches.
