# SPDX-License-Identifier: MIT OR Apache-2.0
# Draws Roto's test shapes in Nuke's Roto and prints the mattes as JSON;
# nuke.json beside it came from this script. Run it from ProtoStar with
#   Nuke17.1.exe --indie -t nodes/roto/tests/nuke_check.py > out.txt
# and take the line starting ROTO. Each case is a list of shapes in Roto's
# own form (ProtoStar's coordinates: y down), drawn in a 64 x 64 format;
# the matte comes back as rows, top row first, every pixel sampled at its
# centre. Nuke counts y up, so points and tangents are flipped on the way
# in. One Roto node is reused for every case (Nuke Indie gives Python ten
# node handles).
import json

import nuke
import nuke.rotopaint as rp

H = 64
nuke.addFormat("64 64 1 protostar_roto_64")
nuke.root()["format"].setValue("protostar_roto_64")
nuke.frame(1)

K = 0.5522847498


def circle(cx, cy, r):
    k = K * r
    return [[cx + r, cy, 0, -k, 0, k], [cx, cy + r, k, 0, -k, 0], [cx - r, cy, 0, k, 0, -k], [cx, cy - r, -k, 0, k, 0]]


SQUARE = [[16, 16], [48, 16], [48, 48], [16, 48]]
CASES = {
    "square-off-the-grid": [{"points": [[16.3, 16], [48, 16], [48, 47.6], [16.3, 47.6]]}],
    "slanted-edge": [{"points": [[16, 16], [48, 16.4], [48, 48], [16, 48]]}],
    "circle": [{"points": circle(32, 32, 20)}],
    "feather-out": [{"points": SQUARE, "feather": 8}],
    "feather-in": [{"points": SQUARE, "feather": -6}],
    "smooth-falloff-2": [{"points": SQUARE, "feather": 8, "feather_type": "smooth", "falloff": 2}],
    "smooth0": [{"points": SQUARE, "feather": 8, "feather_type": "smooth0"}],
    "smooth1-falloff-half": [{"points": SQUARE, "feather": 8, "feather_type": "smooth1", "falloff": 0.5}],
    "one-feather-point": [{"points": SQUARE, "feather_points": [[-8, 0], [0, 0], [0, 0], [0, 0]]}],
    "circle-feather": [{"points": circle(32, 32, 20), "feather": 6}],
    "l-shape-feather": [{"points": [[12, 12], [52, 12], [52, 30], [30, 30], [30, 52], [12, 52]], "feather": 5}],
    "curves-and-corners": [{"points": [[14, 50], [32, 10, -12, 0, 12, 0], [50, 50], [32, 40, 8, 4, -8, 4]], "feather": 4}],
    "opacity-and-invert": [{"points": SQUARE, "opacity": 0.5, "invert": True}],
    "two-shapes": [
        {"points": [[8, 8], [40, 8], [40, 40], [8, 40]], "opacity": 0.5},
        {"points": [[24, 24], [56, 24], [56, 56], [24, 56]], "opacity": 0.25},
    ],
}
FEATHER_TYPES = ["linear", "smooth0", "smooth1", "smooth"]

c = nuke.nodes.Constant()
c["color"].setValue([0, 0, 0, 0])
roto = nuke.nodes.Roto()
roto.setInput(0, c)
curves = roto["curves"]


def flip(p):
    """ProtoStar's point (y down) as Nuke's (y up): positions and tangents."""
    p = list(p) + [0, 0, 0, 0] if len(p) == 2 else list(p)
    return [p[0], H - p[1], p[2], -p[3], p[4], -p[5]]


def draw(shapes):
    while len(curves.rootLayer) > 0:
        curves.rootLayer.remove(0)
    for s in shapes:
        shape = rp.Shape(curves)
        offsets = s.get("feather_points", [[0, 0]] * len(s["points"]))
        for p, f in zip(s["points"], offsets):
            x, y, ix, iy, ox, oy = flip(p)
            cp = rp.ShapeControlPoint(x, y)
            for anim, t in ((cp.leftTangent, (ix, iy)), (cp.rightTangent, (ox, oy)),
                            (cp.featherLeftTangent, (ix, iy)), (cp.featherRightTangent, (ox, oy))):
                anim.addPositionKey(1, t)
            cp.featherCenter.addPositionKey(1, (f[0], -f[1]))
            shape.append(cp)
        a = shape.getAttributes()
        g = float(s.get("feather", 0))
        a.set("fx", g)
        a.set("fy", g)
        a.set("ft", float(FEATHER_TYPES.index(s.get("feather_type", "linear"))))
        a.set("ff", float(s.get("falloff", 1)))
        a.set("opc", float(s.get("opacity", 1)))
        a.set("inv", 1.0 if s.get("invert", False) else 0.0)
        curves.rootLayer.append(shape)
    curves.changed()


out = {}
for name, shapes in CASES.items():
    draw(shapes)
    out[name] = {
        "shapes": shapes,
        "matte": [[nuke.sample(roto, "rgba.alpha", x + 0.5, H - y - 0.5) for x in range(64)] for y in range(64)],
    }
print("ROTO " + json.dumps(out))
