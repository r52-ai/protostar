# SPDX-License-Identifier: MIT OR Apache-2.0
"""Build a new ProtoStar comp from CorridorKey 2.0's straight RGBA cutout EXRs."""
import argparse
import json
from fractions import Fraction
from pathlib import Path
import re
import subprocess


def sequence(folder, count):
    files = sorted(p for p in folder.iterdir() if p.suffix.lower() == ".exr")
    if count < 1 or not files or len(files) != count:
        raise ValueError(f"Expected {count} EXRs, found {len(files)} in {folder}")
    match = re.fullmatch(r"(.*?)([0-9]+)\.exr", files[0].name)
    if not match or not match[1] or re.search(r"[#@%]", str(files[0])):
        raise ValueError("Use a single numbered cutout sequence, e.g. cutout_000000.exr")
    prefix, digits = match.groups()
    start, padding = int(digits), len(digits)
    for i, file in enumerate(files, start):
        if (file.name != f"{prefix}{i:0{padding}d}.exr" or not file.is_file()
                or not file.stat().st_size):
            raise ValueError(f"Missing, mixed or empty sequence near frame {i}")
    return str(folder / (prefix + "#" * padding + ".exr")), start


def graph(pattern, offset, space):
    return [
        dict(type="read", name="CK_Straight", pos=[0, 0],
             params=dict(path=pattern, colour_space=space, before="black", after="black")),
        dict(type="time-offset", name="ShotTime", pos=[0, 190],
             inputs={"in": "CK_Straight"}, params=dict(frames=offset)),
        dict(type="premult", name="Foreground", pos=[0, 380],
             inputs={"in": "ShotTime"}, params=dict(mode="multiply")),
        dict(type="shuffle", name="Subject", pos=[320, 380],
             inputs={"in": "ShotTime"}, params=dict(alpha="a")),
        dict(type="invert-alpha", name="Outside", pos=[320, 570],
             inputs={"in": "Subject:matte"}),
    ]


def convert(args):
    rate = Fraction(args.fps)
    if rate <= 0 or not args.space.strip():
        raise ValueError("Provide a positive frame rate and a linear OCIO input space")
    folder = args.cutouts.resolve(strict=True)
    pattern, start = sequence(folder, args.count)
    target = args.output.resolve()
    if target == folder or folder in target.parents:
        raise ValueError("Choose a separate destination outside the EXR folder")
    target.mkdir(exist_ok=False)
    comp = target / "key.comp"
    cli = [args.cli, "run", "--device", "cpu", "--lesson-path", str(target / "lessons")]
    with subprocess.Popen(cli, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          text=True, encoding="utf-8") as proc:
        def call(cmd, **kwargs):
            proc.stdin.write(json.dumps(dict(cmd=cmd, **kwargs)) + "\n")
            proc.stdin.flush()
            line = proc.stdout.readline()
            if not line:
                raise RuntimeError(f"The ProtoStar CLI stopped during {cmd}")
            reply = json.loads(line)
            if not reply.get("ok"):
                raise ValueError(f"{cmd} failed: {reply.get('error', reply)}")
            return reply.get("result", {})

        try:
            call("session.new")
            info = call("footage.info", path=pattern)
            if info.get("missing") or "rgba" not in info["layers"]:
                raise ValueError("Expected one complete RGBA cutout sequence")
            end = args.first + args.count - 1
            call("comp.set_settings", fps=[rate.numerator, rate.denominator],
                 frames=dict(first=args.first, last=end), format=dict(info["format"], aspect=1.0))
            call("graph.build", nodes=graph(pattern, args.first - start, args.space))
            frames = range(args.first, end + 1) if args.all_frames else sorted({args.first, end})
            for frame in frames:
                result = call("frame.sample", node="ShotTime", frame=frame, points=[[0, 0]])
                if result["layers"]["rgba"]["channels"] != ["r", "g", "b", "a"]:
                    raise ValueError(f"Missing RGB or alpha at frame {frame}. Select the cutout folder.")
            call("frame.sample", node="Outside", frame=args.first, points=[[0, 0]])
            call("session.save_as", path=str(comp))
        finally:
            proc.stdin.close()
    if proc.returncode or not comp.is_file():
        raise RuntimeError("ProtoStar did not finish saving key.comp")
    return comp


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cutouts", type=Path, help="One directory of numbered cutout EXRs")
    parser.add_argument("output", type=Path, help="A new output directory with an existing parent")
    parser.add_argument("--cli", default="protostar", help="ProtoStar CLI executable")
    parser.add_argument("--count", type=int, required=True, help="Expected number of source frames")
    parser.add_argument("--first", type=int, default=1, help="First frame in the comp")
    parser.add_argument("--fps", required=True, help="Exact shot rate, e.g. 24000/1001")
    parser.add_argument("--space", required=True, help="Linear input colour space, e.g. ACEScg")
    parser.add_argument("--all-frames", action="store_true", help="Sample every frame, not just the ends")
    try:
        print(convert(parser.parse_args()))
    except (OSError, ValueError, RuntimeError, KeyError, ZeroDivisionError) as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    main()
