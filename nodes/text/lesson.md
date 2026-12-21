# Text

Text writes words: a title, a name, a sign on a building. It comes out with
alpha, ready to Merge over a plate.

## Using it {#using}

Click the **Text** value to edit a title. Enter adds a line. Paste keeps
line breaks and spaces. Choose **Apply** or press Ctrl+Enter to commit the
whole title in one undo step. Escape cancels the draft. The compact field
marks line breaks with ↵.

**Layout** fits a lower third, a corner text bug or an end card to the
current format. **Position** nudges the fitted block. **Title** contains
the background colour, a viewer-only 10% guide, and a choice of fade,
slide or masked reveal. The background follows the actual letter outlines.
Set its alpha to zero for bare lettering. Free position keeps the original
manual placement and has no background.

For a four-second title at 24 fps, set Motion to Slide and fade, Duration
to 96 and Ease frames to 12. Start offset is relative to the first comp
frame. Duration zero holds after entry. Static ignores these time controls.
A missing custom font produces a visible error. **Use bundled font**
clears the file and uses the selected built-in font in one undoable edit.

| Setting | Also called | What it does |
|---|---|---|
| Text | message | What it says. |
| Font | font | One of ProtoStar's own fonts. |
| Font file | font file | A font of yours instead. Under More. |
| Size | size | How big the type is, in pixels. |
| Position | translate | Where its middle is, from the middle of the frame. |
| Align | justify | Which side of Position the lines sit on. |
| Tracking | tracking | Extra space between letters. |
| Line spacing | leading | The distance from line to line. |
| Colour | colour | Its colour, alpha included. |

Key Colour's alpha to fade it in. Key Position for a move, or put a Transform
after it to turn it. For a sign in perspective, put a
[CornerPin](../corner-pin/lesson.md) after it.

## The ideas {#ideas}

### White is a lot of light

Colour here is scene-linear, so 1 is as bright as white paper in full light.
A title in pure white over a dim plate glares. Try 0.6, or tint it with a colour
from the plate.

### Reading over a picture

Type needs a calm place behind it. Put it over sky or shadow, or make a calm
place: a soft dark [Shape](../shape/lesson.md) between the plate and the title, so
low you don't notice it. Wide tracking suits short lines in capitals.
Long lines read better without it.

### Sitting in the shot

Type that belongs to the world gets the world's faults: match its softness and
its grain to the plate. Type that belongs to the screen, such as a credit, stays
clean.

## In other apps {#aka}

Nuke: Text · After Effects: Text layers · Fusion: Text+

## Checked against {#checked}

How much of each pixel a letter covers is the same sum as
[Roto](../roto/lesson.md)'s, which is checked against Nuke. Layout is checked
by hand in `crates/protostar-nodes/tests/generate.rs`. Pairs of letters aren't
kerned, and scripts that join or run right to left aren't laid out properly.
