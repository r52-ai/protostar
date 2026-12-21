# SPDX-License-Identifier: MIT OR Apache-2.0
# Samples Nuke's Copy (rgba.alpha from A to rgba.alpha) and Premult after
# it, for CopyMatte, and prints them as JSON; nuke.json beside it came from
# this script. Run it from ProtoStar with
#   Nuke17.1.exe --indie -t nodes/copy-matte/tests/nuke_check.py > out.txt
# and take the line starting COPYMATTE. The inputs are Expression nodes, so
# the test can make the same pixels, in a 64 x 64 format: an image whose
# colour runs below 0 and above 1, and a matte that does too, cropped to
# box, so the region sampled runs past the matte's bounding box.
import json

import nuke

nuke.addFormat("64 64 1 protostar_copy_matte_64")
nuke.root()["format"].setValue("protostar_copy_matte_64")
IMAGE = [
    "((x*37+y*23)%18)/10.0-0.3",
    "((x*13+y*29)%17)/10.0-0.2",
    "((x*7+y*11)%15)/10.0",
    "0.7",
]
MATTE = "((x*19+y*5)%16)/10.0-0.3"
BOX = [6, 6, 58, 58]
bg = nuke.nodes.Constant()
bg["color"].setValue([0, 0, 0, 0])
img = nuke.nodes.Expression()
img.setInput(0, bg)
for i, e in enumerate(IMAGE):
    img["expr%d" % i].setValue(e)
mat = nuke.nodes.Expression()
mat.setInput(0, bg)
mat["expr3"].setValue(MATTE)
crop = nuke.nodes.Crop()
crop.setInput(0, mat)
crop["box"].setValue(BOX)
# Input 0 of Copy is B, the image; input 1 is A, the matte.
cp = nuke.nodes.Copy()
cp.setInput(0, img)
cp.setInput(1, crop)
cp["from0"].setValue("rgba.alpha")
cp["to0"].setValue("rgba.alpha")
pm = nuke.nodes.Premult()
pm.setInput(0, cp)

X0, Y0, W, H = 0, 0, 16, 16
CHANNELS = ["rgba.red", "rgba.green", "rgba.blue", "rgba.alpha"]
cases = []
for premultiply, node in [(False, cp), (True, pm)]:
    rows = [
        [[nuke.sample(node, c, x + 0.5, y + 0.5) for c in CHANNELS] for x in range(X0, X0 + W)]
        for y in range(Y0, Y0 + H)
    ]
    b = node.bbox()
    cases.append({"premultiply": premultiply, "bbox": [b.x(), b.y(), b.x() + b.w(), b.y() + b.h()], "rgba": rows})
print("COPYMATTE " + json.dumps({"image": IMAGE, "matte": MATTE, "box": BOX, "region": [X0, Y0, W, H], "cases": cases}))
