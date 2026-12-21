# SPDX-License-Identifier: MIT OR Apache-2.0
# Renders Nuke's Transform for a set of cases, as float EXRs in nuke/ beside
# this script, with cases.json listing each case's settings. The
# matches_nuke test in crates/protostar-nodes/tests/transform.rs compares
# ProtoStar's output with each file, pixel by pixel.
#
#   Nuke17.1.exe --indie -t nodes/transform/tests/nuke_check.py
#
# First it makes the input, nuke/input.exr: a 32 x 24 image with sharp detail
# in every channel, so filters and positions show. It reuses a few nodes, which
# keeps within Indie's limit on Python.
import json
import os

import nuke

HERE = os.path.dirname(os.path.abspath(__file__)).replace("\\", "/")
OUT = HERE + "/nuke"

nuke.addFormat("32 24 1 resample_test")
c = nuke.nodes.Constant(format="resample_test", color=[0, 0, 0, 0])
e = nuke.nodes.Expression()
e.setInput(0, c)
e["expr0"].setValue("fmod(x*37+y*61, 97)/96")
e["expr1"].setValue("fmod(x*13+y*29, 31)/30")
e["expr2"].setValue("x==10 && y==7 ? 4 : fmod(x+y, 2)*0.5")
e["expr3"].setValue("x < 28 ? 1 : 0")
w = nuke.nodes.Write()
w.setInput(0, e)
w["file_type"].setValue("exr")
w["datatype"].setValue("32 bit float")
w["compression"].setValue("none")
w["channels"].setValue("rgba")
w["file"].setValue(OUT + "/input.exr")
nuke.execute(w, 1, 1)

r = nuke.nodes.Read(file=OUT + "/input.exr")
t = nuke.nodes.Transform()
t.setInput(0, r)
w.setInput(0, t)

DEFAULTS = {"translate": [0, 0], "rotate": 0, "scale": [1, 1], "skewX": 0, "skewY": 0,
            "center": [16, 12], "filter": "Cubic"}
CASES = {"translate_whole": {"translate": [3, 2]},
         "rotate_30": {"rotate": 30},
         "scale_up_2": {"scale": [2, 2]},
         "scale_down_half": {"scale": [0.5, 0.5]},
         "scale_down_03_rotate_20": {"scale": [0.3, 0.3], "rotate": 20},
         "scale_xy": {"scale": [1.5, 0.75]},
         "skew_x": {"skewX": 0.3},
         "skew_y": {"skewY": -0.2},
         "combined": {"translate": [4, -3], "rotate": 15, "scale": [1.2, 0.9], "skewX": 0.1, "center": [10, 8]}}
for f in ["Impulse", "Cubic", "Keys", "Simon", "Rifman", "Mitchell", "Parzen", "Notch", "Lanczos4", "Lanczos6", "Sinc4"]:
    CASES["half_pixel_" + f.lower()] = {"translate": [0.5, 0.25], "filter": f}
    CASES["down_" + f.lower()] = {"scale": [0.4, 0.4], "filter": f}

for name, case in CASES.items():
    for k, v in DEFAULTS.items():
        t[k].setValue(case.get(k, v))
    w["file"].setValue(OUT + "/" + name + ".exr")
    nuke.execute(w, 1, 1)

with open(OUT + "/cases.json", "w") as f:
    json.dump({"nuke": nuke.NUKE_VERSION_STRING, "defaults": DEFAULTS, "cases": CASES}, f, indent=1)
print("WROTE %d cases" % len(CASES))
