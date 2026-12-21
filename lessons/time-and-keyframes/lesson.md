# Time and keyframes

A shot isn't one picture but hundreds. Any setting can change over time, and
most of what feels right or wrong about a move is in *how* it changes.

## The ideas {#ideas}

### Frames and rate {#frames}

Film runs at 24 **frames** a second. So 24 frames last one second, and 12
last half. A quick move for a title takes 10 to 20 frames. Set the rate to
the plate's before anything else: it is hard to change later.

### Keys {#keys}

A **key** says: at this frame, this setting has this value. Set two, and
ProtoStar fills in every frame between them. You don't animate frames, only
the moments that matter.

The **diamond** beside a setting adds a key at the frame you are on. Once a
setting has keys, changing it on another frame adds a key there. A setting
with no diamond, such as a menu or a file, stays the same for the whole shot.

### Ease {#ease}

![Frame 7: just getting going](f07.jpg)
![Frame 12: halfway there, and fastest](f12.jpg)
![Frame 24: at rest](f24.jpg)

Between two plain keys a thing starts and stops dead, like a machine. Real
things take time to get going and to slow down. **Easing** a key makes the
value arrive gently. Select keys and press F9.

The Timeline has four ways to go from key to key: **Linear** goes steadily,
**Ease** slows into and out of a key, **Smooth** passes through without a
corner, and **Hold** keeps the value and then jumps. **Curves** draws the
change: steep is fast, and flat is still.

### A clip's length is not a key {#length}

A node's **bar** in the Timeline is the frames it makes a picture on, or
takes effect on. Trim its ends to change when it starts and stops. Its keys
change how it looks in between. The **In** and **Out** on the ruler are a
third thing: the part you play, which changes nothing in the comp.

### Fewer keys {#fewer}

When a move looks wrong, beginners add keys. Remove them instead. Two eased
keys usually beat ten plain ones, and they can still be changed next week.

## Try it {#try}

Bring the title card in over one second.

1. Go to frame 1. On `Slide`, key Translate at -800, 0.
2. Go to frame 24. Set Translate to 0, 0.
3. Play it. It starts and stops dead.
4. Select both keys in the Timeline and press F9. Play it again.

## In other apps {#aka}

After Effects: the stopwatch beside a setting, and Easy Ease, also on F9 ·
Nuke: *Set key* in a knob's menu, and the Curve Editor · Fusion: Animate in
a setting's menu, and the Spline Editor

## Check yourself {#check}

- **At 24 frames a second, how long is it from frame 1 to frame 49?** Two
  seconds: 48 steps.
- **A cloud drifts across the whole shot. Should its keys be eased?** No. It
  was moving before the shot began and goes on after it.

## For developers {#dev}

How values are worked out between keys is in `design/specs/data-model.md`.
