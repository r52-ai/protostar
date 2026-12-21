# What compositing is

Compositing makes one picture out of several. A balloon that was never there
drifts over a real sunset. A title sits behind a hill. Nobody should be able
to tell.

## The ideas {#ideas}

### A plate and an element {#plate}

![The plate: the scene everything goes into](plate.jpg)
![The element: what gets added](element.jpg)
![Together](together.jpg)

The **plate** is the picture you start from, usually what the camera filmed.
An **element** is anything you add: a render, a title, smoke, a person filmed
somewhere else. One shot may have two elements or two hundred.

### A recipe, not a painting {#recipe}

In a paint program you change the picture itself. Here you build a recipe.
Each step is a **node**: one reads a file, one blurs, one lays a picture over
another. **Wires** carry pictures from node to node, from the top down.

Nothing is used up. Change a step near the start and everything after it
updates. Your footage on disk is never touched. And because the recipe holds
for every frame, fixing frame 1 can fix all two hundred.

### A goes over B {#a-over-b}

[Merge](../../nodes/merge/lesson.md) joins two pictures. **B** is what is
behind, **A** is what goes in front. Keep the plate running through B all the
way to the end, and let each element join it as an A. Any graph built that
way can be read at a glance.

## Try it {#try}

The balloon is made but not in the picture. Find the node called `Comp`: its
A input is empty. Drag a wire from the dot under `Balloon` to that A.

Then click `Plate`, `Balloon` and `Comp` in turn and press 1 to look at each.
You can look at any step of the recipe, not only the last.

## In other apps {#aka}

After Effects stacks **layers** instead of wiring nodes: the top layer is A
and everything under it is B. ProtoStar's Timeline can list the same comp
that way, with **Connections**. Nuke, Fusion and Blender's compositor use nodes, as here.

## Check yourself {#check}

- **What happens if you swap A and B?** The plate covers the balloon, because
  a plate is solid everywhere.
- **You delete the Merge. Is the balloon gone?** No. Its nodes are still
  there, only not joined to the plate.

## For developers {#dev}

The graph is described in `design/specs/data-model.md`. A picture is worked
out only when something asks for it, and only the nodes it needs are run.
