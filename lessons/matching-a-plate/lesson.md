# Matching a plate

You cut it out well and it still looks pasted on. The edge is seldom to
blame. The element was lit, filmed or rendered somewhere else, and it shows.

## The ideas {#ideas}

### Fix it in this order {#order}

1. **Blacks.** What is the darkest thing near it in the plate? The element
   should be no darker.
2. **Whites**, and how strong the light is.
3. **The colour of the light.** An evening plate needs a warm element.
4. **Softness.** Match things at the same distance.
5. **Edges.** A little light from the background wraps around the element.
6. **Shadow or contact.** Where it touches the ground, the ground darkens.
7. **Grain**, last, over anything that has none.

The order matters. You can't judge colour while the blacks are wrong, or
softness while the contrast is wrong.

### Blacks tell distance {#blacks}

![Pasted on: the crate is the only black thing in the mist](pasted.jpg)
![Matched: the same crate, as dark as the hall beside it](matched.jpg)

Air between you and a thing glows a little, so far-off blacks turn grey and
take the colour of the air. A true black in a misty scene jumps forward. Most
pasted-on elements give themselves away right there.

Don't judge by eye alone. Put the pointer on something dark in the plate,
read its numbers and match them.

### Everything has grain {#grain}

A camera's picture is never still: every frame has its own fine noise. A
render has none, so it looks like plastic beside it. Add
[Grain](../../nodes/grain/lesson.md) last, at the strength the plate has.

### Squint {#squint}

Make the picture small, or squint. If the element is the first thing you see,
something above is still off. Turn the picture black and white to check
brightness without colour in the way.

## Try it {#try}

A crate stands in a misty yard and is far too black. The dark hall on the
left reads about 0.10, 0.11, 0.135. Set the Offset of `MatchBlacks` to 0.1,
0.11, 0.13. Leave the A at 0.

The hall is also softer. Give `MatchSoftness` a Size of 3.

The crate is divided by its alpha before the Grade and multiplied again
after it. [Alpha and premultiplication](../alpha-and-premultiplication/lesson.md)
says why.

## In other apps {#aka}

The same steps hold in all of them. Nuke: Grade, with its black and white
points picked from the plate · After Effects: Levels or Curves on each
channel · Fusion: Color Corrector

## Check yourself {#check}

- **The element is fine on frame 1 and too dark on frame 80. Why?** The
  plate's light changed. Key the Grade, and check the first, middle and last
  frames.
- **Why does grain come last?** A blur or a scale after it would soften it.

## For developers {#dev}

Agents follow the same order: it is step 4 of `docs/compositing-playbook.md`.
