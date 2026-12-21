# SPDX-License-Identifier: MIT OR Apache-2.0
# Samples Nuke's Erode (filter), FilterErode with its box filter, for Erode
# and prints them as JSON; nuke.json beside it came from this script. Run
# it from ProtoStar with
#   Nuke17.1.exe --indie -t nodes/erode/tests/nuke_check.py > out.txt
# and take the line starting ERODE. The inputs are Expression nodes, so the
# test can make the same pixels: a grey pattern and a hard-edged box, in
# the alpha of a 64 x 64 format. Three nodes, reused.
import json

import nuke

nuke.addFormat("64 64 1 protostar_erode_64")
nuke.root()["format"].setValue("protostar_erode_64")
bg = nuke.nodes.Constant()
bg["color"].setValue([0, 0, 0, 0])
ex = nuke.nodes.Expression()
ex.setInput(0, bg)
fe = nuke.nodes.FilterErode()
fe.setInput(0, ex)
fe["channels"].setValue("rgba")
fe["filter"].setValue("box")

INPUTS = {
    "grey": "((x*37+y*23)%11)/10.0",
    "box": "x>=28&&x<38&&y>=27&&y<35?1:0",
}
SIZES = [0.3, 0.5, 1.0, 1.7, 2.0, -0.6, -1.0, -2.4]
X0, Y0, W, H = 24, 24, 16, 16

cases = []
for name, expr in INPUTS.items():
    ex["expr3"].setValue(expr)
    for size in SIZES:
        fe["size"].setValue(size)
        rows = [[nuke.sample(fe, "rgba.alpha", x + 0.5, y + 0.5) for x in range(X0, X0 + W)] for y in range(Y0, Y0 + H)]
        cases.append({"input": name, "size": size, "alpha": rows})
print("ERODE " + json.dumps({"inputs": INPUTS, "region": [X0, Y0, W, H], "cases": cases}))
