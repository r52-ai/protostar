# Expressions

An expression is a line of arithmetic that gives a parameter its value. It
can read the frame, the comp's settings and any other parameter, so one
control can drive many.

```text
Grade1.mix * 0.5
```

This page is the full reference: how to set one, what it can read, every
operator and every function, with examples. Each example's result is checked
by a test (`crates/protostar-commands/tests/expression_docs.rs`).

- [Set an expression](#set-an-expression)
- [The comp in the examples](#the-comp-in-the-examples)
- [Values](#values)
- [Operators](#operators)
- [Names](#names)
- [References](#references)
- [Functions](#functions)
- [Ready to use](#ready-to-use)
- [What a parameter does with the result](#what-a-parameter-does-with-the-result)
- [When something is wrong](#when-something-is-wrong)
- [Limits](#limits)
- [From the CLI, MCP and files](#from-the-cli-mcp-and-files)
- [First passes in recipes](#first-passes-in-recipes)

## Set an expression

**By typing.** In Properties, click a number, type `=` and the expression,
and press Enter. The row shows the text, and under it the value at this
frame.

**By linking.** Right-click a parameter's name and choose **Copy as a
link**. Right-click another's name and choose **Link to …**.

**From the menu.** Right-click a parameter's name and choose **Set an
expression**. The field opens with the present value in it.

Any parameter that can be keyed can have an expression. In this version
that is every number, vector and colour, but no choice, checkbox, text,
path or Roto shape. Expressions can still read those, all but shapes.

- In a vector, `=` in one component's field gives that component an
  expression and leaves the others as they are.
- To go back to a plain value, type a number, empty the field, or choose
  **Remove the expression**, which keeps the value at this frame.
- Every change is one undo step.
- A card with an expression on it has an `=` badge.
- A parameter has an expression or keys, not both. To shape an animation,
  key one parameter and read it from another, as `Move1.rotate` is read
  below.

## The comp in the examples

The examples are worked out at frame 1013 in this comp:

| Where | Node | Parameters |
|---|---|---|
| Comp | | 1920 × 1080, 24 fps, frames 1001 to 1100 |
| Top | `Grade1` | `gain` is 1.2, 1, 0.8, 1; `mix` is 0.5 |
| Top | `Move1`, a Transform | `rotate` is keyed, 0 at 1001 to 24 at 1025, linear; `translate` is 100, 50 |
| Top | `Merge1` | `operation` is `over` |
| Top | `Group1` | Its knob `softness` sets the size of `Blur1` |
| In `Group1` | `Blur1`, an EdgeBlur | `size` is 4, 4 |

## Values

| Kind | Written | Notes |
|---|---|---|
| Number | `2`, `0.5`, `.5`, `1.5e-3` | Use a point for decimals, never a comma |
| List | `[1, 0.5, 0]` | A vector or a colour. Each item is a number or an expression that gives one |
| Text | `"over"` | In double quotes: a choice's id or a path, to compare with |

There is no separate true and false: true is 1, false is 0, and any number
but 0 counts as true.

## Operators

From the tightest to the loosest. Operators on one row are worked out from
left to right, and brackets come before everything.

| Operators | Do |
|---|---|
| `-x` `!x` `+x` | Negate; not; nothing |
| `*` `/` `%` | Multiply, divide, remainder |
| `+` `-` | Add, subtract |
| `<` `<=` `>` `>=` | Put two numbers in order |
| `==` `!=` | Equal, not equal |
| `&&` | Both are true |
| `\|\|` | Either is true |
| `a ? b : c` | `b` if `a` is true, otherwise `c` |

There is no `^`: use `pow(x, power)`.

| Example | Gives | Why |
|---|---|---|
| `1 + 2 * 3` | 7 | `*` before `+` |
| `(1 + 2) * 3` | 9 | Brackets first |
| `10 - 4 - 3` | 3 | From left to right |
| `-2 * -3` | 6 | |
| `7 % 3` | 1 | |
| `-1 % 24` | 23 | The remainder has the sign of what it's divided by, so a loop also works below 0 |
| `3 > 2` | 1 | True |
| `!1` | 0 | Not true |
| `frame >= 1001 && frame < 1010` | 0 | The second isn't true at 1013 |
| `frame < 1005 \|\| frame > 1010` | 1 | |
| `frame > 1010 ? 5 : 6` | 5 | |
| `frame < 1005 ? 1 : frame < 1015 ? 2 : 3` | 2 | Choices in a row |
| `Merge1.operation == "over" ? 1 : 0` | 1 | Text can be compared, but not put in order |

**Lists go item by item.** A number goes with every item, and two lists must
be the same length.

| Example | Gives | Why |
|---|---|---|
| `[1, 2] * 10` | 10, 20 | |
| `[1, 2] + [3, 4]` | 4, 6 | |
| `Grade1.gain * 2` | 2.4, 2, 1.6, 2 | A colour, alpha included |
| `Grade1.gain * [2, 2, 2, 1]` | 2.4, 2, 1.6, 1 | Alpha left alone |
| `[Move1.rotate, 0]` | 12, 0 | |
| `[1, 2] == [1, 2]` | 1 | Every item is equal |

`<`, `<=`, `>`, `>=`, `&&`, `||`, `!` and `?` take single numbers, not
lists.

## Names

| Name | Gives here | Is |
|---|---|---|
| `frame` | 1013 | The frame being worked out |
| `time` | 0.5 | Seconds since the comp's first frame |
| `fps` | 24 | Frames a second |
| `first` | 1001 | The comp's first frame |
| `last` | 1100 | The comp's last frame |
| `width` | 1920 | The comp's width in pixels |
| `height` | 1080 | The comp's height in pixels |
| `pi` | 3.1416 | Half a turn in radians |

## References

A reference is a node's name, a dot, and a parameter's id. The id is in the
help line under Properties when you point at the parameter: Highlights on a
Grade is `gain`.

| Example | Gives | Reads |
|---|---|---|
| `Grade1.mix` | 0.5 | A node beside this one |
| `self.mix` | 1 | This node |
| `Group1.softness` | 4, 4 | A group's knob |
| `Group1.Blur1.size` | 4, 4 | A node inside a group |
| `Grade1.gain.r` | 1.2 | One component |
| `Move1.translate.y` | 50 | One component |

Components are `.x` `.y` `.z` `.w`, or `.r` `.g` `.b` `.a`; the two sets
mean the same. A checkbox gives 1 or 0, and a choice gives its id as text.
Roto's shapes can't be read.

**From inside a group,** `parent` is the group. These stand on a node beside
`Blur1`:

| Example | Gives | Reads |
|---|---|---|
| `Blur1.size.x` | 4 | A node beside this one |
| `parent.softness` | 4, 4 | The group's knob |
| `parent.mix` | 1 | The group's own parameter |
| `parent.Grade1.mix` | 0.5 | A node beside the group |

Write `parent.parent` to go up two groups.

**References follow the node.** Rename it, put it in a group, ungroup it or
duplicate it, and the text changes to read the same parameter. If you remove
the node, ProtoStar warns you; the expression then has no value until you
change it or undo.

**A parameter can't depend on itself,** directly or through others. That
includes its own components: `translate.y` can't read `self.translate.x`.

## Functions

`x`, `a` and `b` can be a number or a list, item by item, unless it says
otherwise. Angles are in radians: `sin(radians(90))` is 1.

### Rounding

| Example | Gives | Does |
|---|---|---|
| `floor(2.7)` | 2 | `floor(x)`: down to a whole number |
| `floor(-2.7)` | -3 | Down, also below 0 |
| `ceil(2.1)` | 3 | `ceil(x)`: up to a whole number |
| `round(2.5)` | 3 | `round(x)`: to the nearest; a half goes away from 0 |
| `trunc(-2.7)` | -2 | `trunc(x)`: drops the decimals |
| `fract(2.75)` | 0.75 | `fract(x)`: the part above `floor(x)` |

### Limits and lists

| Example | Gives | Does |
|---|---|---|
| `min(3, 1, 2)` | 1 | `min(a, b, …)`: the smallest, of up to 16 |
| `max(3, 1, 2)` | 3 | `max(a, b, …)`: the largest, of up to 16 |
| `max([1, 5], 3)` | 3, 5 | With a list, item by item |
| `clamp(1.4, 0, 1)` | 1 | `clamp(x, low, high)`: keeps `x` between the two |
| `mean([1, 2, 6])` | 3 | `mean(list)`: the average, one number |
| `abs(-3)` | 3 | `abs(x)`: without its sign |
| `sign(-3)` | -1 | `sign(x)`: -1, 0 or 1 |

### Blending and ranges

| Example | Gives | Does |
|---|---|---|
| `lerp(10, 20, 0.25)` | 12.5 | `lerp(a, b, t)`: from `a` at 0 to `b` at 1 |
| `lerp(10, 20, 1.5)` | 25 | `t` isn't held to 0 and 1 |
| `remap(5, 0, 10, 100, 200)` | 150 | `remap(x, from_low, from_high, to_low, to_high)`: moves `x` from one range to another |
| `smoothstep(1001, 1025, frame)` | 0.5 | `smoothstep(low, high, x)`: 0 below `low`, 1 above `high`, and an eased ramp between |

`remap` goes past its ranges too; put `clamp` around it to stop it.

### Powers and angles

| Example | Gives | Does |
|---|---|---|
| `pow(2, 3)` | 8 | `pow(x, power)` |
| `sqrt(9)` | 3 | `sqrt(x)`: the square root |
| `exp(1)` | 2.7183 | `exp(x)`: e to the power of `x` |
| `log(8) / log(2)` | 3 | `log(x)`: the natural logarithm; divide for another base |
| `sin(pi / 2)` | 1 | `sin(radians)` |
| `cos(pi)` | -1 | `cos(radians)` |
| `tan(pi / 4)` | 1 | `tan(radians)` |
| `radians(180)` | 3.1416 | `radians(degrees)` |
| `degrees(pi)` | 180 | `degrees(radians)` |

### Chance

Both always give the same result for the same input, on every machine and in
every render.

| Example | Gives | Does |
|---|---|---|
| `random(1)` | 0.5345 | `random(seed)`: 0 up to 1, unrelated from one seed to the next |
| `random(2)` | 0.0026 | Another seed, another number |
| `noise(2.5)` | -0.4659 | `noise(x)`: smooth, between -1 and 1, and 0 at whole numbers |
| `noise(2.5, 7)` | -0.4774 | `noise(x, seed)`: another curve |

`random(frame)` jumps on every frame, and `noise(frame / 10)` drifts.

### Reading keys and other frames

These take a reference first, not a number.

| Example | Gives | Does |
|---|---|---|
| `value_at(Move1.rotate, 1004)` | 3 | `value_at(Node.parameter, frame)`: the value at another frame |
| `value_at(Move1.rotate, frame - 5)` | 7 | Five frames late |
| `prev_key(Move1.rotate)` | 1001 | `prev_key(Node.parameter)`: the frame of the key at or before this one |
| `next_key(Move1.rotate)` | 1025 | `next_key(Node.parameter)`: the frame of the key after this one |

Before the first key, `prev_key` gives the first; after the last, `next_key`
gives the last. Both fail on a parameter with no keys.

## Ready to use

| To | Expression | At 1013 |
|---|---|---|
| Do the opposite of another mix | `1 - Grade1.mix` | 0.5 |
| Undo a Transform's turn | `-Move1.rotate` | -12 |
| Follow half as far, as for a background | `Move1.translate * 0.5` | 50, 25 |
| Fade in over the first 24 frames | `clamp((frame - first) / 24, 0, 1)` | 0.5 |
| Fade in with an ease | `smoothstep(first, first + 24, frame)` | 0.5 |
| Fade out over the last 12 frames | `1 - smoothstep(last - 12, last, frame)` | 1 |
| Switch on at a frame | `frame >= 1010 ? 1 : 0` | 1 |
| Switch on for a stretch | `frame >= 1010 && frame <= 1020` | 1 |
| Turn steadily, 90 degrees a second | `time * 90` | 45 |
| Swing 15 degrees each way, every 2 seconds | `sin(time / 2 * 2 * pi) * 15` | 15 |
| Blink, 6 frames on and 6 off | `(frame - first) % 12 < 6` | 1 |
| Hold every second frame | `first + floor((frame - first) / 2) * 2` | 1013 |
| Shake the camera by up to 8 pixels | `[noise(time * 5, 1), noise(time * 5, 2)] * 8` | 2.1247, 4.9728 |
| Flicker by up to 10% | `1 + noise(frame / 3) * 0.1` | 1.0346 |
| Put a random offset on each frame | `[random(frame), random(frame + 5000)] * 4 - 2` | -1.1502, 0.6623 |
| Repeat the first 24 frames of an animation | `value_at(Move1.rotate, first + (frame - first) % 24)` | 12 |
| Read how far between two keys it is | `(frame - prev_key(Move1.rotate)) / (next_key(Move1.rotate) - prev_key(Move1.rotate))` | 0.5 |
| Use brightness as one number | `mean(Grade1.gain * [1, 1, 1, 0]) * 4 / 3` | 1 |
| Scale a width set at 1920 to this comp | `10 * width / 1920` | 10 |
| Soften more as a mix goes up | `remap(Grade1.mix, 0, 1, 2, 10)` | 6 |

## What a parameter does with the result

| Parameter | Takes |
|---|---|
| Number | One number |
| Whole number | One number, rounded |
| Vector | As many numbers, or one for every component |
| Colour | Four numbers, or three and alpha is 1. Not one number: write `[x, x, x, 1]` |

A result past a parameter's hard limit is held at it: an expression that
gives 1.4 sets a mix of 1.

Pixel sizes are read and worked out at full resolution. A proxy scales the
result afterwards.

## When something is wrong

A mistake is found as you set the expression. The message says what and at
which character, the parameter keeps what it had, and the text stays in the
field to correct.

| Expression | Message |
|---|---|
| `1 +` | the expression ends where a value should be |
| `(1 + 2` | this ( has no ) |
| `1 2` | 2 is left over: an operator is missing before it |
| `frame = 1010 ? 1 : 0` | use == to compare |
| `2 ^ 3` | use pow(x, power) |
| `clamp(5)` | clamp is used as clamp(x, low, high) |
| `sinn(2)` | sinn isn't a function |
| `Grad1.mix` | there is no node called Grad1 |
| `Grade1.brightness` | Grade1 has no parameter called brightness |
| `Grade1` | name its parameter too |
| `mix` | for this node's own parameter write self.mix |
| `[1, 2] + [1, 2, 3]` | can't be combined |
| `[1, 2] > 1` | only two numbers can be put in order |
| `prev_key(Grade1.mix)` | has no keys |

Some mistakes only show at a later frame, such as dividing by 0 there. The
row then says so in red, and the render stops with the node and parameter
named.

## Limits

They keep a comp from a stranger from freezing the app.

- 4,000 characters.
- 48 brackets inside one another, and about 150 terms in a row.
- About 40 expressions, each reading the next.
- No loops, no variables of your own, and no access to files, the clock or
  the network.

## From the CLI, MCP and files

`param.set_expr` sets one, without the `=`:

```json
{"cmd": "param.set_expr", "node": "n_2f41aa", "param": "mix", "expr": "Grade1.mix * 0.5"}
```

- `param.set` with `{"expr": "…"}` as the value does the same. One component
  of a vector is set through the split form:
  `{"split": [{"const": 3.0}, {"expr": "Grade1.mix * 10"}]}`.
- On a group, `param` may be a knob. Write the expression as the group sees
  it: `self.softness` is another of its knobs.
- `param.get` gives the text in `value` and the result in `at`, with
  `errors` when there is none.
- `param.remove_animation` makes it a constant again.
- Errors are `expr_parse`, `unknown_node`, `unknown_param`, `cycle`,
  `invalid_value` and `not_animatable`, and `path` ends in the character, counted from 1.

In a comp file and in a recipe's `graph.json`, the parameter is
`{"expr": "Grade1.mix * 0.5"}`. A recipe's expressions may read only what is
inside its group, and its knobs as `parent.knob`.

## First passes in recipes

A knob's `first_pass` in `recipe.toml` is written in this language too, with
two differences: its names are the recipe's slots, and it can't read
parameters or the comp's settings. It can also call the analysis functions,
which measure the slot's footage:

```toml
first_pass = "clamp(0.03 + 0.8 * (1 - screen_evenness(plate)), 0.02, 0.5)"
```

See the [first-pass evaluator](../crates/protostar-commands/src/first_pass.rs).

The [expression parser](../crates/protostar-graph/src/expr.rs) implements the language.
