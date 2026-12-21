"""Write PyOpenColorIO's results for protostar-color's reference test.

Usage, from crates/protostar-color:

    python -m venv refenv
    refenv/Scripts/pip install "opencolorio>=2.5,<2.6" numpy
    refenv/Scripts/python -I tools/ocio_reference.py

Writes tests/data/ocio_reference.json (the config, the PyOpenColorIO
version and the cases) and tests/data/ocio_reference.bin: little-endian
u32 pixel count, u32 case count, then f32 RGBA for the inputs and for each
case's output, in the order the JSON lists them. The 1,024 test pixels are
built as ADR 0014's were (NumPy's rounding moves a few by under 1e-8).
"""
import json
import pathlib

import numpy as np
import PyOpenColorIO as ocio

CONFIG = "cg-config-v4.0.0_aces-v2.0_ocio-v2.5"
CASES = [
    # The viewer's default, and the A3_FIGHT delivery's display.
    {"view": ["ACEScg", "sRGB - Display", "ACES 2.0 - SDR 100 nits (Rec.709)"]},
    {"view": ["ACEScg", "Rec.1886 Rec.709 - Display", "ACES 2.0 - SDR 100 nits (Rec.709)"]},
    {"view": ["ACEScg", "Display P3 - Display", "ACES 2.0 - SDR 100 nits (P3 D65)"]},
    {"view": ["ACEScg", "sRGB - Display", "Un-tone-mapped"]},
    # Reads: Karma's lin_rec709 and lin_ap1 tags, ACES files, PNG and JPEG.
    {"convert": ["Linear Rec.709 (sRGB)", "ACEScg"]},
    {"convert": ["ACES2065-1", "ACEScg"]},
    {"convert": ["sRGB Encoded Rec.709 (sRGB)", "ACEScg"]},
    # ColourSpace and Writes.
    {"convert": ["ACEScg", "ACEScct"]},
    {"convert": ["ACEScg", "sRGB Encoded Rec.709 (sRGB)"]},
    {"convert": ["ACEScg", "Linear Rec.2020"]},
]


def test_pixels():
    """1,024 pixels as ADR 0014 built them: grey levels, hues at each
    level, then random colours over five decades."""
    levels = [-1.0, -0.1, -0.001, 0.0, 1e-6, 1e-4, 0.001, 0.005, 0.01, 0.02, 0.05, 0.1,
              0.18, 0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 4.0, 8.0, 16.0, 64.0, 256.0, 1000.0, 10000.0]
    hues = [[1, 0, 0], [0, 1, 0], [0, 0, 1], [1, 1, 0], [0, 1, 1], [1, 0, 1],
            [1, 0.5, 0.2], [0.2, 0.4, 1]]
    px = [[v, v, v, 1.0] for v in levels]
    px += [[v * h[0], v * h[1], v * h[2], 1.0] for v in levels[3:] for h in hues]
    seed = 52

    def rnd():
        nonlocal seed
        seed = (seed * 1664525 + 1013904223) & 0xFFFFFFFF
        return np.float32(seed >> 8) / np.float32(1 << 24)

    while len(px) < 1024:
        s = np.float32(10.0) ** (rnd() * np.float32(5.0) - np.float32(3.0))
        px.append([rnd() * s, rnd() * s, rnd() * s, 1.0])
    return np.array(px, np.float32)


def main():
    out = pathlib.Path(__file__).resolve().parent.parent / "tests" / "data"
    config = ocio.Config.CreateFromBuiltinConfig(CONFIG)
    inputs = test_pixels()
    blocks = [inputs]
    for case in CASES:
        if "view" in case:
            src, display, view = case["view"]
            t = ocio.DisplayViewTransform(src=src, display=display, view=view)
            proc = config.getProcessor(t)
        else:
            proc = config.getProcessor(*case["convert"])
        result = inputs.copy()
        proc.getDefaultCPUProcessor().applyRGBA(result)
        blocks.append(result)
    header = np.array([len(inputs), len(CASES)], "<u4").tobytes()
    (out / "ocio_reference.bin").write_bytes(header + b"".join(b.astype("<f4").tobytes() for b in blocks))
    meta = {"config": CONFIG, "pyopencolorio": ocio.__version__, "pixels": len(inputs), "cases": CASES}
    (out / "ocio_reference.json").write_text(json.dumps(meta, indent=1) + "\n", newline="\n")
    print(f"PyOpenColorIO {ocio.__version__}: {len(CASES)} cases on {len(inputs)} pixels -> {out}")


if __name__ == "__main__":
    main()
