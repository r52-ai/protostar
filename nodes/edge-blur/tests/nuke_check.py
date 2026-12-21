# SPDX-License-Identifier: MIT OR Apache-2.0
# Samples Nuke's EdgeBlur for EdgeBlur and prints them as JSON; nuke.json
# beside it came from this script. Run it from ProtoStar with
#   Nuke17.1.exe --indie -t nodes/edge-blur/tests/nuke_check.py > out.txt
# and take the line starting EDGEBLUR. The inputs are Expression nodes, so
# the test can make the same pixels: a grey pattern and a hard-edged box, in
# the alpha of a 64 x 64 format. EdgeBlur blurs alpha with alpha as its
# control channel, gaussian, quality 100 so it never shrinks the image.
# Then "spikes": a single pixel of alpha, blurred with every filter and a
# separate width and height, read across and down from it; the control
# channel is red, held at 0.5, so the edge amount is 1 and EdgeBlur is a
# plain blur. Then "edges": the grey pattern inside a Crop of [10, 10, 40,
# 40] without its black edge (Crop's crop off), and filling the format,
# each blurred by 3 with the alpha its own control: Nuke's bbox, and rows
# and columns read across the whole of it, past the input's edge. Four
# nodes, reused.
import json

import nuke

nuke.addFormat("64 64 1 protostar_edge_blur_64")
nuke.root()["format"].setValue("protostar_edge_blur_64")
bg = nuke.nodes.Constant()
bg["color"].setValue([0, 0, 0, 0])
ex = nuke.nodes.Expression()
ex.setInput(0, bg)
eb = nuke.nodes.EdgeBlur()
eb.setInput(0, ex)
eb["channels"].setValue("alpha")
eb["controlchannel"].setValue("rgba.alpha")
eb["filter"].setValue("gaussian")
eb["quality"].setValue(100)

INPUTS = {
    "grey": "((x*37+y*23)%11)/10.0",
    "box": "x>=28&&x<38&&y>=27&&y<35?1:0",
}
SETTINGS = [(1.0, 2.0), (2.5, 2.0), (3.0, 0.5), (3.0, 5.0), (6.3, 1.0), (6.3, 2.0)]
X0, Y0, W, H = 24, 24, 16, 16

cases = []
for name, expr in INPUTS.items():
    ex["expr3"].setValue(expr)
    for size, mult in SETTINGS:
        eb["size"].setValue(size)
        eb["edge_mult"].setValue(mult)
        rows = [[nuke.sample(eb, "rgba.alpha", x + 0.5, y + 0.5) for x in range(X0, X0 + W)] for y in range(Y0, Y0 + H)]
        cases.append({"input": name, "size": size, "edge_mult": mult, "alpha": rows})

ex["expr0"].setValue("0.5")
ex["expr3"].setValue("x==32&&y==32?1:0")
eb["controlchannel"].setValue("rgba.red")
eb["edge_mult"].setValue(2.0)
spikes = []
for f in ["box", "triangle", "quadratic", "gaussian"]:
    for w, h in [(3.0, 3.0), (4.3, 4.3), (2.5, 2.5), (5.0, 1.5)]:
        eb["filter"].setValue(f)
        eb["size"].setValue(w, 0)
        eb["size"].setValue(h, 1)
        across = [nuke.sample(eb, "rgba.alpha", x + 0.5, 32.5) for x in range(32, 42)]
        down = [nuke.sample(eb, "rgba.alpha", 32.5, y + 0.5) for y in range(32, 42)]
        spikes.append({"filter": f, "size": [w, h], "across": across, "down": down})

ex["expr0"].setValue("0")
ex["expr3"].setValue(INPUTS["grey"])
eb["controlchannel"].setValue("rgba.alpha")
eb["filter"].setValue("gaussian")
eb["size"].setValue(3.0)
eb["edge_mult"].setValue(2.0)
eb["crop"].setValue(True)
cr = nuke.nodes.Crop()
cr.setInput(0, ex)
cr["box"].setValue([10, 10, 40, 40])
cr["crop"].setValue(False)
edges = []
for name, source, window in [("cropped", cr, [10, 10, 40, 40]), ("full", ex, [0, 0, 64, 64])]:
    eb.setInput(0, source)
    b = eb.bbox()
    bbox = [int(b.x()), int(b.y()), int(b.x() + b.w()), int(b.y() + b.h())]
    row_y, col_x = window[1] + 3, window[0] + 2
    row = [nuke.sample(eb, "rgba.alpha", x + 0.5, row_y + 0.5) for x in range(bbox[0], bbox[2])]
    col = [nuke.sample(eb, "rgba.alpha", col_x + 0.5, y + 0.5) for y in range(bbox[1], bbox[3])]
    edges.append({"input": name, "window": window, "bbox": bbox, "row_y": row_y, "row": row, "col_x": col_x, "col": col})
out = {"inputs": INPUTS, "region": [X0, Y0, W, H], "cases": cases, "spikes": spikes, "edges": edges}
print("EDGEBLUR " + json.dumps(out))
