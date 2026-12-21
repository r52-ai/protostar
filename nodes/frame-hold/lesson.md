# FrameHold

FrameHold freezes what comes in on one frame, for the whole shot: a clean
frame to patch from, a texture that shouldn't move, a freeze at the end of a
move. With a step it makes time jump instead, so each frame stays for two,
three or more.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| First frame | frame | The frame to hold. With Increment, where the steps start from. |
| Increment | step | 0 holds one frame. 2 shows every second frame twice, which animators call "on twos". |

## The ideas {#ideas}

### A held frame is a still

Whatever frame the comp is on, FrameHold asks its input for the same one.
Everything upstream stops, its keys and its grain with it. That last part
gives holds away: real footage crawls with grain, a held frame doesn't. Put
a [Grain](../grain/lesson.md) after the hold, so the still has grain that
moves.

### Steps

With a step of `n`, time goes on in jumps of `n`:

```
frame shown = frame + n × floor((f − frame) / n)
```

With First frame 1001 and Increment 4, frames 1001 to 1004 show 1001, and 1005 to 1008
show 1005. Before 1001 the steps carry on backwards.

### Holding is cheap

The held frame is worked out once and kept, so a FrameHold after something
slow, where the input really is still, makes the whole shot faster.

## In other apps {#aka}

Nuke: FrameHold · After Effects: Freeze Frame, Posterize Time · Fusion:
Time Stretcher with a flat curve

## Checked against {#checked}

Not checked against another app: the test
`crates/protostar-nodes/tests/time.rs` renders numbered frames through it.
