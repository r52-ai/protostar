# Shape

Shape draws a rectangle or an ellipse. Filled, it is a panel behind a title or
a card. Soft, it is a vignette, a pool of light, or a shadow on the ground.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| Type | shape | Rectangle or ellipse. |
| Position | translate | Where its middle is, from the middle of the frame. |
| Size | area | Its width and height, in pixels. |
| Rotate | rotate | Turns it, in degrees. |
| Corner radius | corner radius | Rounds a rectangle's corners. |
| Softness | feather | How wide the edge's fade is. |
| Border | stroke | Draws a line just inside the edge, not a filled shape. |
| Colour | colour | Its colour, alpha included. |

In the viewer, drag inside the shape to move it, and a corner or an edge to
size it. Shift keeps its proportions. The round handle above it turns it.

For a vignette: a large, very soft white ellipse as **A** of a Merge set to
multiply, with the picture as **B**, then Mix down to taste. For a contact shadow: a flat, soft, black ellipse with its
colour's alpha near 0.5, merged over the plate and under the subject.

To use a shape as a mask, put a [Shuffle](../shuffle/lesson.md) after it and
connect the Shuffle's `matte` output.

For a shape that isn't a box or an oval, use [Roto](../roto/lesson.md).

## The ideas {#ideas}

### Soft edges are light

A shadow's edge is soft because lights have size. Close to the object it is
crisp, and it softens with distance. Two Shapes, a small crisp one and a large
soft one, look more like a real shadow than one.

### Premultiplied colour

Where the edge is half covered, the colour is halved as well as the alpha.
Merge expects that. It is why a soft white shape shows grey pixels when you look
at it alone, and no grey rim once it is merged.

## In other apps {#aka}

Nuke: Rectangle, Radial · After Effects: Shape layers · Fusion: Rectangle and
Ellipse masks

## Checked against {#checked}

Areas and edges worked by hand in `crates/protostar-nodes/tests/generate.rs`.
Nuke's Rectangle and Radial fade inwards only and by a different curve, so
they aren't matched.
