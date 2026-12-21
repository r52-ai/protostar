# Making and sharing lessons

A lesson is one small file, `something.pslesson`. It holds a comp to begin
from, a guide, a task, hints, a worked answer, and checks that measure the
learner's picture. Anyone with ProtoStar can import it and do it, with no
account, internet or AI key, and without restarting the app.

You make one in the app. There is no code, JSON or markdown to write. To
make lessons with your own tools, see [the file format](pslesson-format.md).

![The lesson library: fourteen built-in lessons, with the details of one at the right](images/lesson-library.png)

## Your first lesson, from a template

1. Press **Learn** in the header, then **Library**. Or choose File,
   **Lesson library…**. It opens over your comp, which waits beneath it
   unchanged.
2. Press **Create lesson** and choose a template, such as the glowing sign.
   Or choose **Begin empty**, or **Use my open comp**. To begin with someone
   else's lesson, pick it and press **Remix**.
3. Change it into yours, in the five parts down the left side.
4. Press **Test lesson**, then **Export lesson…**, and send the file.

The draft is kept as you work. Find it later under **Drafts**.

![The Lesson Creator: the guide at the left, the picture with two regions drawn on it, and the checks at the right](images/lesson-creator.png)

## The parts of a lesson

| Part | What to give it |
|---|---|
| **01 Lesson** | A title, what the learner will do, and how long it takes |
| **02 Exercise** | The start and the answer, both recorded while you work |
| **03 Guide** | One or more ideas, each a page with pictures |
| **04 Practice** | The task, the hints in the order they show, and a closing question |
| **05 Sharing** | Your name, a licence, credits, and where it sits in the library |

### The start and the answer

The switch at the top has three stages.

- **Start:** build what the learner begins with. It is recorded as you
  build it. **What goes into the file** shows every word that will travel.
- **Answer:** do the task yourself, on a copy of the start. The settings you
  change become the answer, listed as `SignGlow` Gain: 0 → 1. Press × to
  leave one out.
- **As a learner:** do the lesson as it will be seen, with its guide, hints
  and **Check result**. Try a different way to the same picture: it should pass
  too. Nothing you do here changes the lesson.

An answer changes settings only. If the learner should add a node, put the
node in the start and let them turn it up.

### Naming nodes

**+ Node** beside a field puts a node's name in it. The learner can click
the name to find the node. Rename a node later, and the text follows.

### Picture checks

A check measures a part of the picture, not the settings. That is how two
different answers can both be right.

1. Press **Draw a check** and drag a box over the part that matters.
2. Say what it looks for, and what to tell the learner when it fails.
3. Choose the rule:

| Must be | Passes when |
|---|---|
| Near the answer | Its pixels differ from yours by little on average |
| At least this bright | Its average red, green and blue reach the limits |
| At most this bright | Its average stays under the limits |
| Between two colours | Both |

The start's and the answer's values show under the rule. A useful check says
*fails, as it should* for the start and *passes* for the answer. If the start
passes already, move the box to something the answer changes.

Use two checks when there is a way to go too far. In the glowing sign, one
box wants light just above the letters, and one high on the wall wants the
dark kept. Too much glow passes the first and fails the second.

## Testing

**Test lesson** tries the lesson on its own, away from your comp. It passes
when:

- the start fails at least one check;
- the answer passes every check;
- each step of the answer matters, so leaving one out fails a check.

Anything wrong is listed with a way to mend it. Change the lesson and it has
to be tested again before it can be exported.

## Sharing

**Export lesson…** writes one file. Send it as you send any file, by email
or a class folder. Nothing is uploaded.

The file can be read by anyone who has it, answer included, so it isn't a
place for exam secrets. It holds no file paths, history, chats or keys.

**To correct a lesson** you have shared, open its draft and change it. It
becomes the next edition, `1.0.1`, of the same lesson. People who have the
first are offered yours as an update.

**Licences.** Choose what others may do. CC BY 4.0 lets them share and change
it with credit. Choose a licence without changes, or All rights reserved,
and ProtoStar won't offer **Remix**. A remix is a new lesson and keeps its
credit to the first one.

## Installing a lesson

![Reviewing a lesson before it is installed](images/lesson-review.png)

1. Press **Import lesson** in the library, or drop the file on the window.
2. Read the review: who it says it is by, its licence, its task and what it
   holds. ProtoStar has already tried its checks by then.
3. Press **Install lesson**. It is in the library at once.
4. **Open lesson** starts it, when you are ready. Your own comp is asked
   about first if it has changes to save.

*Author unverified* means the name is what the file says. Nothing has
confirmed it.

- **Updates** are offered for review like a new lesson. If you are in the
  middle of one, you stay on the edition you opened.
- **More**, **Use edition 1.0.0** goes back to one you had.
- **More**, **Remove…** takes it out of the library. Your saved comps and
  your progress stay. **Forget my progress** is a choice of its own.
- **More**, **Export a copy…** writes the file again, to pass on.

## Help with the words

**Suggest** beside a field asks the assistant to write it. It needs an
Anthropic key and is never needed. It shows what it costs and asks before it
sends anything, and you read the words before you use them. It can be wrong
about your picture: the test is what proves a lesson.

## What a lesson can't do

Version 1 is for short exercises that need no footage.

- **Nodes:** Constant, Noise, Shape, Text, Merge, Grade, Blur and Glow.
- **Settings:** one value each, with no keys or expressions.
- **Size:** up to 1920 × 1080, 240 frames and 64 nodes.

Begin with your own comp, and anything that can't go in is named. Moving
between the stages starts a new undo history.

## When something is refused

| It says | What to do |
|---|---|
| Lessons can't use "read" | Build the picture from the nodes above |
| The start already passes every check | Move a check to something the answer changes |
| The answer doesn't pass a check | Widen its limits, or change the answer |
| The checks pass without setting … | Take that step out, or add a check it matters to |
| The test took over 60 seconds | Make the comp smaller, or its Blurs and Glows |
| It needs a newer ProtoStar | Update ProtoStar, then import it again |
| 1 installed lesson is damaged | Import the same file again to repair it |

## Examples to open

- [`lessons/examples/lift-the-card.pslesson`](../lessons/examples/lift-the-card.pslesson):
  the smallest useful lesson, made in the Creator.
- [`design/ux/lesson-library/neon.pslesson`](../design/ux/lesson-library/neon.pslesson):
  a glow with two checks, one for each way to get it wrong.
