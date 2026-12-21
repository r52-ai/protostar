# SPDX-License-Identifier: MIT OR Apache-2.0
# Samples Nuke's IBKGizmo (IBKGizmoV3) for the Keyer and prints them as
# JSON; nuke.json beside it came from this script. Run it from ProtoStar with
#   Nuke17.1.exe --indie -t nodes/keyer/tests/nuke_check.py > out.txt
# and take the line starting KEYER. Three nodes, reused, which keeps within
# Indie's limit on Python: a Constant as the plate, one as the clean plate
# (IBK's c input), and the IBKGizmo, its other knobs at their defaults.
import json

import nuke

fg = nuke.nodes.Constant()
cp = nuke.nodes.Constant()
ibk = nuke.nodes.IBKGizmoV3()
ibk.setInput(0, fg)
ibk.setInput(1, cp)

GREEN = [0.1, 0.6, 0.15]
BLUE = [0.1, 0.2, 0.7]
PLATES = [
    [0.1, 0.6, 0.15], [0.5, 0.5, 0.5], [0.8, 0.3, 0.2], [0.2, 0.4, 0.1], [0.1, 0.5, 0.15],
    [0.3, 0.6, 0.2], [0.05, 0.7, 0.1], [0.0, 0.0, 0.0], [1.0, 1.0, 1.0], [0.1, 0.35, 0.15],
    [0.2, 0.2, 0.8], [0.5, 0.9, 0.1], [0.05, 0.5, 0.15], [0.3, 0.7, 0.5], [-0.1, 0.3, 0.1],
    [2.0, 1.5, 0.5], [0.1, 0.25, 0.6], [0.3, 0.3, 0.5], [0.6, 0.5, 0.4],
]
SETTINGS = [
    {"screen": "green", "screen_colour": GREEN},
    {"screen": "green", "screen_colour": GREEN, "red_weight": 1.0, "other_weight": 0.0},
    {"screen": "green", "screen_colour": GREEN, "red_weight": 0.0, "other_weight": 1.0},
    {"screen": "green", "screen_colour": GREEN, "red_weight": 0.3, "other_weight": 0.8},
    {"screen": "green", "screen_colour": GREEN, "subtract": False},
    {"screen": "blue", "screen_colour": BLUE},
    {"screen": "blue", "screen_colour": BLUE, "red_weight": 0.2, "other_weight": 0.9, "subtract": False},
    {"screen": "green", "clean_plate": [0.12, 0.55, 0.2]},
    {"screen": "blue", "clean_plate": [0.08, 0.25, 0.65]},
]

cases = []
for s in SETTINGS:
    ibk["red_weight"].setValue(s.get("red_weight", 0.5))
    ibk["blue_green_weight"].setValue(s.get("other_weight", 0.5))
    ibk["ss"].setValue(s.get("subtract", True))
    if "clean_plate" in s:
        ibk["st"].setValue("C-green" if s["screen"] == "green" else "C-blue")
        cp["color"].setValue(s["clean_plate"] + [1.0])
    else:
        ibk["st"].setValue("pick")
        ibk["colour"].setValue(s["screen_colour"])
    out = []
    for p in PLATES:
        fg["color"].setValue(p + [1.0])
        out.append([nuke.sample(ibk, ch, 5.5, 5.5) for ch in ("rgba.red", "rgba.green", "rgba.blue", "rgba.alpha")])
    cases.append({"params": s, "out": out})
print("KEYER " + json.dumps({"plates": PLATES, "cases": cases}))
