# SPDX-License-Identifier: MIT OR Apache-2.0
"""Run with python -B test_import.py PATH_TO_PROTOSTAR_CLI. All media is synthetic."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from import_cutout import sequence


CLI = Path(sys.argv[1]).resolve() if len(sys.argv) == 2 else Path("protostar")


class ImportTest(unittest.TestCase):
    def test_sequence(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = Path(directory)
            for n in [0, 2]:
                (folder / f"cutout_{n:06}.exr").write_bytes(b"x")
            with self.assertRaises(ValueError):
                sequence(folder, 2)
            (folder / "cutout_000001.exr").write_bytes(b"x")
            with self.assertRaises(ValueError):
                sequence(folder, 4)
            self.assertEqual(sequence(folder, 3), (str(folder / "cutout_######.exr"), 0))

    def test_native(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            folder = root / "cutout EXRs"
            folder.mkdir()
            output = root / "comp"
            # Constant writes the supplied linear RGBA samples verbatim to EXR.
            for i, alpha in enumerate([0.25, 0.75]):
                path = folder / f"cutout_{i:06}.exr"
                requests = [
                    dict(cmd="comp.set_settings", format=dict(width=32, height=24, aspect=1.0)),
                    dict(cmd="graph.build", nodes=[
                        dict(type="constant", name="Data", params=dict(colour=[0.8, 0.4, 0.2, alpha])),
                        dict(type="write", name="EXR", inputs={"in": "Data"},
                             params=dict(path=str(path), file_type="exr"))]),
                    dict(cmd="render.frame", node="EXR", frame=1)]
                result = subprocess.run([CLI, "run", "--device", "cpu", "--lesson-path", root / "lessons"],
                                        input="".join(json.dumps(r) + "\n" for r in requests),
                                        capture_output=True, check=True, text=True)
                self.assertTrue(all(json.loads(row)["ok"] for row in result.stdout.splitlines()), result.stdout)
            cmd = [sys.executable, "-B", Path(__file__).with_name("import_cutout.py"), folder, output,
                   "--cli", CLI, "--space", "ACEScg", "--count", "2", "--fps", "24000/1001",
                   "--first", "1001", "--all-frames"]
            subprocess.run(cmd, check=True)
            comp = output / "key.comp"
            saved = comp.read_bytes()
            self.assertNotEqual(subprocess.run(cmd, capture_output=True).returncode, 0)
            self.assertEqual(comp.read_bytes(), saved)
            for frame, a in [(1001, 0.25), (1002, 0.75)]:
                for node, port, expected in [
                    ("Foreground", "out", [0.8*a, 0.4*a, 0.2*a, a]),
                    ("Subject", "matte", [a]*4), ("Outside", "out", [1-a]*4)]:
                    data = subprocess.check_output([CLI, "frame", "sample", "--comp", comp, "--device", "cpu",
                                                    "--lesson-path", root / "lessons", "--node", node,
                                                    "--port", port, "--frame", str(frame), "--points", "[[0,0]]"])
                    got = json.loads(data)["result"]["layers"]["rgba"]["points"][0]["value"]
                    for actual, want in zip(got, expected, strict=True):
                        self.assertAlmostEqual(actual, want, delta=0.001)


if __name__ == "__main__":
    unittest.main(argv=sys.argv[:1])
