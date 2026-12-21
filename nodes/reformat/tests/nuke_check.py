# SPDX-License-Identifier: MIT OR Apache-2.0
# Renders Nuke's Reformat for a set of cases, as float EXRs in nuke/ beside
# this script, with cases.json listing each case's settings. The
# matches_nuke test in crates/protostar-nodes/tests/reformat.rs compares
# ProtoStar's output with each file.
#
#   Nuke17.1.exe --indie -t nodes/reformat/tests/nuke_check.py
#
# The input is Transform's: nodes/transform/tests/nuke/input.exr, 32 x 24.
import json
import os

import nuke

HERE = os.path.dirname(os.path.abspath(__file__)).replace("\\", "/")
OUT = HERE + "/nuke"
if not os.path.isdir(OUT):
    os.makedirs(OUT)

r = nuke.nodes.Read(file=HERE + "/../../transform/tests/nuke/input.exr")
f = nuke.nodes.Reformat()
f.setInput(0, r)
f["type"].setValue("to box")
f["box_fixed"].setValue(True)
f["center"].setValue(True)
f["black_outside"].setValue(True)
w = nuke.nodes.Write()
w.setInput(0, f)
w["file_type"].setValue("exr")
w["datatype"].setValue("32 bit float")
w["compression"].setValue("none")
w["channels"].setValue("rgba")

CASES = {"fit_up": {"size": [48, 48], "resize": "fit"},
         "fill_up": {"size": [48, 48], "resize": "fill"},
         "fit_down": {"size": [20, 20], "resize": "fit"},
         "fill_down": {"size": [20, 20], "resize": "fill"},
         "fit_wide": {"size": [64, 24], "resize": "fit"},
         "none_bigger": {"size": [40, 30], "resize": "none"},
         "none_odd": {"size": [35, 27], "resize": "none"},
         "none_smaller": {"size": [20, 16], "resize": "none"},
         "fit_down_impulse": {"size": [22, 22], "resize": "fit", "filter": "Impulse"},
         "fill_up_keys": {"size": [40, 40], "resize": "fill", "filter": "Keys"}}

for name, case in CASES.items():
    f["box_width"].setValue(case["size"][0])
    f["box_height"].setValue(case["size"][1])
    f["resize"].setValue(case["resize"])
    f["filter"].setValue(case.get("filter", "Cubic"))
    w["file"].setValue(OUT + "/" + name + ".exr")
    nuke.execute(w, 1, 1)

with open(OUT + "/cases.json", "w") as fh:
    json.dump({"nuke": nuke.NUKE_VERSION_STRING, "cases": CASES}, fh, indent=1)
print("WROTE %d cases" % len(CASES))
