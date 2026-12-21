# Saturation

Saturation makes colours stronger or weaker without changing how bright they
are. At 0 the image is grey, at 1 nothing changes, and above 1 every colour
moves further from grey.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| Saturation | saturation | 0 is grey, 1 leaves colours alone, 2 doubles their distance from grey. |
| Luma weights | brightness from | How much red, green and blue count towards the grey. Working space is right for a comp; Rec. 709 matches older apps; Average counts all three alike. |

Alpha is never changed, whatever Channels says. Layer, Mask and Mix work as
for every image node.

## The ideas {#ideas}

### Grey that looks as bright

The obvious grey is the average of red, green and blue, and it is wrong: a
pure green looks far brighter than a pure blue of the same value, and their
averages are equal. So the grey is a weighted sum, **luma**, where green
counts most and blue least:

```
luma = wr R + wg G + wb B
out  = luma + (in − luma) × saturation
```

The weights add up to 1, so a grey pixel is its own luma and never moves.
And since the weighted sum of `out` is `luma` again, brightness stays put
whatever the saturation.

### The weights depend on the colour space

How bright "red 1.0" looks depends on which red the space means. ACEScg's
red is deeper than Rec. 709's, so its share is different. ProtoStar works
the weights out from the comp's working space; about 0.27, 0.67 and 0.06 in
ACEScg.

### Going above 1

Above 1, a colour that is already strong can push its weakest channel below
0: there is no light with that little blue in it. Negative values upset
blurs and glows later, so a strong Saturation is often followed by a
[Multiply](../multiply/lesson.md) set to Clamp.

## In other apps {#aka}

Nuke: Saturation · After Effects: Hue/Saturation, Vibrance · Fusion:
Color Corrector · DaVinci Resolve: Sat

## Checked against {#checked}

Not checked against another app: worked by hand in `tests/cases.toml`, and
the weights follow from the OCIO config, as for
[Despill](../despill/lesson.md).
