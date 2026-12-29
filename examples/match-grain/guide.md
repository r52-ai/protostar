# Match grain on a repair

**The idea:** sample the original plate and use `Match` to put grain
back only on the repair.

On the right, the clean patch covers the plate's moving grain. Match its
texture to the left panel. All material is generated inside the comp.

1. Pause at frame 1001 with **1 Result** showing. Select **Match** in
   the graph. It is a Grain node feeding just the repair.
2. Choose **Sample Viewer**. Move the square over the middle of the teal
   frame on the **left**, clear of the border and screw heads. Click once.
   Shift-click uses a smaller patch. Escape cancels.
3. Compare **Plate** with **Proposed**. Both show only the fine detail,
   boosted equally. No settings have changed yet. Choose **Apply match**.
4. Click **2 Before**, then **1 Result**. Watch the smooth area on the
   right disappear. Zoom to 100% or more and play frames 1001–1024.
   The grain should change every frame without a frozen square.
5. Try **3 Plate** to see the underlying reference. **4 Match** isolates
   the repair. Undo once to return to a smooth patch. Try sampling the
   smooth patch itself to see the no-grain warning.

For your own footage, put Grain on a smooth repair or insert. Show the
source plate or a composite containing a flat, opaque region at similar
brightness. Pick that region, apply the match and adjust Amount if needed.
Keep Through alpha enabled to preserve transparent pixels. A single patch
measures strength at one exposure. Adjust Intensity and Black for a wider
brightness range. Use a different Seed from the plate.
