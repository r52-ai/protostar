# The `.pslesson` format, version 1

For people who write lesson files with their own tools. To make a lesson by
hand, use [the Lesson Creator](making-lessons.md), which writes this format.

A `.pslesson` file is one JSON object in UTF-8, at most 1 MiB. It is data:
it can't run anything, open a file or reach a network. ProtoStar reads it
against the closed list on this page. A field, node or setting that isn't
here is refused, with where it is and what to do.

## A whole lesson

This is a complete file. Save it as `brighten.pslesson` and import it.

```json
{
  "format": "protostar.lesson",
  "format_version": 1,
  "id": "lesson.5d0f7c1e-4b3a-4f62-9e17-2a6c8b90d3f4",
  "version": "1.0.0",
  "author": "Your name",
  "license": "CC-BY-4.0",
  "credits": "All of it is my own.",
  "about": { "category": "colour", "difficulty": "beginner", "language": "en", "preview": "after.jpg" },
  "guide": "# Brighten a card\n\nMake a grey card twice as bright.\n\n## The ideas {#ideas}\n\n### Gain multiplies {#idea-1}\n\n**Gain** on `Lift` multiplies every pixel.\n\n![Before](before.jpg)\n![After](after.jpg)\n\n## Try it {#try}\n\nRaise **Gain** on `Lift` until the card is twice as bright.\n\n## Check yourself {#check}\n\nWhat would a Gain of 0 give?\n",
  "plan": {
    "minutes": 5,
    "after": [],
    "comp": {
      "label": "Brighten a card",
      "summary": "Make a grey card twice as bright.",
      "settings": { "format": { "width": 960, "height": 540, "aspect": 1 }, "frames": { "first": 1, "last": 24 } },
      "nodes": [
        { "name": "Card", "type": "constant", "params": { "colour": [0.2, 0.2, 0.2, 1] } },
        { "name": "Lift", "type": "grade", "inputs": { "in": "Card" } }
      ],
      "notes": [],
      "view": ["Lift"],
      "frame": 1
    },
    "task": "Raise **Gain** on `Lift` until the card is twice as bright.",
    "hints": ["Select `Lift`. Gain is in Properties."],
    "checks": [
      {
        "label": "The card is twice as bright",
        "node": "Lift",
        "box": [380, 200, 580, 340],
        "within": 0.03,
        "hint": "The card should be at 0.4. Try a Gain of 2."
      }
    ],
    "solution": [{ "cmd": "param.set", "node": "Lift", "param": "gain", "value": [2, 2, 2, 1] }],
    "pictures": [{ "file": "before.jpg", "node": "Lift" }, { "file": "after.jpg", "node": "Lift", "solved": true }]
  }
}
```

Larger ones: [`lessons/templates/`](../lessons/templates/),
[`lessons/examples/`](../lessons/examples/) and
[`neon.pslesson`](../design/ux/lesson-library/neon.pslesson).

## Testing a file

From a command line:

```sh
protostar lesson inspect --path brighten.pslesson
protostar lesson validate --path brighten.pslesson
```

`inspect` reads it and lists every trouble. `validate` also renders it, and
says whether its checks hold. In Python:

```python
import protostar

with protostar.new(allow_lessons=True) as comp:
    tried = comp.lesson.validate(path="brighten.pslesson")
    print(tried["ok"], tried["troubles"])
```

## The top of the file

All are required but `about`.

| Field | Value |
|---|---|
| `format`, `format_version` | `"protostar.lesson"` and `1` |
| `id` | `lesson.` and a version 4 UUID in small letters. Make it once, and keep it through every edition |
| `version` | The edition: three numbers, such as `1.2.0` |
| `author` | One line, up to 80 letters. Nothing verifies it |
| `license` | Up to 80 letters, best an SPDX id such as `CC-BY-4.0` |
| `credits` | Up to 1,000 letters: where it comes from, and what was changed |
| `guide` | What the learner reads, up to 40,000 letters |
| `plan` | The exercise |
| `about` | What sorts it in a library |

**Editions.** The same `id` with a higher `version` is offered as an update.
The same `id` and `version` with other contents is refused, so change the
version whenever you change the file. A remix needs an `id` of its own.

**Remixing.** ProtoStar offers **Remix** unless the licence says otherwise:
an `-ND` licence, *all rights reserved* or *proprietary*.

### `about`

Every field is optional, and all of it is the author's own say.

| Field | Value |
|---|---|
| `category` | `fundamentals`, `compositing`, `colour`, `light`, `filters`, `type-and-graphics`, `workflow` or `other` |
| `difficulty` | `beginner`, `intermediate` or `advanced` |
| `language` | A code such as `en` or `pt-BR` |
| `tags` | Up to 8, each up to 30 letters |
| `preview` | The one of `plan.pictures` that stands for the lesson |
| `app` | The oldest ProtoStar it works in, such as `0.0.1` |
| `based_on` | `id`, `author`, `license` and, if known, `version` of the lesson it was made from |

## The guide

A small part of markdown, with these headings in this order:

| Heading | Holds |
|---|---|
| `# Title` | The same words as `plan.comp.label`, then an introduction |
| `## The ideas {#ideas}` | 1 to 12 ideas, each a `###` heading and its text |
| `## Try it {#try}` | The same words as `plan.task` |
| `## In other apps {#aka}` | Optional: what these nodes are called elsewhere |
| `## Check yourself {#check}` | A question to think about |

- Use paragraphs, lists, `**strong**` words and names in backticks. A node's
  name in backticks is a link to the node.
- A picture is on a line of its own in an idea: `![Caption](before.jpg)`.
  The name is one of `plan.pictures`.
- HTML, links, web addresses, code blocks, tables and quotations are refused.

## The plan

| Field | Value |
|---|---|
| `minutes` | 1 to 600 |
| `after` | Up to 16 ids of lessons to do first. A built-in one is like `spreading-pixels` |
| `comp` | What the learner begins with |
| `task` | One line, up to 1,000 letters |
| `hints` | 1 to 8, each up to 400 letters, from the gentlest |
| `checks` | 1 to 12 |
| `solution` | 1 to 16 steps |
| `pictures` | Up to 8 |

### `comp`

| Field | Value |
|---|---|
| `label`, `summary` | The title, up to 80 letters, and one line up to 300 |
| `settings.format` | `width` 16 to 1920, `height` 16 to 1080, and the pixel `aspect` |
| `settings.frames` | `first` and `last`, at most 240 frames |
| `settings.fps` | Optional: two whole numbers, such as `[24, 1]` |
| `nodes` | 1 to 64 |
| `notes` | Up to 16 backdrops: `label`, `nodes` and a `colour` such as `#3d4f6b` |
| `view` | 1 to 9 nodes, on the viewer's keys 1 to 9 |
| `frame` | The frame it opens at |

A node has a `name` (letters, digits and `_`, beginning with a letter, up to 40),
a `type` from the next table, and may have `params`, `inputs` and `pos`.
`inputs` gives an input the name of the node that feeds it. Positions are
laid out for you when left out.

### Nodes and settings

| `type` | `inputs` | `params` |
|---|---|---|
| `constant` | none | `colour` |
| `noise` | none | `kind` `size` `octaves` `roughness` `contrast` `speed` `dark_colour` `bright_colour` `offset` `lacunarity` `seed` |
| `shape` | none | `shape` `position` `size` `rotate` `corner` `softness` `border` `colour` |
| `text` | none | `text` `typeface` `size` `position` `align` `tracking` `leading` `colour` `layout` `backplate` `motion` `start` `duration` `ease` `guides` |
| `keyer` | `in` `clean_plate` | `screen_colour` `screen` `red_weight` `other_weight` `subtract` `clip_black` `clip_white` |
| `dissolve` | `a` `b` `matte` | `mix` |
| `merge` | `b` `a` `mask` | `operation` `mix` |
| `grade` | `in` `mask` | `blackpoint` `whitepoint` `lift` `gain` `multiply` `offset` `gamma` `contrast` `pivot` `black_clamp` `white_clamp` |
| `blur` | `in` `mask` | `size` `filter` |
| `glow` | `in` `emitter` `mask` | `size` `gain` `threshold` `knee` `falloff` `combine` `tint_amount` `tint` `widths` `exposure` `stretch` `key` `view` |

Grade, Blur and Glow also take `layer`, `channels`, `mix`, `mask_channel` and
`mask_invert`.
[Each node's folder](../nodes/) says what its settings do, with their
defaults and options.

- A value is plain: a number, a list, words, or true or false. Keys and
  expressions are refused.
- Colours are four numbers, scene-linear: red, green, blue and alpha.
- Every number is between −10,000 and 10,000. Blur and Glow reach at most
  400 pixels each and 2,000 together. Text's `size` is at most 1,000 and its
  words at most 200 letters.

### `checks`

| Field | Value |
|---|---|
| `label` | What it looks for, up to 120 letters |
| `hint` | What to say when it fails, up to 300 letters |
| `node` | The node whose picture is measured |
| `box` | Left, top, right and bottom in whole pixels from the top left. Right and bottom are not included |
| `frame` | Optional: the comp's `frame` if not given. At most 8 different frames in a lesson |
| `within` | The most the red, green and blue may differ from the answer's, on average |
| `min`, `max` | Three numbers each, for the region's average red, green and blue |

A check needs `within`, `min` or `max`. With more than one, all must hold.
Values are scene-linear, before the viewer's display transform.

### `solution`

Each step is exactly `{"cmd": "param.set", "node": …, "param": …, "value": …}`
for a node the start has, with each setting set once. No other command is
accepted. A step is read as data and made again by ProtoStar. **Show me**
stages it as a proposal.

### `pictures`

`file` is a name such as `before.jpg`: small letters, digits and `-`, with
`.jpg` or `.png`. It is only a name, since ProtoStar renders the picture from
`node` of the start, or of the answer with `"solved": true`.

## What makes a lesson sound

ProtoStar renders a lesson on the CPU before it can be installed. Within 60
seconds it has to find that:

1. every check can be measured;
2. the start fails at least one check;
3. the answer passes every check;
4. with any one step of the answer left out, a check fails.

## Where the library keeps things

`%APPDATA%\ProtoStar\lessons` on Windows, `ProtoStar/lessons` in
`$XDG_CONFIG_HOME` or `~/.config` elsewhere, or the folder
`PROTOSTAR_LESSON_PATH` names. An installed file is kept byte for byte under
its SHA-256 digest. Change lessons through the app or the
[command API](../crates/protostar-commands/src/request.rs), not in that
folder.

## Later versions

A file with a `format_version` this ProtoStar doesn't know is refused with a
message to update. Version 1 files will go on working in later ones.
