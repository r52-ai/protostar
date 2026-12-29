# Shape out-of-focus lights

**The idea:** change the outline of a blurred light in `Iris`, then
animate the distance that stays sharp in `FocusPull`.

The **Lights** group makes an HDR night scene from shapes. The amber
lamps are on the left and the blue lamps are on the right.

1. Click **3 Lights** to see the sharp source. Switch between **2 Round**
   and **1 Iris**. Compare the outline of each highlight at the same size.
2. With **1 Iris** showing, select **Iris** in the graph. Try **Pentagon**,
   **Hexagon** and **Anamorphic**. The small preview in Properties shows
   the silhouette at a constant size. Each preset takes one Undo.
3. Choose **Hexagon**. Try **Rotation** at 30 degrees, then move
   **Roundness** toward 1. Try **Iris aspect** at 0.5 for a tall shape
   or 2 for a wide one. **Size** controls the long radius in pixels.
4. Choose **4 FocusPull**, select **FocusPull** and play 1001–1041.
   The left lamps are sharp at 1001. The right lamps come into focus at
   1018 and stay sharp through 1024. At 1041 focus returns to the left.
   Scrub to see where each group of lamps becomes sharp.
5. Inspect **Range**, a depth ramp with values 2 on the left and 4 on
   the right. FocusPull uses the red channel of its rgba layer. A
   production EXR can supply a dedicated depth layer instead.

Use scene-linear highlights to see the shape clearly. A display LUT can
change how bright they look. It does not change the depth input. Defocus
and merge separate foreground and background elements for large focus
changes where hidden detail matters.
