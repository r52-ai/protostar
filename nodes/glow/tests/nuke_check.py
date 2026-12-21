# SPDX-License-Identifier: MIT OR Apache-2.0
# Samples r52Glow's three aura passes on a grid of pixels, and writes the
# values to aura_nuke_samples.txt beside this script. The test
# the_bands_are_r52glows reads that file. Run it with
#   Nuke17.1.exe --indie -t nodes/glow/tests/nuke_check.py [path to nuke/r52glow]
# Defaults to PROTOSTAR_R52GLOW or testdata/r52glow in this checkout.
#
# The passes use the settings of nuke/r52glow/examples/aura_three_pass.nk,
# built here because Nuke Indie's terminal mode only opens .nkind scripts.
# Two differences from that comp, so the comparison is of the glow alone:
#  - the glows read the EXR as it is, without the ColorCorrect grade;
#  - every Blur inside r52Glow gets quality 1000, so Nuke blurs at full
#    size, as ProtoStar does.
import os
import sys
import tempfile

import nuke

here = os.path.dirname(os.path.abspath(__file__))
default_glow = os.path.join(here, "..", "..", "..", "testdata", "r52glow")
glow_dir = sys.argv[1] if len(sys.argv) > 1 else os.environ.get("PROTOSTAR_R52GLOW", default_glow)
glow_dir = os.path.abspath(glow_dir)

# Indie lets Python hold only about ten nodes, too few to reach the gizmo's
# Blurs one by one. So load a copy of the gizmo whose Blurs have quality 1000.
with open(os.path.join(glow_dir, "r52Glow.gizmo")) as f:
    gizmo = f.read().replace("Blur {\n", "Blur {\n quality 1000\n")
assert gizmo.count("quality 1000") == 10, "expected r52Glow's 10 Blurs"
tmp = tempfile.mkdtemp()
with open(os.path.join(tmp, "r52GlowFullQuality.gizmo"), "w") as f:
    f.write(gizmo)
nuke.pluginAddPath(tmp)

exr = os.path.join(glow_dir, "examples", "assets", "aura_1175.exr").replace("\\", "/")
read = nuke.nodes.Read(file=exr, first=1175, last=1175, raw=True)
nuke.frame(1175)
g = nuke.createNode("r52GlowFullQuality", inpanel=False)
g.setInput(0, read)

DEFAULTS = {"core_size": 4, "core_gain": 0.65, "body_size": 22, "body_gain": 0.85, "halo_size": 95, "halo_gain": 1.25,
            "green_width": 1, "blue_width": 1}
PASSES = [
    ("core", {"view_mode": "Core only", "cut": 0.15, "core_size": 3, "core_gain": 0.65, "mix_glow": 0.7}),
    ("inner", {"view_mode": "Inner bloom only", "cut": 0.35, "body_size": 22, "body_gain": 0.85, "mix_glow": 0.55}),
    ("outer", {"view_mode": "Outer halo only", "cut": 0.5, "halo_size": 100, "halo_gain": 1.25, "mix_glow": 0.26,
               "green_width": 1.2, "blue_width": 1.4}),
]
W, H = 1920, 1080
points = [(60 + 120 * i, 60 + 120 * j) for j in range(9) for i in range(16)]


def sample(node, x, y):
    # Nuke counts rows from the bottom.
    return [nuke.sample(node, "rgba." + c, x + 0.5, H - 1 - y + 0.5) for c in ["red", "green", "blue"]]


lines = ["# x y (pixels from the top-left) output R G B, from r52Glow in Nuke Indie 17.1v3"]
lines += ["%d %d source %.9g %.9g %.9g" % ((x, y) + tuple(sample(read, x, y))) for x, y in points]
for label, knobs in PASSES:
    for k, v in DEFAULTS.items():
        g[k].setValue(v)
    for k, v in knobs.items():
        g[k].setValue(v)
    lines += ["%d %d %s %.9g %.9g %.9g" % ((x, y, label) + tuple(sample(g, x, y))) for x, y in points]

out = os.path.join(here, "aura_nuke_samples.txt")
with open(out, "w") as f:
    f.write("\n".join(lines) + "\n")
print("RESULT wrote %d samples to %s" % (len(lines) - 1, out))
