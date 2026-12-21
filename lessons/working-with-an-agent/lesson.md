# Working with an agent

You can build a comp by hand, or ask an agent for it and fix what it gets
wrong. Either way the result is the same kind of graph, and it is yours to
change. What you need is an eye for what is wrong, and words for it.

## The ideas {#ideas}

### What the agent gives you {#graph}

Not a finished picture that you take or leave. It gives you a **comp**: named
nodes, with wires and settings. If the title is too bright, you don't ask for
a new one and hope. You open the node and turn it down.

### Ask for a shot, not for nodes {#ask}

Say what the viewer should see and feel, and what must stay as it is.

- Weak: *"Add a glow node."*
- Better: *"Make the sign look switched on. It should light the wall just
  around it. Leave the rest of the street dark."*

Name the footage, the length and the mood. If you have a picture that shows
what you mean, say what it is you like about it.

### Judge, then say one thing {#judge}

Look at the first, middle and last frames. Look at the edges up close. Then
name what is wrong, where and how much: *"The rim on the left shoulder is too
bright, about half"*. Change one thing at a time, or you won't know which of
them helped.

This is what the other lessons are for. "It looks fake" gets a guess. "Its
blacks are darker than the plate's" gets a fix.

### Who does what {#who}

Ask the agent for what takes long and is dull: setting up the graph, trying
five versions, the same fix on forty shots. Keep for yourself what takes
taste. Small last changes are often quicker by hand.

Everything the agent does can be undone in one step, like your own work.

## Try it {#try}

![What came back](before.jpg)
![One setting later](after.jpg)

An agent built this title and the words get lost in the sky. It left a soft
`Shade` behind them with its strength at 0. Raise the A of its Colour to
about 0.55.

Or ask an agent: *"The title is hard to read. Darken the sky behind the words
only, as gently as you can."* Then look at which node it changed.

## In other apps {#aka}

Blender, Houdini and others can be driven by agents through add-ons, in the
same way. Video models make the pixels directly: quick, but there is no graph
to open when one thing is wrong. The two go well together. Make an element
with a model, and place it here.

## Check yourself {#check}

- **The agent's comp is good except for one colour. What now?** Change that
  colour yourself.
- **Which says more: "make it pop" or "the face should be the brightest
  thing"?** The second. It can be checked.

## For developers {#dev}

Agents use the same commands as the app, over MCP, Python or the command
line. Start at `docs/compositing-playbook.md` and the README.
