# Seeing colour

A file is only numbers. A **colour space** says what they mean: which red is
meant by red, and how the numbers relate to light. Get it wrong and nothing
downstream can look right.

## The ideas {#ideas}

### Files for screens are bent {#encoded}

A JPEG or a PNG has few numbers to spend, so it spends more of them on the
darks, where eyes are fussy. Mid grey is light of 0.18, but such a file
stores it as about 0.46. That bending is called **encoding**.

Encoded numbers are fine for a screen and wrong for a comp. Add two of them
and you don't get the light of both.

### Three places, three spaces {#three}

- **The file** has its own space: sRGB for a web picture, a camera's log
  curve for footage, ACEScg or linear for most renders.
- **The comp** works in one linear space, whatever came in. ProtoStar uses
  **ACEScg**.
- **Your screen** needs the result encoded again, and its brights rolled off
  gently. The viewer does that, only for looking.

A Read turns the first into the second. The viewer, or a Write, turns the
second into the third.

### What wrong looks like {#wrong}

![Encoded numbers taken for light: pale and flat](wrong.jpg)
![Read correctly](right.jpg)

**Pale and flat** usually means encoded numbers were taken for light. **Dark
and heavy** usually means the opposite. Fix it where the file is read, with
its colour space. A Grade that makes it look about right leaves every later
sum wrong.

## Try it {#try}

`AsAFile` holds a sunset as a PNG would. `ReadAs` has been told it is
ACEScg, so it looks pale. Press 1 and 2 to compare it with the real scene.

In `ReadAs`, set In to `sRGB Encoded Rec.709 (sRGB)`, which is what the file
holds. Leave Out at ACEScg, which is what the comp wants.

## In other apps {#aka}

Nuke: the Read's input transform, and OCIOColorSpace · After Effects:
Interpret Footage, Color Management · Fusion: the Loader's source space, and
OCIO ColorSpace

## Check yourself {#check}

- **A mask was saved as a PNG. Should it be converted?** No. A mask isn't
  colour. Its 0.5 means half, so read it in the comp's own space and nothing
  is changed.
- **The viewer looks fine, but the saved picture is dark. Where do you look
  first?** At the Write's colour space: the file was probably saved linear.

## For developers {#dev}

Colour goes through OpenColorIO with the ACES 2.0 config. See
[ColourSpace](../../nodes/colour-space/lesson.md) and
[Read](../../nodes/read/lesson.md).
