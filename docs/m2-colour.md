# Grade a shot and check its scopes

**M2 colour preview** · Use a build that includes Curves and HueCorrect to
open a comp that contains either node.

## Set up a comparison

1. Start with a Read or a finished Merge. Select it and press **3** to keep the input in Viewer slot 3.
2. Add **Curves** after it. Select Curves and press **2**.
3. Add **HueCorrect** after Curves. Select HueCorrect and press **1**.
4. Use the numbered **Viewer tabs** to compare. With a node selected, a number key reassigns that slot.
5. Open **Scopes** beside **View options**. In a narrow Viewer, use **View options → Show scopes**.

The working image passes through Curves and then HueCorrect. The Viewer
shows the result through its display transform. A Write connected after
HueCorrect includes the two corrections. Enable **Bake LUT** on that
Write only for a review that needs the display LUT baked in. Keep the
linear master free of the display transform. See [display LUTs](display-lut.md).

## Shape the tone

In **Curves → RGB**, click **Add**. For a fresh curve the new point is at
(0.5, 0.5). Set **Output** to 0.65 and compare slots 2 and 3. Select
**Blue** and pull its middle down slightly to warm the midtones.
The master runs before the channel curves. Check how **Outside** handles
highlights above the last point with the **HDR** plot range.
[Curves lesson](../nodes/curves/lesson.md)

## Change a colour

1. Return to slot 1 and select HueCorrect. Choose **Saturation** and click **Sample hue**.
2. Click a coloured pixel. The Viewer temporarily shows the node input on its selected layer. The sample uses that input before any display LUT. Grey pixels have no reliable hue.
3. Review the selected handle. **Cancel pick** or **Esc** discards it. Picking alone leaves pixels and undo history unchanged.
4. Drag down or type **Scale**. A value of 1 leaves the colour alone, 0 removes saturation and 2 doubles the chroma. On a neutral curve the first edit adds limiting points 30° to either side when there is room. Add closer points at 1 to tighten the range.
5. Try **Hue shift** in degrees or **Luminance** in stops. Positive rotation moves red toward yellow. At +1 stop linear light doubles. All three controls read the same incoming hue. The ends of the coloured strip meet at red.
6. Use the arrows to step between handles, **Remove** to delete a point and **Reset** to restore the selected adjustment. Dragging a point creates one undo step.

HueCorrect leaves alpha untouched. If two regions share a colour, use the
mask input to isolate the intended region. For premultiplied edges use
Premult in Divide mode before a nonlinear grade and Multiply mode after it.
Points are static. Keyframe **Mix** to fade the correction.
[HueCorrect lesson](../nodes/hue-correct/lesson.md)

## Read the scopes

**Working** reads RGB from the selected image layer before Viewer-only
controls. The label names its colour space. A ColourSpace node may change it.
**Display** measures the 8-bit Viewer image after channel selection, exposure,
OCIO view or native LUT, clamping and gamma. Bypassing the LUT changes
Display and leaves Working alone. Viewer labels and overlays are excluded.

| Scope | How to read it | Quick check |
| --- | --- | --- |
| Waveform · Y | Horizontal position matches the picture. Height is luminance in Working and luma in Display. Brighter traces mean more samples. | A left-to-right black-to-white ramp rises from bottom left to top right. |
| RGB parade | The picture runs left to right once for each of red, green and blue. | A neutral ramp has matching heights in all three sections. |
| Histogram · log | RGB values increase from left to right. Height shows the logarithm of the sample count. | A solid grey plate has one shared peak. |
| Vectorscope | Blue difference runs horizontally and red difference vertically. Grey sits at the centre. Coloured targets indicate full-scale RGB primaries and secondaries. | Desaturating green moves its trace toward the centre. |

Choose **All scopes** or enlarge one scope from the layout menu. **HDR**
expands the Working waveform, parade and histogram from 0–1 to −1 through 4.
Values beyond the selected range accumulate at the edges. Vectorscope
chroma uses a fixed ±0.65 scale. Luminance uses the layer's primaries via
OCIO when available, with Rec. 709 weights as a fallback. Display uses
Rec. 709 coefficients, including for a custom view.

- **Below 0 / Above 1** counts pixels where any working RGB channel exceeds that threshold. Above 1 can be valid scene-linear HDR.
- **At 0 / At 1** counts pixels where any displayed channel reaches that endpoint. A black or white patch can be intentional. A pixel can count at both ends.
- **Sampling** uses up to 384 × 216 positions in the visible picture at up to 10 updates per second. Zoom, pan and proxy resolution affect the sample. During a wipe the scopes read side A. The frame label shows which image was sampled.
- **Limits** include missed isolated pixels and thin features. Use full-resolution frame statistics and pixel probes for exact checks. Closing scopes stops sampling. Scope settings stay in the current Viewer session.

## Script a correction

Use `param.set` with 2–64 static `[input, output]` pairs in increasing
input order. For a Curves node named Look, lift the midtones on the
master RGB curve. Use `red`, `green` or `blue` to adjust just one channel.

```json
{"cmd":"param.set","node":"Look","param":"master","value":[[0,0],[0.18,0.24],[1,1]]}
```

For a HueCorrect node named Correct, remove saturation at green and
return to neutral at 90° and 150°. Inputs wrap at red. Use degrees from
0 up to, but excluding, 360. Outputs are a scale of 0–2 for `saturation`,
−180° to 180° for `hue` or −3 to 3 stops for `luminance`.

```json
{"cmd":"param.set","node":"Correct","param":"saturation","value":[[90,1],[120,0],[150,1]]}
```

## Reproduce the checks

With a working Windows build, run the synthetic tests from the repository root.

```powershell
cargo test --release --locked -p protostar-nodes --test hue_correct --test curves --test gpu
cargo test --release --locked -p protostar-app --lib --test rgb_curves --test colour_tools --test colour --test image_layers
```

For local footage, set `PROTOSTAR_COLOUR_REVIEW` to an absolute path to
a comp with HueCorrect in slot 1. Set `PROTOSTAR_APP_SHOTS` to an existing
private screenshot folder if desired. Run
`cargo test --release --locked -p protostar-app --test colour_tools colour_review_on_a_shot -- --ignored`.
The playback stress test accepts `PROTOSTAR_PLAY_COMP`, `PROTOSTAR_PLAY_COUNT`
and the optional flags `PROTOSTAR_PLAY_SCOPES` and `PROTOSTAR_PLAY_RESIZE`.
