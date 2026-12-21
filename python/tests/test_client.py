# SPDX-License-Identifier: MIT OR Apache-2.0
"""The client on a comp of its own. Needs the module installed:
`pip install dist/*.whl`, then `python -m unittest discover tests`.

Attaching is tested against a stand-in for the app; the app's own side is in
crates/protostar-app/tests/assistant.rs."""

import importlib.util
import json
import os
import pickle
import socket
import tempfile
import threading
import unittest
import warnings
from pathlib import Path

import protostar
from protostar import _api, _native

HERE = Path(__file__).resolve().parent
EXAMPLES = HERE.parents[1] / "recipes" / "finishing-look" / "examples"
GRADE = "protostar.grade@1"


class Comps(unittest.TestCase):
    def setUp(self) -> None:
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.dir = Path(folder.name)

    def new(self, path: "Path | None" = None) -> protostar.Comp:
        comp = protostar.new(path, device="cpu")
        self.addCleanup(comp.close)
        return comp

    def names(self, comp: protostar.Comp) -> "list[str]":
        return sorted(n["name"] for n in json.loads(json.dumps(comp.graph.describe()["nodes"])))

    def test_every_request_is_a_method(self) -> None:
        spec = importlib.util.spec_from_file_location("generate", HERE.parent / "tools" / "generate.py")
        generate = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(generate)
        schema = json.loads(_native.schema())
        written = Path(_api.__file__).read_text(encoding="utf-8")
        self.assertEqual(generate.generate(schema), written, "run tools/generate.py")
        comp = self.new()
        for name in schema["requests"]:
            at = comp
            for part in name.split("."):
                at = getattr(at, part)
            self.assertTrue(callable(at) and at.__doc__, name)

    def test_a_script_uses_the_lesson_library_when_told_it_may(self) -> None:
        file = HERE.parents[1] / "design" / "ux" / "lesson-library" / "neon.pslesson"
        library = self.dir / "library"
        with protostar.new(device="cpu", lesson_path=library) as comp:
            with self.assertRaises(protostar.Error) as refused:
                comp.lesson.inspect(path=str(file))
            self.assertEqual(refused.exception.code, "not_allowed")
        with protostar.new(device="cpu", lesson_path=library, allow_lessons=True) as comp:
            tried = comp.lesson.validate(path=str(file))
            self.assertTrue(tried["ok"])
            comp.lesson.install(path=str(file), digest=tried["lesson"]["digest"])
            self.assertEqual(len(comp.lesson.list()), 15)

    def test_a_comp_is_built_saved_and_opened(self) -> None:
        path = self.dir / "shot.comp"
        with protostar.new(path, device="cpu") as comp:
            card = comp.node.add(type="protostar.constant@1", name="Card", params={"colour": (0.5, 0.25, 0.1, 1)})
            grade = comp.node.add(type=GRADE, name="Warm", inputs={"in": {"node": card["id"]}})
            comp.param.set(node=grade["id"], param="gain", value=[2, 1, 1, 1])
            comp.node.set_time(node=grade["id"], in_=1001, out=1050)
            comp.session.save()
        with protostar.open(str(path), device="cpu") as comp:
            self.assertEqual(self.names(comp), ["Card", "Warm"])
            got = comp.param.get(node=grade["id"], param="gain")
            self.assertEqual(got["at"], [2, 1, 1, 1])
            px = comp.frame.sample(node=grade["id"], points=[[5, 5]])["layers"]["rgba"]["points"][0]["value"]
            px = list(px.values()) if isinstance(px, dict) else px
            for a, b in zip(px, [1.0, 0.25, 0.1, 1.0], strict=True):
                self.assertAlmostEqual(a, b, places=3)

    def test_a_refusal_is_an_error_that_says_why(self) -> None:
        comp = self.new()
        with self.assertRaises(protostar.Error) as e:
            comp.node.add(type="protostar.graed@1")
        self.assertEqual(e.exception.code, "unknown_type")
        self.assertIn("graed", str(e.exception))
        again = pickle.loads(pickle.dumps(e.exception))
        self.assertEqual((again.code, again.message), (e.exception.code, e.exception.message))
        with self.assertRaises(TypeError):
            comp.node.add(kind=GRADE)
        with self.assertRaises(protostar.Error):
            protostar.open(self.dir / "missing.comp")

    def test_an_edit_is_one_undo_step_or_nothing(self) -> None:
        comp = self.new()
        with comp.edit("Two grades"):
            a = comp.node.add(type=GRADE, name="One")
            comp.node.add(type=GRADE, name="Two", inputs={"in": {"node": a["id"]}})
            self.assertEqual(self.names(comp), ["One", "Two"], "a query sees the staged copy")
        self.assertEqual(self.names(comp), ["One", "Two"])
        comp.undo()
        self.assertEqual(self.names(comp), [])
        comp.redo()
        with self.assertRaises(KeyError), comp.edit("Never"):
            comp.node.add(type=GRADE, name="Three")
            raise KeyError("the script's own mistake")
        self.assertEqual(self.names(comp), ["One", "Two"])
        with self.assertRaises(ValueError), comp.edit("Out"), comp.edit("In"):
            pass
        comp.node.add(type=GRADE, name="After")
        self.assertIn("After", self.names(comp))

    def test_a_closed_comp_says_so(self) -> None:
        comp = self.new()
        comp.close()
        comp.close()
        with self.assertRaisesRegex(ValueError, "closed"):
            comp.graph.describe()

    def test_threads_share_a_comp(self) -> None:
        comp = self.new()
        work = [threading.Thread(target=comp.node.add, kwargs={"type": GRADE, "name": f"N{i}"}) for i in range(8)]
        for t in work:
            t.start()
        for t in work:
            t.join()
        self.assertEqual(len(self.names(comp)), 8)

    def test_warnings_are_pythons(self) -> None:
        comp = self.new()
        a = comp.node.add(type=GRADE, name="A")
        b = comp.node.add(type=GRADE, name="B")
        comp.param.set_expr(node=b["id"], param="pivot", expr="A.pivot * 2")
        with warnings.catch_warnings(record=True) as seen:
            warnings.simplefilter("always")
            comp.node.remove(nodes=[a["id"]])
        self.assertTrue(any(w.category is protostar.ProtoStarWarning for w in seen), seen)

    def test_attaching_needs_the_app(self) -> None:
        with self.assertRaises(ConnectionError):
            protostar.attach(self.dir / "control.json")

    def test_attaching_speaks_to_the_app(self) -> None:
        server = socket.create_server(("127.0.0.1", 0))
        self.addCleanup(server.close)
        control = self.dir / "control.json"
        control.write_text(json.dumps({"port": server.getsockname()[1], "token": "t0ken"}))
        heard = []

        def app() -> None:
            line, _ = server.accept()
            with line, line.makefile("rw", encoding="utf-8", newline="\n") as f:
                answers = [{"protostar": "0"}, {"ok": True, "rev": 7, "result": {"nodes": []}}]
                for answer in answers:
                    heard.append(json.loads(f.readline()))
                    f.write(json.dumps(answer) + "\n")
                    f.flush()

        t = threading.Thread(target=app)
        t.start()
        comp = protostar.attach(control)
        self.assertTrue(comp.attached)
        self.assertEqual(comp.graph.describe(), {"nodes": []})
        t.join()
        self.assertEqual(heard, [{"token": "t0ken", "client": "python"}, {"cmd": "graph.describe"}])
        self.assertEqual(comp.rev, 7)
        with self.assertRaisesRegex(ConnectionError, "has closed"):
            comp.graph.describe()

    def test_a_recipe_is_applied_checked_and_rendered(self) -> None:
        if not (EXAMPLES / "plate" / "night_ex.1001.exr").is_file():
            self.skipTest("no example media; run cargo run -p protostar-nodes --example example_shots --release")
        comp = protostar.new(device=os.environ.get("PROTOSTAR_DEVICE", "auto"))
        self.addCleanup(comp.close)
        comp.comp.set_settings(
            frames={"first": 1001, "last": 1010}, format={"width": 960, "height": 540, "aspect": 1.0}
        )
        plate = comp.node.add(type="protostar.read@1", params={"path": EXAMPLES / "plate" / "night_ex.####.exr"})
        done = comp.recipe.apply(recipe="protostar.finishing-look", slots={"plate": plate["id"]}, look="hot")
        self.assertTrue(comp.checks.run(group=done["group"], frames=[1001])["passed"])
        out = self.dir / "hot.1001.exr"
        comp.render.frame(node=done["group"], frame=1001, path=out)
        self.assertGreater(out.stat().st_size, 100_000)


if __name__ == "__main__":
    unittest.main()
