# Pixels are light

Each pixel holds three numbers: how much red, green and blue light there is.
In ProtoStar those numbers really are amounts of light. That one choice is
why blurs, glows and lamps behave as they do in the world.

## The ideas {#ideas}

### Twice the number, twice the light {#linear}

A pixel of 0.4 gives off twice the light of a pixel of 0.2. Numbers like that
are called **linear**, or scene-linear. Zero is no light at all. There is no
top: a lamp can be 8 and the sun far more.

### Stops {#stops}

![Each patch has twice the light of the one before it. The middle one, 0.18, is mid grey.](stops.jpg)

Your eye doesn't count light evenly. Each patch above has twice the light of
the last, yet the steps look about equal. Photographers call each doubling a
**stop**. One stop up is times 2, one stop down is times 0.5.

This is also why mid grey is **0.18** and not 0.5. A grey card gives back
about 18% of the light that falls on it, and it looks halfway to white.

### Light adds up {#adding}

![Max keeps only the brighter lamp](max.jpg)
![Plus adds the light of both](plus.jpg)

Point two lamps at one spot and the spot gets the light of both. So to add
light to a comp you add: Plus, not Max. It comes out right only because the
numbers are linear.

## Try it {#try}

Two lamps overlap on a dark wall, joined with Max. Look at the hard edge
where one takes over from the other. Set the Operation of `AddLamps` to Plus
and the edge melts away.

Then make the picture one stop brighter: set the Multiply of `Exposure` to 2.

## In other apps {#aka}

Nuke and Fusion work in linear light when their files are read correctly.
After Effects does it only if you ask: turn on *Linearize Working Space* in
the project's colour settings, and use 32 bits per channel.

## Check yourself {#check}

- **A lamp reads 0.5. You want it two stops brighter. What number?** 2. Two
  doublings: 0.5, 1, 2.
- **A pixel reads 4 and looks white. Is it broken?** No. It is brighter than
  the screen can show. Lower the exposure and its colour comes back.

## For developers {#dev}

Pixels are 32-bit floats in the comp's working space, ACEScg unless you
change it. The rules are in `docs/protostar-reference.md`.
