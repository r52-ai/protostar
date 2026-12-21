# MatteGrade

## Using it {#using}

View the keyer's matte or the Roto output. Raise Black point to remove low coverage in the screen. Lower White point to fill holes in the subject. Check hair against both a dark and a light plate before committing.

Click **Measure coverage** for a snapshot of the output frame. The 32 bars run from clear to solid. Height uses a logarithmic scale so thin edges remain visible. Hover over a bar for its pixel count. Measure again after edits.

## The ideas {#ideas}

Alpha is mapped between the two points. Gamma adjusts the middle and Softness eases into the endpoints. Keep Clamp on for normal masks. All four output channels carry the same coverage. Reapply the matte to the foreground using CopyMatte.

## In other apps {#aka}

Levels on alpha, or a matte choker with soft clipping.

## Checked against {#checked}

The generated inputs and expected pixels in `nodes/matte-grade/tests/cases.toml` can be run offline with the creator node tests.
