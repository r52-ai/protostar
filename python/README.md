# ProtoStar from Python

Build, change, check and render ProtoStar comps from a script. Everything the
app can do to a comp is a method here, since both use the same command API.

## Install

Needs Python 3.10 or later. The wheel holds the whole engine; the app isn't
needed. From a ProtoStar checkout, with Rust installed:

```sh
pip install ./python
```

CI builds wheels for Windows, macOS and Linux too, as artifacts of its
`python` jobs.

## Start

```python
import protostar

with protostar.new("sh010_v001.comp") as comp:
    comp.comp.set_settings(frames={"first": 1001, "last": 1024})
    plate = comp.node.add(type="protostar.read@1", params={"path": "plates/sh010.####.exr"})
    grade = comp.node.add(type="protostar.grade@1", name="Warm", inputs={"in": {"node": plate["id"]}})
    comp.param.set(node=grade["id"], param="gain", value=[1.1, 1.0, 0.9, 1.0])
    comp.session.save()
    comp.render.frame(node=grade["id"], frame=1001, path="out/sh010.1001.exr")
```

| To work on | Use |
|---|---|
| A comp file | `protostar.open(path)` |
| A new comp | `protostar.new(path)`, or `protostar.new()` for one with no file |
| The comp open in the app | `protostar.attach()` |

Don't `open` a file the app has open: `attach` to the app instead. Closing a
comp, or leaving the `with` block, doesn't save it. Edits to a comp that has
a file are kept in its journal, so they are there when it is opened again.

## Requests

Each request is `comp.<group>.<verb>(...)`, with keyword arguments, and
returns what the [command API](../crates/protostar-commands/src/request.rs) calls its
result, as plain dicts and lists. `help(comp.param)` and your editor show every
one. `in` is a Python word, so it is written `in_`.

`comp.request("node.add", {"type": "protostar.grade@1"})` sends a request by
name.

## Mistakes

A refused request raises `protostar.Error`, with a `code`, a `message` and
often a `hint`:

```python
try:
    comp.param.set(node=grade["id"], param="gian", value=2)
except protostar.Error as e:
    print(e.code, e.message)
```

What ProtoStar warns about arrives as a Python warning,
`protostar.ProtoStarWarning`.

## Several changes, one undo step

```python
with comp.edit("Cool the shadows"):
    for node in grades:
        comp.param.set(node=node, param="lift", value=[0.0, 0.0, 0.01, 0.0])
```

If anything in the block raises, none of it happens. Files are written from
the comp as it was before the block, so save and render after it.

## In the running app

`protostar.attach()` changes the artist's comp at once; each change is in
History under "Script" and can be undone. The first request that writes a
file asks the artist, and waits for the answer, which holds until the script
disconnects. A script can't open another comp in the app.

## Recipes

```python
done = comp.recipe.apply(
    recipe="protostar.green-screen-key",
    slots={"plate": plate["id"], "background": background["id"]},
    first_pass=True,
)
for check in comp.checks.run(group=done["group"])["checks"]:
    if check["pass"] is False:
        print(check["label"], check["value"], check["hint"])
```

## Lessons

```python
with protostar.new(allow_lessons=True) as comp:
    tried = comp.lesson.validate(path="glow.pslesson")
    if tried["ok"]:
        comp.lesson.install(path="glow.pslesson", digest=tried["lesson"]["digest"])
```

`allow_lessons` lets the script read lesson files and change your lesson
library. `lesson_path` names another folder for the library, such as a test's.
[The file format](../docs/pslesson-format.md) is for scripts that write
lessons.

## Working on the client

```sh
cd python
pip install maturin
maturin build --release --out dist
pip install --force-reinstall dist/*.whl
python tools/generate.py                 # after the command API changes
python -m unittest discover tests
```

`protostar/_api.py` is generated from the API's schema, and a test fails when
it is behind. The rest is by hand: `_client.py`, and the small Rust link in
`src/lib.rs`.
