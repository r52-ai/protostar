# SPDX-License-Identifier: MIT OR Apache-2.0
# Samples Nuke's ChannelMerge and Invert on alpha, the garbage matte taken
# away with a Clamp into ChannelMerge's stencil, for MatteOp, and prints
# them as JSON; nuke.json beside it came from this script. Run it from
# ProtoStar with
#   Nuke17.1.exe --indie -t nodes/matte-op/tests/nuke_check.py > out.txt
# and take the line starting MATTEOP. The inputs are Expression nodes, so
# the test can make the same pixels: three patterns in the alpha of a
# 64 x 64 format, running below 0 and above 1.
import json

import nuke

nuke.addFormat("64 64 1 protostar_matte_op_64")
nuke.root()["format"].setValue("protostar_matte_op_64")
INPUTS = {
    "a": "((x*37+y*23)%18)/10.0-0.3",
    "b": "((x*13+y*29)%17)/10.0-0.2",
    "garbage": "((x*7+y*11)%15)/10.0-0.2",
}
bg = nuke.nodes.Constant()
bg["color"].setValue([0, 0, 0, 0])
ex = {}
for name, expr in INPUTS.items():
    e = nuke.nodes.Expression()
    e.setInput(0, bg)
    e["expr3"].setValue(expr)
    ex[name] = e

# Input 0 of ChannelMerge is B, input 1 is A.
cm = nuke.nodes.ChannelMerge()
cm.setInput(0, ex["b"])
cm.setInput(1, ex["a"])
inv = nuke.nodes.Invert()
inv.setInput(0, ex["a"])
inv["channels"].setValue("alpha")
clamp = nuke.nodes.Clamp()
clamp.setInput(0, ex["garbage"])
clamp["channels"].setValue("alpha")
stencil = nuke.nodes.ChannelMerge()
stencil.setInput(1, clamp)
stencil["operation"].setValue("stencil")

# Our op names, and Nuke's.
OPS = {"max": "max", "min": "min", "multiply": "multiply", "subtract": "minus", "invert": None}
X0, Y0, W, H = 24, 24, 16, 16

cases = []
for op, theirs in OPS.items():
    if theirs is None:
        result = inv
    else:
        cm["operation"].setValue(theirs)
        result = cm
    stencil.setInput(0, result)
    for garbage in [False, True]:
        node = stencil if garbage else result
        rows = [[nuke.sample(node, "rgba.alpha", x + 0.5, y + 0.5) for x in range(X0, X0 + W)] for y in range(Y0, Y0 + H)]
        cases.append({"op": op, "garbage": garbage, "alpha": rows})
print("MATTEOP " + json.dumps({"inputs": INPUTS, "region": [X0, Y0, W, H], "cases": cases}))
