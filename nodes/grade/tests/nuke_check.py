# SPDX-License-Identifier: MIT OR Apache-2.0
# Samples Nuke's Grade for a set of inputs and settings, and prints them as JSON.
# The numbers in nuke.json beside it came from this script (carried over from
# r52Protostar, where they sat in grade.rs). Run it from ProtoStar with
#   Nuke17.1.exe --indie -t nodes/grade/tests/nuke_check.py
# It uses two nodes and reuses them, which keeps within Indie's limit on Python.
import json

import nuke

c = nuke.nodes.Constant()
g = nuke.nodes.Grade()
g.setInput(0, c)
INPUTS = [-0.2, 0.0, 0.05, 0.18, 0.5, 0.8, 1.0, 3.0]
CASES = {
    "default": {},
    "all": {"blackpoint": 0.05, "whitepoint": 0.8, "black": 0.1, "white": 1.2,
            "multiply": 1.5, "add": 0.02, "gamma": 1.25},
    "gamma_half": {"gamma": 0.5},
    "lift_no_clamp": {"black": -0.3, "black_clamp": False},
    "white_clamp": {"white": 2.0, "white_clamp": True},
    "points": {"blackpoint": 0.1, "whitepoint": 0.9, "black": 0.2, "white": 2.0},
}
DEFAULTS = {"blackpoint": 0.0, "whitepoint": 1.0, "black": 0.0, "white": 1.0, "multiply": 1.0,
            "add": 0.0, "gamma": 1.0, "black_clamp": True, "white_clamp": False}
out = {}
for name, case in CASES.items():
    for k, v in DEFAULTS.items():
        g[k].setValue(case.get(k, v))
    row = []
    for v in INPUTS:
        c["color"].setValue([v, v, v, 1.0])
        row.append(nuke.sample(g, "rgba.red", 10.5, 10.5))
    out[name] = row
print("RESULT " + json.dumps({"inputs": INPUTS, "cases": CASES, "out": out}))

# Contrast: Nuke's Grade has none, so ColorCorrect's master contrast, alone.
# ColorCorrect has no pivot knob; these show where its centre is. (Its gamma
# comes before its gain, Grade's after, so nothing else is compared.)
cc = nuke.nodes.ColorCorrect()
cc.setInput(0, c)
CONTRAST_INPUTS = [-0.2, 0.0, 0.01, 0.05, 0.18, 0.5, 0.8, 1.0, 3.0, 20.0]
CONTRASTS = [0.5, 0.8, 1.3, 2.0]
contrast = {}
for k in CONTRASTS:
    cc["contrast"].setValue(k)
    row = []
    for v in CONTRAST_INPUTS:
        c["color"].setValue([v, v, v, 1.0])
        row.append(nuke.sample(cc, "rgba.red", 10.5, 10.5))
    contrast[str(k)] = row
print("CONTRAST " + json.dumps({"inputs": CONTRAST_INPUTS, "out": contrast}))
