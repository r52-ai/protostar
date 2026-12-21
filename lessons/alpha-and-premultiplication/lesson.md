# Alpha and premultiplication

A picture needs to say where it is solid and where you can see past it. That
is its **alpha**. How colour and alpha are stored together causes more bad
edges than anything else in compositing.

## The ideas {#ideas}

### Alpha is how much is there {#alpha}

Alpha is a fourth number beside red, green and blue. 1 is solid, 0 is
nothing, and 0.5 covers half of what is behind it. Soft edges, smoke, glass
and motion blur all live between 0 and 1.

### Multiplied already, or not {#premultiplied}

Take a cream moon of colour 0.75 and look at its soft edge, where alpha is
0.5. There are two ways to store that pixel:

- **Straight**: 0.75, the colour of the moon, and alpha on the side.
- **Premultiplied**: 0.375, the light that actually reaches you.

Laying A over B is one small sum: `A + B × (1 − alpha)`. It expects A to be
premultiplied. Give it a straight picture and the edge gets its full colour
as well as the sky behind it: a hard, bright rim.

![Straight colour in a Merge: a bright rim](straight.jpg)
![Premultiplied: the edge melts into the sky](premultiplied.jpg)

### Correct the colour before you multiply {#grade}

![Adding 0.08 to a premultiplied picture lifts the empty part too](offset.jpg)

Where alpha is 0, premultiplied colour is 0. Add something to it and there is
light where nothing should be, so the whole background goes grey.

So when you *add* to an element's colour, or bend it with gamma, do it in
three steps: divide by alpha, correct, multiply again.
[Premult](../../nodes/premult/lesson.md) does both ends, with its Mode on
Divide and then on Multiply. Plain multiplying is safe either way.

## Try it {#try}

The moon has a bright rim, because `Straight` holds straight colour. Add a
Premult with its Mode on Multiply. Wire `Straight` into it, and it into the A
of `Comp`.

## In other apps {#aka}

After Effects asks when you import: *Straight* or *Premultiplied*, and then
hides it from you. Nuke has Premult and Unpremult. Fusion has Alpha Multiply
and Alpha Divide, and a Post-Multiply switch on many tools.

## Check yourself {#check}

- **You see a thin dark line around a cutout. What might have happened?** It
  was multiplied twice, or multiplied over black and then read as straight.
- **How can you tell which kind you have?** Look at the colour alone. If soft
  edges fade to black, it is premultiplied.

## For developers {#dev}

Nodes that filter, such as Blur and Transform, expect premultiplied colour
too: otherwise they smear colour from where nothing is.
