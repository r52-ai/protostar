# Defocus

Defocus makes an image look as if the lens wasn't focused on it: every point
of light becomes a disc, and highlights turn into the bright circles
photographers call bokeh. It can soften the whole image alike, or each thing
by how far away it is, using a render's depth.

## Using it {#using}

Select **Round**, **Pentagon**, **Hexagon** or **Anamorphic** to try a
highlight shape. The outline beside the presets shows the iris at a fixed
scale. A preset changes only the shape settings in one Undo. A linked or
animated shape disables the presets. Focal plane keys are safe to keep.

Choose **Blades** under Aperture to expose Blade count, Rotation and
Roundness. To compare the silhouette with the actual points of light,
open **File → Open an example → Shape out-of-focus lights**.

| Setting | Also called | What it does |
|---|---|---|
| Defocus | mode | The same everywhere, or By depth. |
| Size | defocus, size | The long radius in pixels. By depth, the radius of something very far away. |
| Focal plane | focus distance | How far away things are sharp, in the depth layer's units. |
| Maximum | maximum | The largest disc By depth makes. Lower is faster. |
| Depth layer | depth channel | The layer that holds the distances. Shown in By depth mode. |
| Aperture | iris shape | Circle or Blades. Circle with aspect 1 preserves the original disc. |
| Blade count | blade count | Choose 3 to 12 sides. |
| Roundness | blade curvature | 0 keeps straight sides, 1 makes a circle before applying aspect. |
| Rotation | blade angle | Degrees clockwise from a vertex pointing up. |
| Iris aspect | anamorphic bokeh | Width divided by height before the blade cut. 0.5 is tall and 2 is wide. |

| Input | What it's for |
|---|---|
| in | The image. |
| depth | Where to take the depth layer from, when it isn't in the image. Optional. |

To focus on something, sample the depth layer on it and type that number as
Focal plane. Key the distance to pull focus. Do this before merging a
render over its plate, while each still has its own depth. As for
[Blur](../blur/lesson.md), Channels starts at Colour and alpha.

## The ideas {#ideas}

### Why a disc and not a blur

A point in focus sends all its light to one pixel. Out of focus, the cone of
light from the lens meets the sensor too early or too late, and lands as a
slice of that cone: a disc with an even brightness and a fairly sharp edge.
A gaussian blur has a peak in the middle and no edge, which is why a blurred
highlight looks like fog and a defocused one like a coin.

The discs only show on images with real highlights. A lamp of 50 spread over
a disc of 300 pixels is still 0.17 in each; a lamp cut off at 1 vanishes.

### How big the disc is

For a lens focused at a distance `focus`, something at distance `z` makes a
disc of radius

```
r = size × |z − focus| / z
```

It is 0 at the focus, grows towards `size` far behind it, and grows quickly,
without end, in front. At half the focus distance it is already `size`. So a
foreground goes soft much faster than a background, as it does in a camera.

### Gathering

Each pixel looks around and collects from every neighbour whose disc reaches
it, each weighted by one over its disc's area, since the same light spread
wider is fainter. A neighbour that lies further away than the pixel itself
may only reach it as far as the pixel's own disc, or a blurry background
would smear over a sharp face in front of it.

### What one image can't know

When a foreground is blurred, a lens sees a little of what is behind its
edge. A single image doesn't hold what was hidden there. For a strong blur on
something near, defocus the foreground and the background as two images and
merge them after.

### Depth isn't colour

A depth layer holds distances, so each must be a true one. At an
anti-aliased edge a renderer may have averaged a near and a far distance
into one in between; render depth unfiltered where you can. This node takes
depth that grows with distance. Some renderers write one over the distance,
or a range from 0 to 1; those need turning round first.

## In other apps {#aka}

Nuke: Defocus, ZDefocus · After Effects: Camera Lens Blur · Fusion: Defocus,
Depth Blur

## Checked against {#checked}

A point of light, a flat image and two depths have hand-calculated
checks in `tests/cases.toml` and `crates/protostar-nodes/tests/defocus.rs`.
The tests also check odd-blade orientation, rotation, aspect, light
conservation and CPU/GPU agreement. Optical rings, lens breathing and
changes of aperture across the image remain outside this model.
