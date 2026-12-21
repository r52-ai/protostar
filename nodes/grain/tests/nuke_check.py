# SPDX-License-Identifier: MIT OR Apache-2.0
# Samples Nuke's noise() and its Grain gizmo (Grain2) for Grain, and prints
# them as JSON; nuke.json beside it came from this script. Run it from
# ProtoStar with
#   Nuke17.1.exe --indie -t nodes/grain/tests/nuke_check.py > out.txt
# and take the line starting GRAIN. Three parts:
#
# noise: Nuke's noise() at points in 24 lattice cells, with the gradient at
#   each corner of the cell, measured as the noise's slope there (it is 0
#   at a lattice point, so its slope is the gradient). Perlin's formula on
#   those gradients gives Nuke's value: the structure is Perlin's, only the
#   gradients each point gets (Nuke's permutation, not recorded) differ.
# pixels: Grain2 on a grey Constant at chosen pixels, with Nuke's fBm()
#   at the point Grain's formula puts each pixel at, so the test can check
#   the formula with Nuke's own noise in it.
# presets: the six Kodak presets' settings, read from the gizmo's text, and
#   the grain each gives on grey 0.5 over 96 x 96 pixels: its standard
#   deviation and how alike pixels 1, 2 and 4 apart are. The patterns
#   differ, so the test compares these.
import json
import math
import random
import re

import nuke

FRAME, GREY, N = 1001, 0.5, 96
nuke.addFormat("256 256 1 protostar_grain_256")
nuke.root()["format"].setValue("protostar_grain_256")
nuke.frame(FRAME)


def noise(x, y, z):
    return nuke.expression("noise(%r,%r,%r)" % (x, y, z))


# 1. noise() against Perlin's formula on its own gradients.
random.seed(5)
EPS = 1e-6
cells = []
for _ in range(24):
    X, Y, Z = (random.randint(-20, 20) for _ in range(3))
    f = [random.random() for _ in range(3)]
    grads = {}
    for i in (0, 1):
        for j in (0, 1):
            for k in (0, 1):
                p = (X + i, Y + j, Z + k)
                grads["%d%d%d" % (i, j, k)] = [
                    round(noise(p[0] + EPS * (a == 0), p[1] + EPS * (a == 1), p[2] + EPS * (a == 2)) / EPS)
                    for a in range(3)
                ]
    cells.append({"cell": [X, Y, Z], "f": f, "value": noise(X + f[0], Y + f[1], Z + f[2]), "gradients": grads})

# 2. Grain2's pixels against its formula with Nuke's fBm.
c = nuke.nodes.Constant()
c["color"].setValue([GREY, GREY, GREY, 1.0])
g = nuke.nodes.Grain2()
g.setInput(0, c)
SEED = int(g["seed"].value())
CH = ["rgba.red", "rgba.green", "rgba.blue"]
KNOB = {"size": "%s_size", "irregularity": "%s_i", "intensity": "%s_m"}


def octaves(size):
    return 1 if size <= 2 else min(2, int(math.floor(math.log2(size))) + 1)


def point(x, y, k, size, irr):
    a = math.radians(irr * 45)
    px, py, pz = x / size, y / size, FRAME + k * SEED + irr / 2
    px, pz = px * math.cos(a) - pz * math.sin(a), px * math.sin(a) + pz * math.cos(a)
    py, pz = py * math.cos(a) + pz * math.sin(a), -py * math.sin(a) + pz * math.cos(a)
    return [px, py, pz]


def first(v):
    return v[0] if isinstance(v, (list, tuple)) else v


SETTINGS = [
    ("default", [0, 0, 0], [0, 0, 0], 1.0),
    ("black and minimum", [0.2, 0.1, 0.05], [0.48, 0.3, 0.0], 1.0),
    ("alpha 0.5", [0, 0, 0], [0, 0, 0], 0.5),
]
pixels = []
for tag, black, minimum, alpha in SETTINGS:
    g["black"].setValue(black)
    g["minimum"].setValue(minimum)
    c["color"].setValue([GREY, GREY, GREY, alpha])
    for x, y in [(3, 7), (40, 11), (100, 200), (17, 91), (250, 3)]:
        for i, ch in enumerate(CH):
            name = ["red", "green", "blue"][i]
            s = {k: float(first(g[v % name].value())) for k, v in KNOB.items()}
            p = point(x, y, i + 1, s["size"], s["irregularity"])
            k = octaves(s["size"])
            pixels.append({
                "settings": tag, "x": x, "y": y, "channel": i, "alpha": alpha,
                "size": s["size"], "irregularity": s["irregularity"], "intensity": s["intensity"],
                "black": black[i], "minimum": minimum[i], "point": p, "octaves": k,
                "fbm": nuke.expression("fBm(%r,%r,%r,%d,2,0.5)" % (p[0], p[1], p[2], k)),
                "value": nuke.sample(g, ch, x + 0.5, y + 0.5),
            })
g["black"].setValue([0, 0, 0])
g["minimum"].setValue([0, 0, 0])
c["color"].setValue([GREY, GREY, GREY, 1.0])

# 3. The presets' grain.
text = open(nuke.env["ExecutablePath"].replace("\\", "/").rsplit("/", 1)[0] + "/plugins/Grain2.gizmo").read()
presets = {}
for name, body in re.findall(r'"presets/(Kodak [^"]+)" "knobs this \\\{([^"]*)\\\}"', text):
    kv = {k: float(v) for k, v in re.findall(r"(\w+) ([\d.]+)", body)}
    settings = {}
    for knob in ("size", "irregularity", "intensity"):
        settings[knob] = [kv[KNOB[knob] % n] for n in ("red", "green", "blue")]
    for i, n in enumerate(("red", "green", "blue")):
        g[KNOB["size"] % n].setValue([settings["size"][i]] * 2)
        g[KNOB["irregularity"] % n].setValue(settings["irregularity"][i])
        g[KNOB["intensity"] % n].setValue(settings["intensity"][i])
    stats = []
    for ch in CH:
        img = [[nuke.sample(g, ch, x + 0.5, y + 0.5) - GREY for x in range(N)] for y in range(N)]
        flat = [v for r in img for v in r]
        mean = sum(flat) / len(flat)
        var = sum((v - mean) ** 2 for v in flat) / len(flat)
        alike = []
        for lag in (1, 2, 4):
            cx = sum((img[y][x] - mean) * (img[y][x + lag] - mean) for y in range(N) for x in range(N - lag))
            cy = sum((img[y][x] - mean) * (img[y + lag][x] - mean) for y in range(N - lag) for x in range(N))
            alike.append((cx + cy) / (2 * N * (N - lag)) / var)
        stats.append({"sd": math.sqrt(var), "alike": alike})
    presets[name] = {"settings": settings, "grain": stats}

print("GRAIN " + json.dumps({"frame": FRAME, "seed": SEED, "grey": GREY, "size": N,
                             "noise": cells, "pixels": pixels, "presets": presets}))
