# One image over another

Merge has sixteen operations. You will use four of them nearly every time.
Choose by asking what the element *is*: a thing, a light or a shadow.

## The ideas {#ideas}

### Things cover: Over {#over}

A person, a title or a spaceship hides what is behind it. **Over** does that,
using alpha: `A + B × (1 − alpha)`.

### Lights add: Plus {#plus}

Sparks, flares, fire, glows and reflections hide nothing. They send more
light your way. **Plus** adds it: `A + B`. Such elements are often filmed on
black. Black is 0, and adding 0 changes nothing, so they need no alpha.

**Screen** adds too, but never goes past white. It suits pictures made for a
screen. In linear light, Plus is the honest one.

### Shadows take away: Multiply {#multiply}

![A shadow: white where nothing changes](shadow.jpg)
![Light on black](sparks.jpg)
![Multiply for the shadow, Over for the ball, Plus for the sparks](result.jpg)

A shadow is light that didn't arrive. **Multiply** scales what is there:
times 1 leaves it alone, times 0.3 keeps a third. A shadow picture is white
where nothing happens.

### The others {#others}

**Max** and **Min** join two mattes. **In**, **Out**, **Mask** and
**Stencil** cut one picture with another's alpha. **Difference** shows where
two pictures differ: black means they are the same.

## Try it {#try}

The ball sits on a floor with a shadow and sparks, but each Merge is set to
Over, so the last one covers everything. Press 2 to see the shadow and 3 for
the sparks.

Set `AddShadow` to Multiply and `AddSparks` to Plus. Leave the ball on Over.

## In other apps {#aka}

After Effects: a layer's blending mode. Plus is *Add* there, and Over is
*Normal*. Nuke: the Merge's operation, with the same names. Fusion: the
Merge's Apply Mode, and its Additive slider for Plus.

## Check yourself {#check}

- **Smoke covers and also glows a little. Over or Plus?** Over: it hides what
  is behind it. Fire inside the smoke would be Plus.
- **Why not put a shadow in with a black picture and Over?** You can, if it
  has an alpha. It comes to the same sum.

## For developers {#dev}

Every formula is in [Merge](../../nodes/merge/lesson.md).
