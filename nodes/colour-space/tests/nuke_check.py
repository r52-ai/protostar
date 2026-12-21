# SPDX-License-Identifier: MIT OR Apache-2.0
# Samples Nuke's OCIOColorSpace for colours converted between ACEScg and each
# other space ColorSpace offers, and writes them to nuke_samples.json beside
# this script (carried over from r52Protostar; ProtoStar keeps the result as
# nuke.json, with a "how" note added).
#
# Nuke's own default config (nuke-default) has no ACES spaces, so run Nuke with
# the ACES CG config it ships, set through the OCIO environment variable:
#
#   OCIO="C:/Program Files/Nuke17.1v3/plugins/OCIOConfigs/configs/fn-nuke_cg-config-v2.2.0_aces-v1.3_ocio-v2.4.ocio" \
#     Nuke17.1.exe --indie -t nodes/colour-space/tests/nuke_check.py
#
# It uses two nodes and reuses them, which keeps within Indie's limit on Python.
import json
import os

import nuke

SPACES = [
    "ACES2065-1",
    "ACEScct",
    "Linear Rec.709 (sRGB)",
    "sRGB Encoded Rec.709 (sRGB)",
    "Gamma 2.2 Encoded Rec.709",
    "Gamma 2.4 Encoded Rec.709",
]
COLOURS = [
    [0.18, 0.18, 0.18],
    [0.8, 0.2, 0.05],
    [0.02, 0.5, 0.9],
    [2.5, 1.0, 0.3],
    [-0.05, 0.01, 0.003],
    [0.001, 0.0, 0.0001],
]

c = nuke.nodes.Constant()
cs = nuke.nodes.OCIOColorSpace()
cs.setInput(0, c)
cases = []
for space in SPACES:
    for src, dst in (("ACEScg", space), (space, "ACEScg")):
        cs["in_colorspace"].setValue(src)
        cs["out_colorspace"].setValue(dst)
        out = []
        for rgb in COLOURS:
            c["color"].setValue(rgb + [1.0])
            out.append([nuke.sample(cs, ch, 10.5, 10.5) for ch in ("rgba.red", "rgba.green", "rgba.blue")])
        cases.append({"from": src, "to": dst, "out": out})

result = {
    "nuke": nuke.NUKE_VERSION_STRING,
    "config": os.path.basename(os.environ.get("OCIO", "")),
    "colours": COLOURS,
    "cases": cases,
}
path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "nuke_samples.json")
with open(path, "w") as f:
    json.dump(result, f, indent=1)
print("WROTE " + path)
