# Projects and versions

Sooner or later someone says "the one from Tuesday was better". This lesson
is about still having it.

## The ideas {#ideas}

### A folder for each shot {#folders}

```
balloon/
  comps/     balloon_v001.comp, balloon_v002.comp
  footage/   what came in: never changed, never saved over
  renders/   what came out: can always be made again
```

Keep what came in apart from what you made. Footage is precious. Renders
aren't: the comp can make them again.

### Never save over yourself {#versions}

Each time you try something new, or before you show anybody, save a new
version: `_v001`, `_v002`. A comp is a small text file, so a hundred versions
cost nothing. A word like *final* in a name is never true for long.

Give the render the same number as its comp. Then anyone can tell which comp
made which picture.

### A comp points at its footage {#paths}

The comp file doesn't hold your footage, only where it is. Move the footage
and the comp can't find it. So move the whole shot folder, not parts of it.

### Frames or a movie {#renders}

- **EXR frames** to work on further. They keep every bit of light, and if a
  render stops at frame 80 you can start again from 81.
- **A movie**, MP4 or MOV, to show somebody.
- **PNG** for a still, or for the web.

## Try it {#try}

1. Menu, File, Save as. Call it `first_shot_v001`, in a new folder.
2. Change the colour of the sky.
3. Press Ctrl+Alt+S. Now you have version 2.
4. Open version 1. It is as you left it.

This lesson has nothing for ProtoStar to check: your folder is the proof.

## In other apps {#aka}

Nuke: *Save New Comp Version* · After Effects: *Increment and Save* · Fusion
and Resolve: saved versions of a comp

## Check yourself {#check}

- **You hand a shot to a friend. What goes along?** The comp and the footage,
  in the same folder. They can make the renders themselves.
- **The computer stopped before you saved. Is it lost?** No. ProtoStar writes
  down each change as you make it, and brings them back when you open the
  comp again.

## For developers {#dev}

The file format is plain JSON, described in `design/specs/data-model.md`, so
versions can be compared as text.
