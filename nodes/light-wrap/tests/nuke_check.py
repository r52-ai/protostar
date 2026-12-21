# SPDX-License-Identifier: MIT OR Apache-2.0
# Samples Nuke's LightWrap gizmo for LightWrap, and prints it as JSON;
# nuke.json beside it came from this script. Run it from ProtoStar with
#   Nuke17.1.exe --indie -t nodes/light-wrap/tests/nuke_check.py > out.txt
# and take the line starting LIGHTWRAP. The inputs are Expression nodes, so
# the test can make the same pixels, in a 64 x 64 format: A, a soft disc of
# premultiplied colour, and B, a background whose colour runs above 1. The
# gizmo's "Generate wrap only" gives the wrap alone, which the node adds to
# its input; one case leaves it off to show the wrap is added.
import json

import nuke

nuke.addFormat("64 64 1 protostar_light_wrap_64")
nuke.root()["format"].setValue("protostar_light_wrap_64")
DISC = "clamp((18-sqrt(pow(x-31.5,2)+pow(y-31.5,2)))/4)"
FG = ["0.3*" + DISC, "0.2*" + DISC, "0.1*" + DISC, DISC]
BG = [
    "((x*37+y*23)%18)/10.0",
    "((x*13+y*29)%17)/10.0",
    "((x*7+y*11)%15)/10.0",
    "1",
]
bg = nuke.nodes.Constant()
bg["color"].setValue([0, 0, 0, 0])
fg = nuke.nodes.Expression()
fg.setInput(0, bg)
b = nuke.nodes.Expression()
b.setInput(0, bg)
for i in range(4):
    fg["expr%d" % i].setValue(FG[i])
    b["expr%d" % i].setValue(BG[i])
lw = nuke.nodes.LightWrap()
lw.setInput(0, fg)
lw.setInput(1, b)

DEFAULTS = {"Intensity": 1.0, "Diffuse": 15.0, "FGBlur": 1.0, "BGBlur": 0.0, "Saturation": 1.0,
            "LumaTolerance": 0.0, "onlywrap": True, "disableluma": False, "enableglow": False}
CASES = [
    {},
    {"Diffuse": 5.0, "FGBlur": 3.0, "BGBlur": 2.0, "LumaTolerance": 0.3, "Saturation": 0.5, "Intensity": 2.0},
    {"Diffuse": 4.0, "disableluma": True},
    {"Diffuse": 6.0, "enableglow": True},
    {"Diffuse": 3.0, "onlywrap": False},
    {"Diffuse": 25.0},
]
X0, Y0, W, H = 4, 20, 32, 24
CHANNELS = ["rgba.red", "rgba.green", "rgba.blue", "rgba.alpha"]


cases = []
for case in CASES:
    settings = dict(DEFAULTS, **case)
    for k, v in settings.items():
        lw[k].setValue(v)
    rows = [
        [[nuke.sample(lw, c, x + 0.5, y + 0.5) for c in CHANNELS] for x in range(X0, X0 + W)]
        for y in range(Y0, Y0 + H)
    ]
    bb = lw.bbox()
    cases.append({"settings": settings, "bbox": [bb.x(), bb.y(), bb.x() + bb.w(), bb.y() + bb.h()], "rgba": rows})

# The spread past 15 pixels: Nuke's Blur shrinks the image for a blur
# wider than its quality (15) and our blur doesn't, so the last case
# differs a little. A Blur of the background's red, size 25, at quality 15
# and at 1000 shows it is only that.
bl = nuke.nodes.Blur()
bl.setInput(0, b)
bl["size"].setValue(25)
quality = {}
for q in [15, 1000]:
    bl["quality"].setValue(q)
    quality[str(q)] = [[nuke.sample(bl, "rgba.red", x + 0.5, y + 0.5) for x in range(X0, X0 + W)] for y in range(Y0, Y0 + H)]
print("LIGHTWRAP " + json.dumps({"fg": FG, "bg": BG, "region": [X0, Y0, W, H], "cases": cases, "blur25": quality}))
