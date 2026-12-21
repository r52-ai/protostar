# Multiply

Multiply does one simple sum to every value of a layer: times a number, plus
a number, a gamma, a clamp or an invert. Reach for it when you know exactly
which sum you want, such as turning one light of a render down to half, and
for [Grade](../grade/lesson.md) when you are matching or balancing by eye.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| Operation | operation | Which sum: Multiply, Add, Gamma, Clamp or Invert. |
| Value | value | What Multiply, Add and Gamma use. 1 changes nothing for Multiply and Gamma; 0 changes nothing for Add, so set it when you choose Add. |
| Minimum, Maximum | clamp | The lowest and highest values Clamp lets through. Under More. |

Value, Minimum and Maximum each hold one number for every channel until you
split them. Layer, Channels, Mask and Mix work as for every image node; by
default alpha is left alone.

## The ideas {#ideas}

### What each sum means for light

Scene-linear values are amounts of light, so each operation has a physical
reading:

| Operation | Formula | Like |
|---|---|---|
| Multiply | `in × value` | Turning the light up or down: 2 is one stop brighter |
| Add | `in + value` | A veil of light over everything, as haze or flare |
| Gamma | `in ^ (1 / value)` | Nothing physical: it bends the middle tones |
| Clamp | `in` held to a range | Cutting off what is out of range |
| Invert | `1 − in` | Swapping a matte's inside and outside |

Multiplying is the one to prefer for brightness. It keeps black black, and
it keeps the ratios between things, which is what the eye reads as the same
scene under more light. Adding lifts the blacks and washes the image out.

### Lights are separate layers

A render can hold each light in a layer of its own. Light adds, so the
whole picture is the sum of those layers, and multiplying one of them is the
same as having rendered with that lamp set differently. Point Layer at the
light, set Value, then add the layers up with Merge. Give Value a colour and
the lamp changes colour, with no new render.

### Values below 0

Gamma leaves values at or below 0 as they are, since a negative number has
no real fractional power. Multiply and Add treat them like any other.

## In other apps {#aka}

Nuke: Multiply, Add, Gamma, Clamp, Invert · After Effects: Exposure,
Arithmetic, Invert · Fusion: Brightness Contrast

## Checked against {#checked}

Not checked against another app: each operation is one line of arithmetic,
worked by hand in `tests/cases.toml`. Nuke's Invert changes alpha too;
this one leaves it alone unless Channels includes it.
