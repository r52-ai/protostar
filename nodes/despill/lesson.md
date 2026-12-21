# Despill

Despill takes the screen's colour out of a subject shot on a green or blue
screen. Light bounces off the screen onto hair, skin and clothes, and seeps
through soft edges, so the subject comes out tinted green or blue; put it
over a new background and the tint gives it away. Despill pulls the
screen's colour back down to what the subject's other colours say it should
be, and leaves everything that isn't spill alone.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| Screen colour | screen colour | The screen's colour, the same as the Keyer's. It decides which colour is spill. |
| Screen type | screen | Green or blue. Left on From the screen colour, Despill looks at which is stronger. |
| Spill limit | limit | How high the screen's colour may go before it counts as spill: the average of the other two, the stronger of them, or the weaker. |
| Suppression | amount | How much of the spill to take out; 1 takes it all down to the limit. |
| Luminance restore | keep brightness | On by default: adds back as grey the brightness the spill took with it. |

Layer, Channels, Mask and Mix work as for every image node. A mask is
useful here: despill only the edges and hair, through a matte from a
second, softer Keyer, and leave a green shirt green.

Despill works on the plate, before it is cut out: in the green-screen
setup it sits between the plate and the CopyMatte that puts the Keyer's
matte back on, so the colour of every edge is despilled before the
background shows through it.

## The ideas {#ideas}

### What counts as spill

Very little in nature is greener than it is red and blue together. Skin
has more red than green; grey has the same of each; even a green leaf's
green is barely above its red. So on a green screen, Despill treats any
green above a **limit** made from the other two colours as spill:

```
limit = (r + b) / 2               Average of the other two
spill = max(g − limit, 0)
g     = g − spill × amount
```

A pixel whose green is already at or below the limit isn't touched. The
other two limits trade safety for strength. **The stronger of the other
two**, `max(r, b)`, removes the least and keeps yellows and cyans, which
are green plus one other colour. **The weaker**, `min(r, b)`, removes the
most and can turn yellow towards red. A blue screen works the same way with
blue and green swapped.

### Keeping the brightness

Spill is light, so taking it out darkens the pixel: a blonde lit by a
green screen goes dull grey-brown. Luminance restore adds back as grey
exactly the brightness that was removed:

```
rgb = rgb + spill × w_g
```

`w_g` is green's share of luminance in the comp's working space, about
0.67 in ACEScg, so the pixel's luminance is just what it was. What changes
is only its hue: the green tint becomes neutral. Turn it off when the
spill was an addition of light you don't want, such as a green bounce on
the subject's face from the floor.

### Why the weights come from the working space

How bright red, green and blue are depends on how saturated the working
space's primaries are. ACEScg's green is more saturated than Rec. 709's, so
it carries a little less of the luminance (0.67 against 0.72). Despill
works its weights out from the comp's working space, through OpenColorIO,
so Luminance restore keeps the brightness whatever space the comp uses. (For
ACEScg they come out at 0.268, 0.674 and 0.058: the trip through
Rec. 709 adapts ACEScg's slightly warmer white to Rec. 709's, which moves
them a little from ACEScg's own 0.272, 0.674 and 0.054.)

## In other apps {#aka}

Nuke: no Despill node; artists use HueCorrect's green suppression, an
expression such as `g > (r+b)/2 ? (r+b)/2 : g`, or Keylight's built-in
despill · After Effects: Advanced Spill Suppressor and Key Cleaner ·
Fusion: Ultra Keyer's spill controls · DaVinci Resolve: Despill in the
Delta Keyer

## Checked against {#checked}

Not checked against Nuke, which has no Despill node; its usual despill
expression is the Average limit with Luminance restore off, which the cases
cover. The cases in `tests/cases.toml` are worked by hand from the
formulas above, and `tests/despill.rs` checks that Luminance restore leaves
luminance unchanged to 0.0001% and that the ACEScg weights are within
0.006 of the AP1 luminance row.
