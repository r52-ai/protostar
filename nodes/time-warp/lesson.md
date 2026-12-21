# TimeWarp

## Using it {#using}

For 59.94 stock in a 23.976 comp, enter 60000 and 1001 as the source rate. Set Start at to the destination frame and Source start to the first input frame. Each output step now advances 2.5 input frames. For reverse playback, use the last source frame and speed −1. Zero speed freezes it.

## The ideas {#ideas}

Nearest preserves a single exposure. Linear blend averages adjacent exposures and can ghost fast motion. Set First and Last when choosing Hold ends or Transparent. Input limits are in the frame coordinates arriving at this node, including earlier placement. Write audio runs at normal speed. Supply a retimed WAV for a speed change.

## In other apps {#aka}

Time remapping or a constant-speed retime.

## Checked against {#checked}

The generated inputs and expected pixels in `nodes/time-warp/tests/cases.toml` can be run offline with the creator node tests.
