# Check a lens

**The idea:** straighten a distorted calibration chart, put the lens back
and compare the correction with a second route through a coordinate map.
The chart is generated in the `Grid` group. No downloads are needed.

1. Click the Viewer tabs **2 Plate** and **1 Correct**. Watch the curves
   straighten. The four rings, A through D, make flips easy to see.
   The synthetic camera in `Plate` uses K1 = 0.22 and K2 = −0.02.
2. Select `Correct`, turn on **Viewer grid** and set **Distortion K1**
   to 0. Watch the outer lines bend. Return K1 to 0.22. Leave **Edges K2**
   at −0.02. Set **Output** to **Valid area** to find the pixels missing
   at the corners. Switch back to **Image**.
3. Compare **3 Restore** with **2 Plate**. `Restore` applies the opposite
   direction with the same coefficients. The grid should line up. Two
   passes of filtering will soften fine detail near the edge.
4. Compare **4 ViaMap** with **1 Correct**. `LensUV` generates float UV
   positions from the same settings. `ViaMap` uses the distorted plate
   as Source. Select it and try **Top left** for Origin. The image flips.
   Restore **Bottom left**.
5. To build the branches yourself, start from one LensDistortion and use
   **Add redistort** or **Create ST map**. Select that map and choose
   **Apply to source**. Each action adds one node. Use Undo to remove it.

The example links K1, K2 and centre on both branches to `Correct`.
Leave its output on **Image** when inspecting `Restore`. The Viewer grid
is a straight reference and never appears in the rendered image.
