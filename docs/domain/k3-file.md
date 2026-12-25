# The K3 project file

What a `.k3` file holds, as this build reads it — and what it does not hold yet. The grammar below
was measured on the 7.6.1289 (1 June 2021) projects, one small scene of the 7.4 build and a wardrobe
of 8.0.1093.25324 (§Versions), and every number in it is checked by the reader's own tests
(`crates/import/src/k3/`) against the fixtures in `crates/import/tests/fixtures/k3/`. The original
research is kept in `docs/research/k3/`; this file is the source of truth, that folder is the
evidence.

The programme is not a dependency, not a format we write, and nothing here is copied from its
sources: the numbers below are observations of its output, and its parametric layer is described in
our words where we could prove what it means.

## Why it matters

A cabinet that a workshop built in K3 cannot be retyped by hand. The file keeps the geometry, the
tree of objects and the parts' names and sizes; a reader turns that into a Z3L document, so the first
day in this program starts from the shop's own work. What the file does **not** keep in a form we can
prove is everything a shop would edit next: the panel's machining, the material of a board, the UV
map. Those are counted and refused rather than guessed.

## Versions

A K3 file states its version in exactly one place: the title sentence in the header, in CP1251, as
`sentence … Версия 7.6.1289 1 июня 2021г.`. The header's version byte is not it — every sample
carries `01`. The numbers in this document, and every test behind them, were measured on
**7.6.1289 (1 June 2021)**, against one small scene of **7.4.1659 (1 November 2018)** and against a
wardrobe of **8.0.1093.25324 (23 October 2020)**.

**A build is not a dialect.** Measured on that 7.4 scene (`1-74.k3`, 230 674 B): the container, the
eight sections, the pool (6 blocks, 79 records), the element list and the scene tree all read by the
same rules as 7.6 — one root, an upright and a shelf as type-7 units over type-14 panels, and a
unit-66 carcass carrying its skeleton. So the reader has one set of rules and no layout table; what
one build spells differently is a unit's four-byte tag, not the grammar.

That tag is **not** a version constant either. A 7.4 scene's board units open with `00 01 00 00`
where every 7.6 sample opens with `ff f2 ff 00`, and the header behind the four bytes is identical
(`+23` block, `+25` kind, `+27` record, `+31` position, `+35` finish). One 7.4.2295 file holds
`ff f2 ff 00`, `00 01 00 00` and `ff 18 ff 00` for the same kinds, another only `ff f2 ff 00`. So
the tag is a per-unit value whose meaning is unproven and a unit is proved by its block — `+23`
fitting the prefix, the matrix at `25 + block` ending in `[0, 0, 0, 1]`, the children filling the
node — rather than by a tag a build may spell otherwise (K16).

**A 7.4.2295 project reads as a scene too.** Measured on `72.k3` (6 942 097 B, a kitchen) and its
7.6.1289 re-save `3.k3` (6 838 179 B, the same shop) on 2026-12-11: both files have 22 roots whose
declared sizes end exactly on section 6, 354 blocks, 369 prototypes and 1 963 mesh records, and both
place 2 011 leaves from a block, 981 from a parameter record and 2 218 guide lines. The 7.4 file is
8 532 nodes against the re-save's 8 530, and the difference is the shop's own edit, not the reader's:
`3.k3` holds two more boards (a plinth and a resized bottom) and one less machining node. Every
matrix is world with the translation in the fourth column, and the parts stand in section 2's frame.
Its 2 860 `ElemName` values name plinths, screws, eccentrics and feet, and its 1 077 `ProtoParams`
recipes carry cabinet and shelf parameters. Four things this build had assumed were what stopped
it, and all four are now rules: a group's matrix may start 31 bytes into the payload, a pool's
declared blocks are a page and the chain continues past it (354 blocks in eight chains), a leaf's
prototype id counts the parameter records between the chains as well (369 prototypes), and the pool
begins at the earliest announced block, not at the first parameter record (K24).

**An 8.x project is spelled in two-byte text (K26).** Measured on two files of **8.0.1093.25324 (23
октября 2020)** — `80_7.k3`, a wardrobe of 1 883 576 B, and `81_1.k3`, a kitchen of 28 395 796 B, the
latter in `local/k3/` because it is too large to carry. The container, its ten-pair section table
(the reader's eight start sixteen bytes into it), the world box and the chunk list read by the same
rules as 7.x — but **every string is UTF-16LE, two bytes per character, and a chunk header's length
counts characters rather than bytes**. `$Material` opens the wardrobe's section six as
`0a 24 00 4d 00 61 …`: ten characters, twenty bytes; `$ProtoInfo` opens the cabinet's as
`0b 24 50 72 6f …`: eleven characters, eleven bytes. Descriptions follow the same rule, and a text
record states its length in bytes in both builds while holding the same `\0`-separated fields in the
build's own encoding. The title in the header stays CP1251 in every build measured, 8.x included.
The wardrobe's chunk list is 70 names against the cabinet's 48: the 7.6 set plus the material and
colour family (`$Material`, `$TSmooth`, `$TMix`, `$LookNum`, `$Color`, `$Specular`, `$Texture`,
`$TScale`) and the shop's own columns (`AngleType`, `Article`, `FurnKind`, `PrimM`, `HoleType`,
`EuroCut`, `FixHzs`, `SumCost`, `AccPlace`, `NSysDoor`, `MoveDoor`, `VirtID`, `VirtClass`). Its
element list reads 661 names, the first of them `Полотно панели`, `Цоколь`, `Стенка накладная`.
**An 8.x record states its own tail.** Measured on the wardrobe and on the kitchen (both
8.0.1093.25324): a record opens with the same 14 bytes and stores the same vertices, edges, sides,
faces and contours, but two things differ, and neither of them is selected by a version number. A
`u16` lead stands between the edges and the side array (zero in every record of both files), and the
tail is not typed: it is `u16 corners, u16 normals`, then `corners` twelve-byte entries and `normals`
sixteen-byte entries and a zero `u16`, so its length is `4 + 12·corners + 16·normals + 2`. A corner
entry is a vertex, the face it belongs to (or `0xffff`), and its texture coordinate; a normal entry is
a vertex, the face it is flat on (or `0xffff` for a smooth normal) and its direction. The reader
frames a block under each spelling this build knows and keeps the one that consumes the whole run —
every count spent, every id unique, every contour closing, every tail ending in zero, every corner
and normal naming a vertex and a face the record holds — and a tail neither spelling frames is a
sentence naming the byte (K26).

The wardrobe reads as one: **90 blocks, 451 mesh records, 99 prototypes, one root, 662 elements and
35 boards**, its box `1902 × 606 × 2202 mm`, and its conversion creates 2 106 nodes — the 35 boards
as panels (34 of them named by the element list, one the list leaves unnamed), the parts it draws
from a prototype's parameters as solids, and its guides. Measured on 2026-12-11.

**The kitchen's tree reads (K27).** `81_1.k3` (28 395 796 B, in `local/k3/`) holds **743 blocks, 4 042
mesh records and 774 prototypes** — exactly the page count it declares — and a scene of **47 roots**
with 1 788 instances, 946 solids, 3 107 lines, 2 442 groups, **127 panel containers** and 51 nodes of
a type this build leaves opaque, its box `3135 × 3100 × 2590 mm` and 2 230 element names. Its panels
write a trailer that states its own length rather than the wardrobe's eight zero bytes, which is what
had kept the tree unproved (below). It converts too (K28): **7 931 nodes, 127 boards**, the element
list naming 88 of them and leaving 39 unnamed, the 946 parts drawn from a prototype's parameters
counted as solids, 20 bands, 32 machinings and 51 nodes of an unmodelled type left behind. What it
carried that no other sample did is a board whose back is a face with **eight holes in a 2 × 4 grid**
30 mm apart, which the bridging below had to learn to cut.

`110.k3` (1 436 886 B) is a 7.4.2295 cabinet and reads as one too: its pool begins with a page
header at 41 436, before three blocks and three parameter records, and holds 34 blocks, 41
prototypes (34 blocks and 7 parameter records) and 391 mesh records; its tree is one root at
1 290 311 with seven children, 8 boards and 143 leaves. Every leaf names a prototype in that
41-entry list: 103 name a block and 40 name one of the seven parameter records (cylinders), so the
conversion creates one product, 8 panels, 119 bodies, 40 solids, 125 containers and 64 guides
(K17, measured 2026-12-15). `$ProtoInfo` in this file is the shop's layer table of 8 records and
not a prototype table (K29). Measured on 2026-12-11 after the pool's start was fixed: the reader
had begun the pool at the first parameter record in front of a block, which left the first three
blocks out of the prototype list, so every leaf named a block three entries away and the file was
refused. `1517.k3` (71 453 B) is a different question: it holds a 76-byte prefix, a `u32 1` and one
209-byte type-6 leaf and no mesh record at all, so it is refused with a sentence saying it carries
no geometry rather than imported as an empty product.

A file the reader cannot place is refused with the title the file itself carries, never with a
version this build does not read (K12).

## Container

```text
+0    bytes[7]   CA 33 53 63 65 6E 65        # 0xCA + "3Scene"
+7    u8         marker (FF in every sample)
+8    u8         version byte (01 in every sample)
+9    u8         title length
+10   bytes[n]   title, CP1251 with a NUL
then  TLV records, then section 0
```

A TLV is `u8 tag`, and — unless the tag is 0 — `u8 length` and `length` bytes of value. **Tag 0 is a
one-byte terminator**: the section table follows immediately, with no length byte. `tag=4` with
length 80 is the section table:

```text
+0    bytes[12]  unknown
+12   u32        heap or service value
+16   Section[8] { u32 absolute offset; u32 byte length }
```

Every section is bounds-checked against the file before it is read: an offset past the end, or a
length past the end, is a refusal naming the byte. What the eight sections are:

| Section | What it holds |
|---:|---|
| 0 | a preview bitmap and its palette; nothing the editor reads |
| 1 | a short service block |
| 2 | the product's world box as six `f64` (`xmin, ymin, zmin, xmax, ymax, zmax`, millimetres), then the platform name and a catalogue of classes and records |
| 3 | the user's coordinate system (a name like `ArtUcs…` and one 4×4 matrix) — a frame, never a placement |
| 4 | a short service block |
| 5 | a flat parameter table with colours and material ids |
| 6 | the named attribute chunks, the geometry pool, and the scene tree |
| 7 | service data and settings |

Sections 0, 1, 4, 5 and 7 are not decoded; they are kept as bytes when a caller asks for a dump.
Section 2's box is the reader's final check: the world box of everything it placed must equal it, or
the file is refused.

## Section 5: the parameter table

```text
record = u32 length, u16 type, u16 name_length, bytes[name_length] name, bytes[length - 4 - name_length] value
```

The type chooses the reading: `2, 5, 7, 8, 0x0C` are `f64`, `1, 6, 10, 13, 14, 15, 16, 17` are
`i32`, `3` is a byte and `4, 0x12` are CP1251 text. A record whose length does not fit its type is
kept raw. This table carries the file's colours and the ids of its materials; no consumer reads it
yet.

## Section 6: the attribute chunks

The section opens with named chunks, each a name, a description and a payload:

```text
chunk = u8 name_length,   characters[name_length] name_ascii_with_NUL,
        u8 desc_length,   characters[desc_length] description_with_NUL,
        payload
```

A `characters[n]` field is `n` characters including the terminator, one byte each in CP1251 or two
bytes each in UTF-16LE; the build says which by its own bytes and no version number decides it
(`crates/import/src/k3/text.rs`, K26). A UTF-16 field of ten characters spends twenty bytes, so the
payload that follows starts where the field ends and never at `at + 1 + length`.

A payload is a 5-byte header followed by records of `u8 type`, `u32 length`, `length` bytes:

| type | length | value |
|---:|---:|---|
| 1 | 8 | an `f64` |
| 1 | other | a CP1251 string, up to its NUL |
| 2 | 8 | an `i64` — a service record, skipped |

The chunks that carry meaning for a conversion:

| Chunk | Meaning |
|---|---|
| `ElemName` | the strings of the element list — a part's name, in the order the parts are stored |
| `XUnit`, `YUnit`, `ZUnit` | three `f64` arrays parallel to `ElemName`: a part's size on each axis |
| `Length` | the fourth parallel array of the same list |
| `ProtoParams` | recipes as `key=value` strings, keyed by code (`110101`, `111101`) |
| `ProtoAtNm`, `FixHole`, `Komplekt` | which chunk holds the geometry pool; any of the three may be the one, and the reader takes the pool where the framing proves it, not by the name |
| `$ProtoInfo`, `$Cinema`, `ObjType`, `PlaceType`, `PriceID`, `FixID`, `KBID`, `KCID`, `KDID`, `KEID`, `KID` | a factory's own metadata |
| `FurnType` | the furniture types the project states, as the classifier's six-digit codes |
| `ProtoParams` | one parameter recipe per prototype-created object, keyed by its `FurnType` code |

Where the columns are the same list, entry `i` of `ElemName` is the part whose size is entry `i` of
each array: the cabinet's 74 names with their 36 sizes pair row for row through the rows the list
anchors. For a cabinet this list is the parts and their edges in storage order — a panel blank
(`Полотно панели`), then one entry per banded edge (`Кромка`), then the named element itself (`Полка`,
`Стойка`, `Дно`, `Крышка`, `Задняя стенка`, `Фасад 'Глухой'`). A banded edge's entry carries the edge
length in `XUnit`; the band's material and colour are the product's own constants (7230 and 260 in the
cabinet sample) and are not read by this build.

**A size is paired with a name only when that pairing proves itself (K29).** The size arrays are
ragged and open with one `type 2` service record before their reals: the cabinet lists 74 names
against 36 sizes, the room (`1.k3`) 349 against 337, the wardrobe (`80_7.k3`) 662 against 222, the
kitchen (`81_1.k3`) 2 230 against 626, and the owner's `3.k3`/`72.k3` 2 862/2 860 against 953/951.
In the larger files the rows do not run beside the names at all — the room's sizes skip a row at
row 14 and never line up again, and in the kitchen a `Саморез` name sits beside a board's box. So the
reader keeps a size only when the three size arrays have one length, that length fits inside the
name list, every number is finite, and every row the list itself anchors reads as its element: a
`Кромка` entry carries one length on X and zeros on the other axes, a blank carries three positive
sides, and a complete board record's part agrees with its blank within the banding allowance (5 mm;
the aligned fixtures differ by 0.8 mm at most). Any row that disagrees drops every size of the file:
the names stay, no size is claimed, and the stored `k3.elements` list shows empty size fields rather
than a shifted row's numbers. The cabinet's and the small 7.4 sample's columns pass and keep their
sizes; `1.k3`, `80_7.k3`, `3.k3`, `72.k3` and `81_1.k3` fail and claim none.

### A node's name is its product's block, not its size (K20)

The list is **one block per product**, in the order the shop stores its elements and not the scene's:
a board is its blank, one `Кромка` per banded edge and then the part's own name, and the product's own
element closes its block. Measured on the owner's `72.k3` and his 7.6 re-save `3.k3`: `3.k3`'s 22 scene
roots read as 20 blocks whose board counts are `12, 10, 1, 15, 12, 8, 8, 8, 9, 6, 6, 6, 7, 12, 14, 6,
6, 6, 8, 2`, and the pairing with the scene's roots is *not* the scene order (the dishwasher is third,
the two plinth roots share the last block).

Nothing ties a record to a node: no node states an element index (`UnitPos`, `ParentPos` and
`CommonPos` appear nowhere in the tree, and the chunks named for them hold sorted sets of values, not
columns), and a record states no position code and no box — the size arrays reach 953 entries against
2 862 names, and past that a record has none. So a board is named by the one content it shares with
its record, **how many edges it bands**: a product takes a block whose band counts are its boards'
own, and inside the block a board takes the next part with its own count. Parts the file makes
identical — `Дно` and `Крышка` of one carcass — are told apart by that order alone.

The band count is the file's own word about a part beside the blank: the prefix byte `3` or `4`, or
`14` (both measured), and a strip whose cap does not cover the blank still counts. A block may hold one
record more or one fewer than the tree has boards — the room lists one board less, the kitchen one
more — and that one record is matched rather than losing the product its names. **A same-count tie is
decided by the board's own position code where the part's standard name states one (K23):** the file
still carries no `TElems` rows and no stored field reproduces the shop's block order (K20 ruled out
the unit counter, and the blank's prototype id repeats across boards of one shape), so `Стойка`
binds to a code-11 upright, `Полка`/`Дно`/`Крышка`/`Горизонт` to a code-12 shelf and `Задняя стенка`
to a code-13/14 wall; a shop's own name keeps the stored order. Measured on the owner's `3.k3` and
`72.k3`, all 36 and 32 `Стойка` land on uprights and every `Полка` on a shelf, with no fixing name on
a board.

### The set a project made with a database export carries

A project saved after the programme linked it to its own catalogues writes more chunks than the
cabinet sample does. `1.k3` (7.6.1289, 788 762 B, 349 elements, 159 units, 55 chunks) adds:

| Chunk | What it holds |
|---|---|
| `UnitPos`, `ParentPos`, `TopParentPos`, `DetailPos`, `CommonPos`, `LevelPos` | the element tree by number: 283, 82, 8, 27, 241 and 4 values, each the ordinal of a unit or a part |
| `VirtID`, `VirtClass` | 36 values each — the programme's virtual objects, not document units |
| `ObjType`, `PlaceType`, `AngleType` | one value each, zero in this file |
| `FurnKind`, `UnitName`, `CutType`, `PrimM`, `Article` | present and **empty**: the newer attribute set, unused by this project |
| `FixOnInfo`, `BandOnInfo`, `GapValue`, `Selobj`, `ProtoMdf` | the fixing and banding requests, as strings |

The one thing it does **not** add is a type per element: its `FurnType` chunk holds ten codes, each
appearing once, except `350100` (a longitudinal profile rail) which appears three more times as the
key of three recipe records in `ProtoParams`. So the classifier stays a dictionary here too, and the
board's position code in its unit block remains the only per-board type the file states.

The chunk lengths are **not** a framing rule: a chunk's payload has no declared length, so what
bounds it is the next chunk's name and the scan that finds the names is a heuristic. That is why the
geometry pool is located by its own framing, why a chunk name only says where to start looking, and
why the number of chunks a section appears to hold is a scan result and not a promise — the cabinet
sample yields 48 candidates.

## The geometry pool

Section 6 holds the project's prototypes as chains of blocks:

```text
chain = u16 separator (0), u32 mesh_count, repeat mesh_count times: MeshRecord
```

Between two blocks of a chain there are exactly six bytes — a zero and the next block's count —
and between two records of one block there are none. A chain ends where a parameter record or the
scene tree begins. A 7.6 file opens its geometry with a page header (`u32 block_count` before the
first separator, which is the count of blocks in that page), and a 7.4 file may keep chaining blocks
past it — `72.k3` states 64 and holds 119 in its first chain, 354 in eight chains altogether — so the
chain is read to its end and the page's count is only where the chain is announced (K12).

A page header in front of the first blocks is the pool's start even when a parameter record in front
of a later block announces that block too. `110.k3` opens with three blocks before its first such
record; beginning the pool at the record costs those blocks their places in the prototype list, and
every leaf then names a prototype three entries away. The rule is the earliest announced start: a
page candidate whose own chain reaches the later record is the pool, and one whose chain stops
before it is a run of bytes in the chunks and is discarded (K24).

A leaf's prototype is proved by both its id and its box: the code beside the id must be the one the
block computes, and the box the leaf states must *hold* the block's own surface (a prototype's box
may be wider than the surface it draws, so this is containment and never equality). The id alone is
not enough — two prototypes can share a code — and the box is what tells one from the other. Every
measured file counts the list from zero; a pool that begins after its first blocks makes the list
look one-based, which is why both readings are tried and the geometry is the proof (K12, K24).

A **parameter record** states a prototype without a mesh, and it comes between two chains:

```text
u16 kind, u16 type, f64 a, f64 b, f64 c, bytes[3]  # (2, 27): a cylinder, 31 bytes
u16 kind, u16 type, f64 a, f64 b, f64 c, bytes[6]  # (1, 30): a box, 34 bytes
```

`(2, 27)` is a cylinder of radius `a`, height `b` and `c` sides (`c` is 24 in each of `72.k3`'s 14
records); `(1, 30)` is a box `a × b × c`. A leaf that places one states the solid's own box — the
cylinder's `2a × 2a × b`, the box's `a × b × c` — which is how the parameters are proved. A record
the reader cannot parse where a prototype is expected is a refusal.

The prototypes are numbered in the file's own order, records included: `72.k3` has 368 of them, 353
blocks and 15 parameter records. The leaf's `u32` names one of them.

A mesh record:

| Field | Type | Size |
|---|---|---:|
| vertices, edges, faces, contours, code | `u16` × 5 | 10 |
| reserved (0) | `u32` | 4 |
| vertices | `f64[3]` | 24 each |
| edges | `u16 v0, v1, flag` | 6 each |
| lead (8.x only, 0) | `u16` | 2 |
| edge topology | `i16` × 4 | 8 each |
| faces | `i16 first_contour, flags` | 4 each |
| contours | `i16 first_signed_edge, next_contour` | 4 each |
| edge angles | `f32` | 4 each |
| tail | see below | typed, or counted |

The code's high bit is set and its low fifteen bits are the mesh's **block-local id**, which is
unique inside its block and repeats freely across blocks. Indices on disk are 1-based. Two tails are
measured and the block's own framing chooses between them:

```text
typed   = u16 type, then 4 bytes (type 0) or 12 + 20·nv (types 1, 2), ending in two zero bytes
counted = u16 corners, u16 normals, corners × 12, normals × 16, u16 0
```

The typed tail is the 7.x one: its `u16` type decides its length and nothing else does. The counted
tail is the 8.x one and states its own two arrays, so a length follows from its own counts. A tail
neither spelling frames is a refusal naming the byte. What either spelling's arrays hold is kept as
bytes: the typed arrays are a UV-like and a vector-like table, and the counted ones a per-corner
texture coordinate and a per-corner normal (K26).

## Local topology

Each edge `i` has two oriented sides, and the topology array says which face owns each and which side
continues the walk:

```text
side(+i) = (face_plus, next_plus, v0, v1)      # v0 -> v1
side(-i) = (face_minus, next_minus, v1, v0)    # v1 -> v0
```

The first and third fields are **face numbers**, not edge numbers. A face record names its first
contour; each contour names its first side and the next contour of the same face. Contours are walked
until the start side comes back, and the walk must agree with its owner on every step: an owner that
is not the face being built, a side used twice, a chain that does not close or a contour never
reached is a refusal. The first contour of a face is the outer one and the rest are its holes.

Sides whose owner is 0 are open boundaries — an open shell is a legitimate object, and nothing closes
it. A side whose owner is `-i` is external: its `next` field read as `u16` is `0x8000 | neighbour`,
where the neighbour is a mesh id **inside the same block**. Two external sides that name each other
and whose endpoints meet in reverse order are welded, and only those: a shared position without a
mutual reference is two different points. The ends are compared at a micrometre plus five parts in a
million of the corner's own coordinates, because the file computes a seam through transforms and
rounds it — the kitchen's worst pair stands 0.0005 mm apart on a corner 119 mm out, while every other
measured file is exact to 1e-13 — and the **nearest** partner wins, because one record may answer the
same neighbour on two sides a micrometre apart (ADR 0288).

## The scene tree

The tree sits at the end of section 6:

```text
u32 root_count
SceneNode roots[root_count]
SceneNode = u16 type, u32 payload_size, bytes[payload_size]
```

A node's end is `start + 6 + payload_size`. The types this build knows:

| Type | What it is | What it ends with |
|---:|---|---|
| 2 | a line | 25 unknown bytes, then two world points as `f64[3]` |
| 6 | one instance of a prototype | a fixed 184-byte suffix |
| 7 | a group | a matrix, a raw box, a child count, then its children |
| 14 | a panel container | the same as type 7, with a longer unknown prefix, then its trailer |

A type-6 suffix, counted from `node_end - 184`: the `f64[16]` world matrix (row-major), two unknown
bytes, a `u16` block code, six `f64` of the block's local box, and a `u32` prototype id. The prefix in
front of it is 25 to 67 bytes and varies, so the matrix is found from the end and never from the
start. The block code equals `0x8000 | (highest block-local mesh id + 1)` and is a check, not a
reference; the prototype id is the reference. The id counts the file's prototype list, which every
measured build counts from zero — 7.6 and 7.4.2295 alike — but nothing in the file states the base,
so both readings are tried and the code (or a solid's box) is the proof. A one-based reading is a
symptom of a pool that began after its first blocks (`pool::locate`, K24).

A type-7 or type-14 node's children follow a matrix, a raw box and a `u32` child count at the fixed
place from the matrix. The prefix before the matrix is not decoded, and it is 25 to 67 bytes long —
a 7.4 group's can be 31. The reader therefore tries every offset of the payload as the matrix's
start and keeps the candidate whose last row is `[0, 0, 0, 1]` within `1e-9` (a 7.4 file writes
`0.9999999999999998`) and whose exactly `child_count` length-delimited children fill the rest of the
node, preferring the earliest candidate whose later ones are its own descendants.

**A type-14 panel's trailer.** A 7.x panel's children end exactly on its node. An 8.x panel writes a
block after them that states its own length:

```text
u32 kind, u32 length_with_presence_bit, bytes[length & 0x7fff_ffff]
```

The 8.0 wardrobe writes the empty statement — kind `0`, length `0` — and the 8.0 kitchen kind `2` and
a block of 326 to 612 bytes that opens with `u32 1` and an identity `f64[16]` and continues into a run
of records this build does not decode. Only the two words are checked, against the bytes that remain:
a trailer that does not land exactly on the node's end is a refusal naming the offset where the
children end. Accepting "whatever is left" instead framed six false root streams inside the kitchen's
parameter area and made the wardrobe's own tree read a wrong root, which is why the block is framed
and not skipped (K27).

Every matrix in the tree is **world**, leaves included: a leaf's matrix alone reproduces section 2's
box, and multiplying a parent's matrix into a leaf breaks it. A group's child is therefore
`inverse(parent) * child` in our terms. A determinant of −1 is a mirror; it is baked into that
instance's vertices, because a placement is rigid.

Lines are world points already, and are guides rather than bodies: nothing is drilled or extruded
from them without a decision of the maker's.

A carcass is a product, and everything under it is its skeleton. The object K3 calls a product is a
type-7 unit whose kind is `66`: it states the object's box, its own matrix and, through the element
list, its name, while its children are the segments, the text and the linear dimensions that draw it.
None of those is an object of the shop's — they are the object's definition — so the conversion takes
the box, the placement and the name and counts the children instead of creating them, and the group's
other children (the boards, the fixings) are planned under that product. A project with no carcass
object, like the cabinet sample, keeps the box its recipe states.

## Reading the tree

The tree is found by trying: the file's roots must end exactly on the end of section six, and the
count in front of them may also be a nested group's child count, so the first position whose stream
accounts for the whole section is the one.

**A node type this build does not model is opaque.** The three fixtures use types 2, 6, 7 and 14,
while `1.k3` also writes a type 16 — its room, one node holding the four walls, the floor and the
ceiling — and types 0 and 8 among a board's machining. Such a node is read by its own declared size
and nothing is made of it: its type is kept, the conversion counts it, and its framing advances the
cursor like any other. Refusing it would refuse a whole file over one record, and `1.k3` proved how
much that costs: the type-16 room is what makes its root stream frame, so without the rule the scan
skipped the true tree and read a false candidate inside a product — one panel per product instead of
the eighty-six boards the seven products hold. A type-6 node is read from its end — the fixed 184-byte
suffix — and a group is read from its matrix, which is found by its last row within `1e-9` of
`[0, 0, 0, 1]` and then proved by exactly `child_count` nodes filling the rest of the group. A node of
a type this build does not know, and a group whose children do not reach its end, are refusals.
Machining — the type 0 and type 8 nodes K3 nests under a board — is counted apart from a type nobody
has decoded, because the shop asked for it and this build cannot place it yet.

The box a leaf states beside its matrix is the *prototype's* box, not the part's: the hinge carries
one that is seven millimetres wider than the plate it draws. So a world box is measured from the
triangulated bodies and their placements, never from those local boxes — which is also the check the
research used to prove the tree.

## From a matrix to a placement

A matrix becomes a `Placement`: the translation is its fourth column and the rotation is the 3×3 that
is left, with each column made unit. The column's length is a **scale**, not part of the turn. A
placement is rigid, so the scale is baked into the instance's vertices on the same pass as the
mirror: a determinant of −1 reflects z and winds every face the other way, then the vertex takes its
axis's factor, and the placement keeps the proper turn `R · diag(1, 1, −1)`. The pair still draws
exactly the world the file did, and the body stays a mesh the document can move and boolean.

The scale is not rare: `110.k3`'s screws state `0.082`, a catalogue hinge in `72.k3`, `3.k3` and
`110.k3` states `2.13828`, and two of `72.k3`'s fittings state `1000`. Every one measured is uniform,
but the reader takes the three columns separately because a mesh can. A group's own scale does not
enter its children's placements: every matrix in the tree is world, so a child's offset is the
parent's rotation applied to the difference of the two world points — dividing by the parent's scale
moved `110.k3`'s screws by `0.082²`.

A shear — columns that are not perpendicular — has not been measured, and the turn-and-scale reading
would lose it; a file that states one is not approximated by a second rule yet.

## Which element names a part

The tree carries no names, so a name comes from the element list, and the list writes a panel as three
things in a row: its blank (`Полотно панели`), one `Кромка` per banded edge carrying that edge's
length, and then the part itself — `Полка`, `Стойка`, `Дно`, `Крышка`, `Задняя стенка`, `Фасад`. A
board is named by the one content it shares with its record, **how many edges it bands**, against its
product's block of the list (`docs/domain/k3-file.md` › *A node's name is its product's block, not its
size*; K20), and the same-count parts are told apart by that block's order; a board the list states no
record for keeps the shell's own name and is counted in `Skipped::unnamed`.

Everything else — a group, a product, a placed body — has no content a record shares, so the only
name the list can give it is a size match, and that match is used only where the size columns proved
their rows (K29, above). Where they did, a node takes the first unused element of its own size within
the tolerance, once each, and a product two different names share stays unnamed rather than choosing.
Where they did not — the kitchen `81_1.k3`, the owner's `3.k3` and `72.k3`, the wardrobe `80_7.k3` and
the room `1.k3` — no size is claimed, no placed part is named from the columns, the shell names
each node from its geometry (U182) instead of `Part N`, and the reader counts them in
`Skipped::unnamed_parts`: 2 382 placed parts in `81_1.k3`, 2 501
bodies and one box in `3.k3`, 630 parts in `80_7.k3`. A banded edge is never a part.

Even where the columns align, the size match is a match, not a key: two elements of one size are told
apart by nothing but their order, so the count of what the reader had to leave unnamed is what tells a
shop whether its file was read whole.

### A stored name the geometry refuses is an alias, not the identity (I8)

K3 can store a name that is false for the node it names — the owner's kitchen had 38 mm worktops called
`Карниз` and `Цоколь`, a 98 mm block called `Задняя стенка`, and groups that import as `81_1` because
the file states none. So the plan reads a stored name as a **claim** in the shop's standard part
vocabulary (the words above and in the classifier table) and checks it against the geometry:

- a name with no letter at all (`81_1`, `214`) or an old placeholder (`Part N`, `Group N`,
  `Imported model`) is a machine tag, not a name (`model::naming::machine_like`);
- `Стойка`, `Стенка боковая`, `Боковина` claim an upright panel (position code 11); `Полка`, `Дно`,
  `Крышка`, `Горизонт`, `Перемычка`, `Пол` claim a shelf (12); `Задняя стенка` and `Стеновая панель`
  claim a wall (13 or 14) whose thickness is at most a quarter of its narrower in-plane side; `Цоколь`
  and `Карниз` claim a trim strip at least four times longer than it is wide;
- `Полотно панели`, `Кромка` and `Отверстие` are never a node; `Группа …` must be a container and
  `Линия …` a drilling or a guide; a fastener word (`Саморез`, `Конфирмат`, `Гвоздь`, `Винт`,
  `Шкант`, `Экцентрик`, `Дюбель`, `Полкодержатели`) is not a panel or a container; a product word
  (`Шкаф`, `Стол`, `Корпус`, `Тумба`, `Ниша`, `Кухня`) is not a panel, a body or a line.

A name outside that vocabulary is the shop's own word and stays exactly as the file wrote it, and a
material name is never rewritten. Where the claim cannot hold, the node takes the name its geometry
gives it (`Panel 1380 × 600 × 38 mm`, `Group · 1 panel`, `Group · 12 panels, 90 parts, 6 drillings,
24 guides`) and the file's own string is kept as the `source.name` text property, so the node card and
the scene show both; `Plan::corrected_names` counts them and the import report says so. An unnamed
first-level group is summarized from what it holds instead of taking the file's name. The fixture
`misnamed.k3` is the cabinet `214.k3` with `Корпус прямой` rewritten as `81_1` and `Полка` as `Стол`;
its two corrections and the unchanged truthful names are the test. Measured on `81_1.k3`: 10 stored
names corrected, and every first-level group reads `Group · …` instead of `81_1`.

## The furniture classifier

The programme states what a furniture element *is* as six digits, and the file carries that
classifier in two places: the `FurnType` chunk of section six, and the *key* of every recipe in
`ProtoParams`. The digits are a **base** pair, a **type** pair inside that base and a **form** pair;
`000000` is the classifier's own "not classified". The bases a conversion meets are

| Base | What it names | Types that matter here |
|---:|---|---|
| `01` | a panel | `01` shelf, `02` upright, `03` wall, `04` face-mounted wall, `10` figured worktop |
| `02` | a profile | none this build classes |
| `03` | a length of kitchen stock | `01` worktop, `02` cornice, `03` wall panel, `06` bottom profile, `08` plinth |
| `04` | a bought fitting | `01` handle, `03` runner, `06` hinge and its cup, `08` lifting mechanism, `13` lock, `14` light, `24` an accessory with no family |
| `05`, `06` | an edge band, a fastener part | none: a band is a panel's property and a fastener is its own domain |
| `10`–`13` | a product and its carcass | `1000` a product with no stated kind, `1001`/`1101`/`1201`/`1301` a carcass, `1013` sofa, `1023` chair, `1033` armchair, and the kitchen appliances `1014` sink, `1024` hob, `1034` extractor, `1044` refrigerator, `1015` dishwasher, `1025` washing machine, `1055` basin |
| `20`–`23` | a door system and its leaves | `2000`–`2002` a sliding system, `2100`–`2102` a sliding leaf, `2301`–`2305` a hinged door |
| `30`, `31` | drawer systems and boxes | `3000` an extension system, `3101` a joiner's drawer, `3102`–`3107`, `3110` a bought box |
| `40` | a railing system | `4000` a hanging rail |
| `50` | a facade | `5001` a solid front; the display, combined and framed fronts are not named here |
| `51`, `60`–`63`, `70`, `80`, `90` | a decorative element, a facade's parts, a column system, a machining operation, a drawer section | none: a machining run is not a part |
| `00` | the classifier's own "not classified" | — |

The **form** pair never changes what a thing is: a bent shelf is a shelf, an inset door is a door. So
a code is looked up by its first four digits, and the table in `crates/import/src/k3/class.rs` has one
row per base and type. A form pair this build does not know is still the same kind of thing; the form
is where K3's own detail lives, and a shop's machining reads it, not a class.

The `FurnType` chunk is a **dictionary, not an array**: it holds each type the project uses once, in
ascending order (eighteen codes for the cabinet sample), and nothing in the file points into it — no
scene node, no pool block, no element of the list carries its index. So the chunk answers what the
project says it holds, never what one node is. A node's type is reached in two other ways:

- **A prototype-created object is known by its recipe.** `ProtoParams` keys a recipe by the type code
  and states the object's own lengths, so a group whose box is those lengths (in any axis order, to a
  micrometre) *is* an object of that type. The cabinet's carcass group is 300 × 298 × 720 mm and the
  `110101` recipe is `w=300 d=298 h=720`, so that group is a chipboard carcass and no other reading of
  the file produces those three numbers. A box that matches two recipes, or none, gets no type rather
  than the nearest one.
- **A *unit* states its kind, and a panel states its position.** Every unit K3's own constructors
  made is a type-7 node whose payload opens with a four-byte unit tag and carries a fixed header:

  | +0…+22 | +23 u16 | +25 u16 | +27 u32 | +31 u32 | +35 u32 |
  |---|---|---|---|---|---|
  | the unit tag and zeros | the length of the unit's own block (the prefix is `25 + this`) | the unit's **kind** | the material, or the bought record it names | the panel's **position code**, or `0`/`1`/`2` for a kind that is not a board | `100` on a board |

  The tag reads `ff f2 ff 00` in every 7.6 sample and in some 7.4 units, `00 01 00 00` or
  `ff 18 ff 00` in others, and its meaning is unproven (§Versions); the header behind it is the same
  in both.

  The kinds measured in three projects are `61` a board, `65` a profile member, `66` a product
  carcass, `68` a hinge, `69`/`70`/`71` the parts of a fixing, `72` a hanger, and `75` a linear
  member (`72.k3`, `3.k3`, `81_1.k3`). The position code on a board is the one K3's macro
  interface calls a panel's type, and it is exactly the value `setpan6par` takes:

  | code | K3 calls it | classifier | our class |
  |---:|---|---|---|
  | 11 | стойка — an upright | `010200` | `10.10` |
  | 12 | полка — a shelf | `010100` | `10.11` |
  | 13 | стенка накладная — a face-mounted wall | `010400` | `10.12` |
  | 14 | стенка врезная — an inset wall | `010300` | `10.12` |

  **Checked on every sample this build has.** `214.k3`: eleven twice (the two 720 × 298 × 16 uprights),
  twelve three times (the shelf and the top and bottom boards), fourteen twice (the 3 mm back).
  `110.k3`: eleven twice, twelve three times, **thirteen once** (a face-mounted wall), fourteen twice.
  `1.k3`: eleven 35 times, twelve 26 times, fourteen 25 times — including two 4 mm hardboard backs.
  The panel's own box confirms the reading: an upright is taller than it is wide, a shelf is not, and
  the inset wall is the thin one. So a board's class is read from the file's own number, and no name
  is consulted.

  The search, in the order a reader does it: take a type-7 node, read the `u16` at +23 and accept the
  node when `25 + that` is inside the prefix and the matrix sits there and the children fill the node
  (the tag in front of it is read as raw, never tested — §Versions); read `+25` for the kind; on kind
  `61` read the `u32` at +31 and take the class from the table above. A group whose block states
  `0xffff` is a plain container or a panel, not a unit.

  **A linear member (`75`) wraps its member unit.** Its block states a `LongType` at `+27` (`0`
  worktop, `1` cornice, `2` wall panel, `3` splashback, `4` cornice profile, `5` plinth, `6` bottom
  profile, `7` baluster), a material record at `+31`, and the member family at `+39` (`1` panel,
  `2` profile). Its child is the member unit itself: a board (`61`, planned as a panel with the
  long member's class) or a profile member (`65`). The wrapper is not a document node of its own.
  A profile member's block states its length as an `f64` at `+14` relative to the block and its two
  end cuts at `+70`/`+74` (start) and `+106`/`+110` (end): a cut kind (`0` none, `1` width around
  local `X`, `2` height around local `Y`) and an angle in radians. Its prototype solid's box is
  the section: `x` is the guide length and `(y, z)` the section rectangle (`27 × 40 mm` on
  `81_1.k3`'s two profile members; `16 × 100 mm` on `72.k3`'s two profile plinths). The profile is
  created as `Geometry::Profile(ProfileMember)` with an inline rectangular section, a straight
  guide and the file's end cuts; a plinth (`LongType` `5`) takes class `20.02` (`plan/notes/I9.md`).
  K3's bent long-member guide (`GetBentProf`) is not stored by any profile measured in the corpus.

  A unit of another kind keeps its kind and its material and gets no class from this file: its
  `FurnType` lives in the shop's catalogue, which the project references by number and does not
  carry. The kinds are named here so a diagnostic can say *what* the import left unclassified.

A code outside the table is not classified: the edge band, the profiles, the fastener parts, the
machining runs and the niches have no class in this build, and the import counts them.

## From a solid to a panel

A board's part list names its blank, and the file's byte for it is not a constant: the cabinet writes
`1`, the room sample writes `14`, and a 7.4 kitchen writes `1` with its strips at `14`. So the blank
is the part the file calls one **when it says so**, and otherwise the part with the largest volume
that reads as a board — a strip is a sliver of the blank it is glued to. Every other part of the
board's solid is a band strip, and the geometry of its own box names the end it covers; a strip this
build cannot place is counted, never guessed at. Reading the blank by the byte alone lost six boards
of the room sample and made a 7.4 board's strip into a panel (K12).


A board is a *unit* whose kind is 61, and its parametric solid is the type-14 container under it: its
children are the sub-meshes of one board — the blank, one part per banded edge, the front or back it
carries. The conversion makes a panel of it (`crates/import/src/k3/board.rs`):

- **The blank is the board.** The largest sub-mesh whose smallest side is at least a millimetre is
  the blank; a part thinner than that is a band and belongs to the board, not beside it. The part's
  own prefix also states what it is — its second byte is `1` for a blank, `3` or `4` for a band (the
  value differs between the samples) and something else for a hinge, a rail or any other part — so
  blank-versus-band is the file's word and the millimetre rule is only its fallback.
- **A band names its edge by its box, and carries its own size there (K21).** The file places each
  band as a part of the solid with its own local box; the strip is 0.4 mm thick on one of the blank's
  in-plane axes and lies against the blank's box on that axis, so which end it covers is geometry and
  not a length to match. The shelf of `214.k3` carries four such strips (both ends of both axes), an
  upright three (its bottom is bare), the top and bottom one, and the door and the back none. The
  strip's box is the band's own size: its thinnest side is the thickness and the next thinnest is the
  width across the edge — 0.4 × 16 mm on `214.k3`, 0.5 × 16 mm on `72.k3` and `3.k3`, 1 × 16 or
  1 × 22 mm on `81_1.k3`, 0.1 × 16.5 mm on `1-74.k3`. The element list's size columns are not that
  number (K29 showed they are shifted), so the strip's geometry is what a band wears. A catalogue
  record is used only when it carries exactly those two numbers, and otherwise the program's
  temporary banding record keeps the file's numbers (nomenclature §7).
- **A band's material is a parameter string.** The scene's parameter area — the bytes between the
  geometry pool and the tree, which declare no length — holds one `material#colour#mask#width` string
  per banding type (`7230#260#9#16` in `214.k3`, `9323#259#9#16` and `9323#259#8#16` in `1.k3`). The
  mask is `setpan6par`'s `arr[4]`: bit 0 says the band is inside the panel's declared size and bit 3
  that it covers the front edge. The strings are found by their own shape, exactly as a chunk name is,
  because that area has no framing of its own. The number is K3's, not ours: the workshop's settings
  carry the map that turns it into a catalogue band record (`Settings.files.k3_banding`); the map names
  the material only when its record carries the strip's exact thickness and width (K21). A band the
  file does not size at all falls back to the narrowest catalogue record wide enough for the panel's
  thickness, with a sentence naming the number, and a board whose class admits no edge banding keeps
  its edge bare with a sentence, as does a board no catalogue record is wide enough for.
- **The frame is the blank's.** A panel's zero corner is its outline's base corner (ADR 0083), so the
  placement is the blank's own matrix moved to that corner and turned by the axes its cap was read
  in; no world matrix enters the document and the panel is a rigid turn of the board the file drew.
- **The name is the element's.** The part's own entry in the attribute list follows its blank's and
  its bands' entries, so the import skips the blank and the bands and takes the part: `Полка`,
  `Стойка`, `Дно`, `Крышка`, `Задняя стенка`, `Фасад`. The list states sizes and no centres, so two
  parts of one size are told apart by their order alone.
- **The thickness picks the material.** A panel's thickness is its material's record and no command
  can set it otherwise, so the board is cut from the program's own plain board of exactly that
  thickness (`chipboard 16 mm`, `HDF 3 mm`, O36). A thickness no row carries takes the nearest row
  with a sentence naming the number the file asked for.

**An object whose class we do not carry is a primitive when its own surface is one.** A unit whose
`FurnType` or position code has no row in the table stays unclassified, and its body is measured
rather than guessed (`body::fitted`, K15): the surface welded above is a box when every triangle lies
in one of the box's six planes — its normal within a thousandth of the axis, its three corners
agreeing to a micrometre — and the six collect their own area; a ball when its three diameters are one
number, every corner stands on the sphere to three micrometres and every face of it points the same
way, none nearer the centre than 0.4 of the radius; a cone when every corner stands on one of two
circles of different radii, about the node's own `+Z`. The fitted shape is created by the command that
builds it — `object.cuboid.create` for three sides, `object.primitive.create` for a ball or a cone — so
a plinth or a spacer arrives with typed sides rather than a triangle soup, its placement moved to the
shape's own frame (a box's base corner, a ball's centre, a cone's base circle) so every world point
stays where the file drew it. Everything else stays the mesh it is: a box two degrees skewed, a box
with a face missing or a wall inside it, a ball with a bore through it or cut in half, an open shell
such as a hinge, and a cylinder, which no command of this build makes. `Plan::skipped::primitives`
counts the fit and `PlannedKind::Body` the rest, so the log says both (ADR 0270).

The file's own element list travels with the import: the product keeps it as the reserved text
property `k3.elements` (`model::K3_ELEMENTS`), one line per element — `name;length;width;thickness` in
whole millimetres, an empty field where the file states no size, in the file's order — so a scene can
always be traced back to the list that named its parts (K11, K29: a ragged size column states no size
at all).

What the panel cannot hold yet — the band strips as geometry, the blind bores, the milling profile,
the material and the UV — is counted rather than invented (`Plan::skipped`), and `plan/debt.md` names
each one. A board never becomes sixteen triangles of nothing: its bands are written through
`panel.edge_banding.set`, with their thickness outside the panel's own size because the panel is the
blank the file draws and the part's finished size is the blank plus its bands.

**A fixing unit becomes the joint and the drilling it states, not its symbol (K31).** A unit of kind
69, 70 or 71 is a fixing; the instances under it are drawing symbols (2 128 of `81_1.k3`'s 2 344
bodies are under 70 mm on every side), so no symbol becomes an object. Its drilling segment becomes a
drilling line with the `FixHole` bores of K30, and a joint whose host is the panel its axis crosses
is planned with the second panel's face when the line meets one; the remaining symbol strokes stay
drilling lines or guides. A prototype whose surface has no area (a few microns across) is counted in
`Skipped` and named in the log instead of becoming a valueless object. On `81_1.k3` 1 477 symbols
are left behind, 439 joints are planned, and 2 degenerate prototypes are counted; on `214.k3` 16
symbols are left behind and 8 joints are planned. The document's `connection.create` command writes
each joint in the import's one edit scope, so one undo takes the whole file back out.

**An operation the class refuses is dropped, counted and named — never the file.** A ring on both
caps is a hole through the board and `panel.machining.add` writes it as a cutout; a slot in an end,
a channel in a face and an end mitre are the board's own machining. Every one of them is asked
whether the command will take it before it is written, so a class that admits no cutout — a shelf,
a back panel, a bulkhead — leaves the board whole and the import finishes: the refusal is counted in
the bar's *not carried* number and named in the log, and no other board loses its operations (X154).
The class is the file's own and the reader never touches it; whether a shelf or a back panel should
admit a cutout is a question for the registry, not for the reader (`plan/questions.md`).

A hinge, a handle or a rail beside a board stays a body in the group the file put it in: the board's
own unit is not a container in the document, so whatever K3 nested under the board is created in the
container the board stands in, after it.

## Drilling as K3 authors it

K3 has no "hole" that stands alone. The maker draws a **segment** whose first point is the centre of
a hole, and sets the drilling parameters on that segment — the axis is the segment's direction. A
closed line with a `Depth` attribute is a cutout instead, where a depth of zero is a through cut.

The parameter string a fastener carries is

```text
FixHole = [h1],d1,[h2],d2,{x|y|z}
```

— a main hole of depth `h1` and diameter `d1`, a response hole of depth `h2` and diameter `d2` in the
neighbouring part, and the axis the pair lies on. A zero length means that hole is not wanted, which
is how a one-sided bore is written.

So the same sentence is written twice: the fastener's own record names the hole, and the segment
places it. Our document derives a hole from a drilling object that crosses a panel and keeps the
hardware that caused it (O10); a drilling object authored from a segment — one axis, two diameters
and two depths, one fastener record — is the shape this file needs and the editor does not have yet.

**The nine strings of `81_1.k3` (K30), measured 2026-12-15.** The `FixHole` chunk holds a dictionary
of the values the file uses: `0,0,13,35,0`, `0,0,20,2,715`, `12,2,0,0,713`, `12,35,0,0,0`,
`14,2,3,3,713`, `14,3,0,0,714`, `35,5,-16,7,447`, `38,5,0,0,809` and `6,8,10,12,0` (the last saved
as a type-2 record). The first four fields are the two bores `h1,d1,h2,d2`; the fifth is the fixing
record the value belongs to (or zero for a free hole). A zero depth or diameter is no bore; a
negative depth is the same bore with its direction reversed. `FixSide` holds the `side;length` pairs
(`0;168` … `1;7`) and `FixHz` the panel thickness (`16`), read with the same rules.

A line under a fixing, hinge, hanger or rail unit whose own length equals `|h1| + |h2|` becomes a
**drilling segment** (`PlannedKind::Drilling`): its start stands `|h2|` along the line from its first
point, the response bore behind the start is `(|h2|, d2)`, the main bore ahead is `(|h1|, d1)`, and
the line's own points are the world axis. A unit whose lines match no span falls back to the value
naming its record (the 7.6 cabinet's short line); every other line stays a guide. On `81_1.k3` 513 of
the 3 107 lines become drillings and the remaining 2 594 lines stay guides; on `214.k3` 14 of its 32
lines become drillings. What no value proves stays a guide and is named, never guessed.

## A face becomes triangles

The topology walk gives each face as contours — the first is the outer one and the rest are holes.
Ear clipping takes one simple ring, so every hole is first bridged into the outer ring through a
zero-width cut, and the two coincident bridge edges become the cut. Two rules are tried in order
(ADR 0289). The **nearest** one splices the ring through the hole's rightmost-upper vertex to the
nearest ring vertex it can see, checking the channel against the ring and every hole still to come;
it cuts every 7.x, 8.0 wardrobe, room and cabinet face. When it cannot — a grid of holes sees only
its neighbours — the **leftmost** one takes the holes left to right, each from its leftmost vertex
to the nearest ring vertex on its left, without looking at the holes still to come: nothing left of
such a channel can still be un-cut, which is what makes the kitchen's eight-hole back bridge. A diagonal that would pass
through another vertex of the same face is then split at that vertex, so the body carries no
T-junction and no corner of the file is left out of every triangle. That last repair is why the
reader's triangle counts are a few above the kit's Blender importer, which allows such a diagonal:
the cube matches it exactly at 112, the hinge and the cabinet read 2548 and 6794 where it reports
2534 and 6760.

## What the fixtures hold

The numbers below are the reader's expectations; a change in the reader that moves one of them is a
defect, not a new baseline. `72.k3` (7.4.2295) is measured but not a fixture — 6.9 MB is too much to
carry in the tree — so its numbers live in §Versions and the rules it proved are tested on the
fixtures and on sections built by hand.

The owner's originals that are too large to be fixtures — `72.k3`, `72_2.k3`, `3.k3` (his re-save in
7.6.1289) and `81_1.k3` (a kitchen in 8.0) — are copied into `local/k3/` at the root of the checkout,
which git ignores: that is the path a session opens to measure them, and it never has to look for the
folder they came from.

`80_7.k3` (1 883 576 B) is the 8.0 fixture: a wardrobe written by 8.0.1093.25324, in UTF-16LE. It
proves the chunk layer against two-byte text — 70 named chunks and 661 element names whose first
entries are `Полотно панели`, `Цоколь`, `Стенка накладная` — and the pool behind it: 90 blocks, 451
mesh records, one root, 35 boards and 630 parts, of which two 1 x 1 x 2 047 strips, each drawn six
times over, are boxes and the other 618 are the meshes they are (K15, K26).

| | `215.k3` | `Накладная.k3` | `214.k3` | `1.k3` | `1-74.k3` |
|---|---:|---:|---:|---:|---:|
| What it is | a cube with a through hole | a hinge | a kitchen cabinet | a room and seven products in it | a 7.4 project: a carcass, an upright, a shelf, two confirmats |
| Bytes | 69 491 | 171 288 | 546 343 | 788 762 | 230 674 |
| Mesh records | 2 | 120 | 340 | 721 | 79 |
| Faces, contours | 30, 32 | 727, 743 | 2745, 2765 | 1716, 1736 | 1048, 1049 |
| Prototype blocks | 1 | 7 | 31 | 192 | 6 |
| Instances | 1 | 8 | 55 | 248 | 8 |
| World box, mm | 0…100 on each axis | −18.1…18.9, −56.6…12.5, −30.25…30.25 | 230…530, 450…799, 1438…2158 | −100…8973.7, −100…1700, −60…2701 | 0…1200, 36…636, 0…2200 |
| Root nodes | 1 | 2 | 1 | 8 (one room, seven products) | 1 |
| Lines | 0 | 3 | 32 | 146 | 16 |
| Groups | 0 | 2 | 63 | 204 | 9 |
| Panel containers | 0 | 0 | 7 | 86 | 2 |
| Opaque nodes | 0 | 0 | 0 | 50 | 7 |

The cube's body is 112 triangles, closed (every edge in two triangles, no orientation conflict),
genus 1, and its volume is 875 766.858 mm³ — the polygon of twenty-four segments, not a cylinder. The
hinge's and the cabinet's products are open in places the source is open; nothing is capped.

## What is not decoded

Sections 0, 1, 4, 5 and 7; the tail's two arrays and the 8.0 tail's own arrays; the `edge_flag`, `edge_extra` and `face.flags`
values; the prefix of a group or a panel container; materials and UV; the products' machining; the
chunk payload grammar beyond its record list; a matrix with scale or shear; and every object class
the samples do not contain. None of these is guessed: a reader that meets one reports it with its
byte offset and imports what it proved.
