# Cryptomatte

Cryptomatte gives you a matte for any object of a render, by its name: the
car's windows, one wheel, every tree. The renderer has already worked the
mattes out, soft edges and all, so nothing needs to be traced or rendered
again.

## Using it {#using}

| Setting | Also called | What it does |
|---|---|---|
| Matte list | names | The objects to cut out, with commas between them. `*` stands for anything, as in `wheel_*`. |
| Cryptomatte | layer | Which set of mattes, when the render has several: by object, by material or by asset. Empty takes the first. |

| Output | What it gives |
|---|---|
| out | The objects cut out of the render: their colour, premultiplied, with their matte as alpha. |
| matte | The matte alone, to connect to another node's mask. |

To find a name, click the object with the sampler: for a render with a
Cryptomatte it lists what is under the pixel, the most coverage first. A
name that isn't in the render gives an empty matte.

To change one object, connect `matte` to the mask of a
[Grade](../grade/lesson.md). A blur or a transform before this node would
ruin the mattes, so put it straight after the Read.

## The ideas {#ideas}

### Every pixel lists what is in it

An ordinary ID pass holds one number a pixel, so it can't describe an edge
where a wheel covers 70% of the pixel and the road 30%. A Cryptomatte holds
a list instead, the most first:

| | ID | Coverage |
|---|---|---|
| 1 | wheel | 0.7 |
| 2 | road | 0.3 |

The matte of "wheel" is the coverage beside its ID, here 0.7. Motion blur,
defocus and fine hair come out right too, since the renderer counted them in
the coverage. Each layer holds two pairs, `CryptoObject00` the first two,
`CryptoObject01` the next, and six pairs is usual.

### Names become numbers

A pixel can't hold the word "wheel", so the name is **hashed**: run through
a sum that always gives the same 32-bit number for the same name, and
almost never the same for two. The node hashes the name you type and looks
for that number. Many files also hold a **manifest**, a list of all the
names; `*` looks through it, so it needs one. This node reads a manifest in
the file's header, not one kept in a separate file. With no manifest, type
whole names, or an ID as `#` and its eight hex digits.

### IDs aren't colours

The IDs sit in a layer's red and blue, but they are labels. Halfway
between two IDs is a third that means nothing. So ProtoStar keeps them as
they are in the file: never converted between colour spaces, kept at full
32-bit precision, and at a proxy size picked from one pixel rather than
averaged.

### Sharing an edge

On an edge, the render's colour belongs to several objects at once and can't
be split exactly. `out` gives the object its share by coverage: with alpha 1
and a matte of 0.7, 70% of the pixel's colour.

## In other apps {#aka}

Nuke: Cryptomatte · After Effects: Cryptomatte · Fusion: Cryptomatte ·
Blender: Cryptomatte

## Checked against {#checked}

The published hash values of MurmurHash3, and Psyop's Cryptomatte
specification for the layers, the header and the exponent rule
(`crates/protostar-nodes/tests/cryptomatte.rs`). The mattes themselves are
checked on an image made by the tests, worked by hand.
