# SPDX-License-Identifier: MIT OR Apache-2.0
# Samples Nuke's Premult and Unpremult for Premult, and prints them as
# JSON; nuke.json beside it came from this script. Run it from ProtoStar
# with
#   Nuke17.1.exe --indie -t nodes/premult/tests/nuke_check.py > out.txt
# and take the line starting PREMULT. The input is an Expression node, so
# the test can make the same pixels, in a 64 x 64 format: colour running
# below 0 and above 1, and an alpha from -0.5 to 1.5, 0 and 1 among them.
import json

import nuke

nuke.addFormat("64 64 1 protostar_premult_64")
nuke.root()["format"].setValue("protostar_premult_64")
IMAGE = [
    "((x*37+y*23)%18)/10.0-0.3",
    "((x*13+y*29)%17)/10.0-0.2",
    "((x*7+y*11)%15)/10.0",
    "((x*19+y*5)%21)/10.0-0.5",
]
bg = nuke.nodes.Constant()
bg["color"].setValue([0, 0, 0, 0])
img = nuke.nodes.Expression()
img.setInput(0, bg)
for i, e in enumerate(IMAGE):
    img["expr%d" % i].setValue(e)
pm = nuke.nodes.Premult()
pm.setInput(0, img)
up = nuke.nodes.Unpremult()
up.setInput(0, img)

X0, Y0, W, H = 24, 24, 16, 16
CHANNELS = ["rgba.red", "rgba.green", "rgba.blue", "rgba.alpha"]
cases = []
for mode, node in [("multiply", pm), ("divide", up)]:
    rows = [
        [[nuke.sample(node, c, x + 0.5, y + 0.5) for c in CHANNELS] for x in range(X0, X0 + W)]
        for y in range(Y0, Y0 + H)
    ]
    cases.append({"mode": mode, "rgba": rows})
print("PREMULT " + json.dumps({"image": IMAGE, "region": [X0, Y0, W, H], "cases": cases}))
