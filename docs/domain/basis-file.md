# The Basis-Mebelshchik files: container, documents and the objects they carry

What the program's own documents hold, measured on the owner's collection, and what a reader may
rely on. This file is the source of truth for the importer tasks; the Russian account with the
evidence, the scripts and the open questions is in `docs/research/basis/`, and the grammar of the
first fragment measured under task H2 — the field tree, the triangle blobs — is folded in here. The
samples are not checked in: they are paid library items of the owner's collection and sit in the
gitignored `local/basis/` (`fr3d/`, `f3d/`, `b3d/`, `sets/`, with `INDEX.txt` and `SETS.txt` naming
each file's bytes and digest).

The program is not a dependency, not a format we write, and nothing here is copied from its sources
or its documentation: the numbers are observations of its output, in our words, and a value whose
meaning is not proven is marked as unknown rather than guessed. The one statement that is not a
measurement is the list of document types in the table below, which the owner relayed from the
program's own reference on 2026-12-12.

## Why it matters

A workshop that builds in Basis-Mebelshchik owns three kinds of file an import has to read — a
product model, a hardware document and a hardware fragment — and every one of them is richer than a
triangle soup: a scene holds panels with their outlines, thicknesses, materials and edge banding; a
hardware document is a constructive tree of profiles, revolutions and boolean steps; and a fitting
carries the mounting information — where it is screwed, which holes it drills, which contour it is
cut by. That mounting information is what turns a mesh into a fitting a shop can place, bore and
price (`docs/decisions/0149-a-catalogue-part-is-a-document.md`), and it is the layer the importer
must keep.

## The document types

| Document | What it holds | Extension |
|---|---|---|
| Model | the three-dimensional image of a product | `.b3d` |
| Hardware | three-dimensional images of face fittings and fasteners; a model usually carries the holes that allow the fitting to be installed automatically | `.f3d` |
| Drawing | the flat image of a product with its title block, frame and decoration; a sheet may keep tables of operations and bills of materials | `.ldw` |
| Fragment | three-dimensional objects with a base point on the object or the group | `.fr3d` |
| Fragment 2D | flat graphical objects with a base point | `.frw` |
| Document library | a structured group of one module's documents | `.bln` |
| Project | the composition of the set of products an order holds, and the paths to the files that carry those products' documents | the list gives none |

The owner's decision of 2026-12-12 settles the scope: the import reads the **model**, the
**hardware** and the **fragment**, and the decision of 2026-12-13 makes the content the rule rather
than the stated type: every element a document holds that this build can reproduce is imported, and
a document whose `FileType` is missing or unnamed is imported like the rest — the field is what the
file claims, never a gate. A drawing and a 2D fragment are not part of an import — a
workshop's drawings are ours to produce, and a `.frw` is a drawing object — and a document library
is not needed: a set arrives as the documents themselves, and the grouping a workshop wants is our
catalogue package (`docs/decisions/0148`). Whether a **project** file is imported at all is still
open: it carries no geometry, only the composition of an order and the paths to its products.

## One container, four kinds of payload

Every one of the 6 813 models the owner's four library sets hold — 4 037 `.fr3d`, 2 774 `.f3d` and
2 `.b3d` — begins with the same eight bytes: `BZ85` followed by the block marker `01 00 00 ff`.

```
"BZ85"                        4 bytes
repeat:
  u32 0x0100_00FF             block marker (little-endian bytes 01 00 00 ff)
  u8                          compression: 0 = raw, 1 = zlib
  body                        raw body, or a zlib stream to the end of the file
```

A block body:

```
u32 name_count
name_count × (u32 byte_len + UTF-8 bytes)
fields until the end of the body
```

Names are sorted by length and then alphabetically; the first entry is usually the empty string.
The index of a name in the dictionary is the `field id` the tree uses, so a reader walks the names
and never the field numbers: the header dictionary holds 14 to 39 names across the samples and the
document dictionary 46 to 291, and the same field has a different index in every file.

Every field:

```
u32 field_id
u32 count          // child count for type 0; 0 for every other type
u8  type
payload            // by type
```

| type | payload | meaning |
|---|---|---|
| `0x00` | `count` child fields | nested object/array; `count = 0` is empty |
| `0x01` | — | `false` |
| `0x02` | — | `true` |
| `0x03` | 1 byte | unsigned 8-bit integer |
| `0x04` | 4 bytes | signed 32-bit integer |
| `0x05` | 8 bytes | f64 |
| `0x06` | `u32 chars` + UTF-16LE | string |
| `0x07` | `u32 bytes` + data | blob |
| `0x08` | — | empty string / null |
| `0x09` | 8 bytes | signed 64-bit integer: .NET `DateTime` ticks, measured |

The two 64-bit types are only partly measured: type `0x09` holds 234 values across the samples and
every one is a date in ticks (`DateTimeLastSaved` 467 658 576 934 261 1857, a 2017 date, and one
field of the same width named `DateTime`), while type `0x0a` never appears. A third-party reader of
the same files reads `9` as an f64 and `10` as an i64 instead; our corpus settles `9` and says
nothing about `10`, so a file that states `0x0a` is refused with its type byte named.

Measured across all 57 samples the tree ends exactly where the block ends, and a raw block ends at
the next marker. Fourteen of the 57 — ten fragments and four scenes — leave exactly 64 unframed
bytes after the zlib stream (one of the two scenes in the downloaded sets does the same); a reader
must report such a tail and keep it as bytes rather than drop it silently. The bytes are opaque, and
a third-party reader of the same files treats them as a fixed 64-byte trailer of every compressed
block: it inflates the stream with the last 64 bytes trimmed and keeps the count. Because an
uncompressed body states no length of its own, its tree can only end where the next block's marker stands, and
the marker is a boundary at the start of a field and never inside a payload: a blob whose bytes are
`01 00 00 ff` is payload. The parametric descriptor `.config` is the same block without the `BZ85`
magic: it starts at the block marker, uncompressed.

A whole number is written in the narrowest of the two integer types that holds it, so the same field
is `0x03` in one document and `0x04` in the next (`FileType` 2, `Version` 14, `ID` 5, but `Type`
4002), and a reader that asks for a number takes either width. A field names itself by its
dictionary entry. A field whose id reads as **−1** (`0xFFFFFFFF`, the count as a signed number) is
an **array element**, not a field whose name is missing: measured 3 003 of them, under `Operations`
and `Opers` (the undo history) and under `Elements`, `Objects`, `Materials`, `ClipPlanes` and
`IgnoredErrors`, which a reader of the document itself does meet. A field whose id points *outside*
a dictionary that is present is a third case: the undo history carries 421 of those in one scene,
which is a second reason a reader skips `Undo` rather than walking it.

## The header and what it names

`Header` holds `Version`, `Thumbnail` (a PNG blob) and `Article`:

- `Name` — the document's own name, sometimes with a `\r`-separated second part (a shop's label);
- `ID`, `Code` — the article code when the document was sold as a catalogue item (274 of the 274
  sampled hardware documents that state a `Code` matched a record of the XML base);
- `FurnType` — the fitting's kind in the shop's words (not proven beyond "a label");
- `Furniture` — a boolean (unproven);
- `FileType` — **the document type**: `1` model, `2` hardware, `3` fragment, measured across all
  three families. The extension is a file manager's hint; a reader takes this field. It is not the
  whole story: across the 6 883 models of the owner's four sets, 22 state `4` — every one of them a
  `.fr3d` — and three hardware documents of an older build (header `Version` 8) state no `FileType`
  at all, so a reader keeps the number it is given and names only the kinds it knows;
- `DatumMode` (`1`, `2` or `6` in the samples), `LDistance` (`0` or `90`) with `.Min`/`.Max` — a
  datum and a distance, which is what a base point would be called, but no value proves what they
  measure; the field is kept, never interpreted;
- `ExtraInfo.Drawings.Materials` — the scene's material table: one `Name` per record, nothing else;
- `RotationList` — a list (empty in every sample);
- `Animation` — a `Shift` number in a few fragments (unproven).

Two version families appear in the header: `Version` 8 to 15 in the libraries and 11 to 14 in the
scenes, with no rule keyed to them: the reader frames what it is handed, the way task K26 forced for
`.k3` files. Three hardware documents state `Version` twice, and some state an `Article` without a
`Code` or a `FileType`; a reader that reads one value of a name takes the first.

## The document and the component list

`Document` carries `VersionMajor`/`VersionMinor` (10.12 for nearly all fragments and hardware
documents, 23.15 for the newest ones, 25.11 and 10.13 for scenes), `Estimate`, `FurnList`, `Model`,
`ModelParams`, `Camera`, and optionally `HardwareKey`, `AppVersion`, `DateTimeLastSaved` and `Undo`.

`Undo` is the program's whole undo history, ops and their data included, and it is **not** part of
the document an import reads: it repeats old versions of objects and carries blobs under the same
names (`TriData`, `Contour`) that do not follow the live grammar. A reader skips it and says so.

`FurnList` is the component library. Each child is named after its `FastID` and carries:

- `Name` as the fitting's display name, `\r`, its article — the same pair the catalogue record wants;
- `FastID` (the id an instance names), `DatumMode`, `ParamType`, `ParamOffset`, `Color`,
  `Symmetrize`/`Symmetrized`;
- `MinX…MaxZ` — the component's declared bounds in millimetres, which the mesh must reproduce;
- `Holes` — the mounting information (below);
- `TriData` — the triangle meshes (below), and `Edges` — an edge table whose grammar is not proven;
- `RotTriIndex`, `RotHoleIndex`, `RotEdgeIndex` — counts that match the blob contents (a cross-check
  a reader can use).

A component is not placed by itself: an instance object (`Type` 3001) names it by `FastID` and
carries the placement, so the world geometry of a component is the composition of the document
tree's placements with the instance's.

## The triangle blob

`TriData` is a **multi-material mesh**, not one triangle list:

```
u32 part_count
part × {
  u32 name_chars + UTF-16LE   // the part's material, 'name\rcode' or a name alone
  16 × f64                    // a 4×4 matrix
  u8  flag                    // 0 or 1 in the samples
  u32 triangle_count
  triangle_count × 112 bytes
}
```

One triangle is 112 bytes: 27 × f32 and one `u32`.

| bytes | what |
|---|---|
| 9 × f32 | three vertex positions |
| 9 × f32 | three vertex normals |
| 3 × f32 | the face normal |
| 6 × f32 | three UV pairs |
| `u32` | the flags of the triangle's three edges |

The last four bytes were read as a float until a third-party reader of the same files named them;
measured here on 231 087 triangles of 87 blobs, the value is 0 … 7 and never a plausible float, which
is what an edge mask looks like and not a number. Our reader consumes the four bytes and keeps no
marks from them: the `Edges` blob states the same information in a fuller form that is still unread.
H2 measured one part and read the leading `u32` as a version; on the whole corpus it is the part
count (1 to 99), and every blob frames exactly. The same blob name inside `Undo` does not follow this
grammar.

The parts carry their own material, which is what lets a hinge be steel and plastic in one asset:
3 509 of the 3 644 parts measured over 1 545 documents state a bare name and 135 the `name\rcode`
pair.

The 4×4 matrix is **not** to be baked into the positions without a rule. In the live tree every part
measured — 5 260 parts over 1 545 documents — states the identity, so the matrix is not a placement
a reader has to apply; I1 counted 705 of 933 parts with another matrix, which this measurement does
not reproduce outside the `Undo` history the reader strips, and the one sample that made the
question (`S-6012-A Пантограф`, part `Антрацит`, 1 668 triangles, a 0.001 scale over vertices that
already read as millimetres) is a reason to keep the number as information and not to apply it.

A component's declared `MinX…MaxZ` is the check the blobs are held to: H2 verified the four meshes
of one fragment against it, and the corpus holds 280 593 triangles in 52 distinct material names.

## The document tree

`Model` is a tree of `Obj` nodes. An object carries:

- `Type` — what it is (the table below); `ID` — a document-wide integer; `Name`, `Color`, `Vis`,
  `BazisFlags` — presentation flags whose meaning is unproven, save that a third-party reader calls
  `BazisFlags & 1` on a `1005`/`4003` an assembly unit;
- `Trans` — the local placement: `X`, `Y`, `Z` in millimetres and a unit quaternion
  `(Rx, Ry, Rz, Rw)`. The world placement is `parent ∘ local`, the root is the identity;
- **the frame is `+Y` up with `+Z` towards the program's viewer.** The reference names no axis, so
  this is measured: in the owner's cabinet the shelves' thickness lies along `Y`, the piece is
  2 310 mm tall along `Y`, its depth runs along `Z`, and its back sheet stands at the low `Z` with the
  fronts at the high one. The document is `+Z` up with its front at `+Y`, so the import turns a root
  once — `(x, y, z) → (-x, z, y)` — and leaves a child in its parent's axes (ADR 0283);
- `Params` — notes and, for some kinds, `Elastic.Planes.Plane { Pos, Weight }` and `CutSections`;
- `Objs` — children of a container, a block or a boolean step.

An object is a container when it carries `Objs` and no geometry of its own; a panel, a profile, a
mesh or an instance is a leaf. A container's children compose with its own `Trans`.

## The object kinds

Measured by which fields each kind carries, across the 57 samples. The kind's meaning is proven when
its geometry and its name agree; an entry that says "unproven" is a kind a reader may count and keep
but must not interpret.

| `Type` | What the samples prove it is | Count |
|---|---|---:|
| `1001` | a dimension/bounding frame: `Width`, `Height`, `Depth`, `GridSize`, `LDistance`, no geometry | 191 |
| `1002` | a layer: named by a third-party reader of the same files, never met in the 57 samples | 0 |
| `1003` | an object: named by the same reader, never met in the samples | 0 |
| `1004` | a boolean: `Objs` with exactly two operands in every sample, `CSGType` absent = difference, `1` = union, `2` = intersection (named by a third-party reader, in 2 records of a document that is not in this collection) | 46 |
| `1005` | a block: a placed group with `Objs` and `JointLength`; this is how a parametric fitting stands in a product | 411 |
| `2001` | a sweep: a `Contour` section carried along a `Trajectory` (both rings in the samples; the section's own coordinates are its own, so the station frame is not stated — see below) | 8 |
| `2002` | a revolution: a `Contour` profile spun about the local Y — measured: in all 5 the profile lies on one side of that axis and touches it, and no axis field is stored | 5 |
| `2004` | an extrusion: a `Contour` swept along local Z by `Thickness` (−73.04 … +48.5 mm in the 32 measured, negative in 18), the sign naming the side of the plane; 1 or 2 rings, so a profile may leave a hole; `Mat` | 134 |
| `3000` | a drill body: a cylinder with `X`/`Y`/`Z`, `DirX/Y/Z`, `Radius`, `Depth`, `DrillMode`, `Mat` — the marker of a drilling, **never imported as a body**; measured 25, every one a root, its own point `(0, 0, 0)` and its axis `(0, 0, 1)`, with the placement in its `Trans` | 25 |
| `3001` | an instance of a `FurnList` component, placed by `Trans` and naming it by `FastID` | 1 407 |
| `4001`, `4004`, `10001` | containers: `Objs`, no geometry of their own | 80 |
| `4002` | a panel: `Contour`, `Thick`, `Mat`, `TexDir`, `TexAngle`, `Butts`, `Cuts` | 252 |
| `4003` | a block: named by a third-party reader (as `4005` is a semi-finished part), never met in the samples | 0 |
| `4005` | a semi-finished part: a container like `1005` — measured on the four downloaded sets, 552 roots, every one carrying `Objs` whose children are instances (644), extrusions (517), blocks (421) and containers (9), which is how a lifting mechanism ships as one library item | 0 in the 57 samples; 552 in the sets |
| `4006` | a cutout: `GrooveParams` with a `Contour` and a `Trajectory`, `Mat` | 0 in the library samples; seen in H2's fragment |
| `6000` | a marker with a placement and nothing else; unproven | 13 |
| `8001` | a line: `Pos1`, `Pos2` | 18 |
| `8002` | a circle: `Radius` | 2 |
| `8100` | a contour set: `Contour` (an assembly mark, not a solid) | 26 |
| `9000` | an annotation: `Length`, `Value`, `Size`, `TextOffset` | 43 |
| `10000` | a mesh body: `TriData`, `Edges`, `Mat` | 42 |

A container's `Objs` is an array field whose name is `Obj`; that is why the array itself has no
`Type` and a census of `Obj` nodes must look at the children, not the array.

## Contours and trajectories

`Contour` and `Trajectory` are 2-D records in the object's local XY plane:

```
u32 count
count × (u8 type + payload)
[count × u32]        // optional tail, 0 or 0xFFFFFFFF in the samples
```

| type | payload | meaning |
|---|---|---|
| `0x10` | 4 × f64 | a line: start x, y, end x, y |
| `0x11` | 3 × f64 | a circle: centre x, y, radius |
| `0x12` | 6 × f64 + u8 | an arc: centre x, y, start x, y, end x, y, and the direction it travels — `1` counter-clockwise, `0` clockwise, measured on 306 arcs |
| `0x14` | 3 × f64 | a circle, as `0x11`; nothing in the samples proves how the two differ |

All 785 blobs of the corpus frame exactly with this table (3 973 lines, 382 arcs, 212 circles) and
the optional tail is always `count × 4` bytes (0 or `0xFFFFFFFF` in every sample), so it is a
per-segment table and not geometry. The records are **not** stored in walk order: a chain may begin
in the middle, a record may state its own edge the other way round, and a circle stands alone, so a
reader groups records into rings by matching either of a record's ends to the chain's own, turning the
record round where the file stored it backwards (measured on the extrusion profiles of I5, where a
reader matching only a start to a start called every closed profile open). A chain that closes is a ring (a panel's outline, a hole in it, a cutout); one that does
not is an open profile. Measured over 657 documents, a panel's ring holds 1, 4, 5, 6, 7, 8, 9 or 12
records — a round hole is a one-record ring — and 51 of 252 panels store their records out of travel
order, which is why the banding index below is read against the stored list.
The program's own precision is four decimal places of a millimetre; a file in practice carries
values far finer than that because bounds and mesh vertices are derived. Our `units::Length` is a
whole micrometre, so a length the reader turns into a document value is rounded to the nearest
micrometre (half away from zero), and the rounding is the reader's stated rule rather than a silent
truncation. Mesh vertices stay floats in a mesh payload and are not rounded.

## Panels, banding and machining

A `4002` panel is the kind our own panel maps onto. Its `Contour` lies in the panel's local XY plane
and the solid occupies `0 ≤ z ≤ Thick`: measured on four scenes, that reading makes 803, 90, 79 and
67 panel faces coincide exactly where the halves or the negative reading makes fewer (717, 76, 63,
53 and so on), and on `шкаф.b3d` it puts the side panels' outer faces at x = 0 and x = 564.

- `Mat` is `'name\rcode'`, the pair the catalogue record wants; the scene's header materials table
  names the records but carries no thickness, colour or article of its own.
- the ring is the board's *shape*, and the shape of most boards in the corpus is the plain rectangle:
  174 of the 210 panels of the owner's twelve scenes. A rectangle — with a corner radius or chamfer,
  or a bowed end, which the same ring states — maps onto our own parametric panel, whose outline is
  the nominal rectangle plus those numbers; a ring our features cannot draw (a notch, a lobe, a
  stepped end, a board turned inside its own frame) stays a contour panel (`plan/notes/I6.md`).
- `Thick` is the board's thickness in millimetres, 16 mm in 447 of 812 measured panels and **zero
  in 62** — a board the file states with no sheet; `TexDir` (1 or 2) and `TexAngle` (radians —
  `1.570796` is π/2 in the samples) orient the decor.
- `Bent`/`BentContour`/`BentDirection`/`InterlayerThickness` mark a bent board (18 in one hardware
  document). `BentContour` is the side profile in the board's own plane: one circular arc maps onto
  our chord-arc `BentForm::Arc` (chord, sagitta, width from the flat outline; the arc's direction
  and `BentDirection` fix the bulge side) and a line-arc-line chain maps onto `BentForm::Wall`.
  A `BentDirection` of `1` means the bulge is convex (`+Z`). The flat `Contour` is the developed
  outline and stays the panel's own. A profile with several bends or a sweep of a semicircle or
  more is a shape the bend record cannot express, so it is counted and refused by the object's
  name rather than flattened (`plan/notes/I9.md`; D9, ADR 0390).
- `FrontFace` and `Kind` appear on a few panels; their meaning is unproven.

`Butts > Butt*` is the edge banding, one record per banded **segment** of the outline:

```
Mat          'name\rcode'
Thick         0.4 or 0.8 in the samples
Width         the band's width; 19 in the samples that state it, 0 in the ones that do not
Elem          the segment's index in the contour, 0 … count−1
Sign          the shop's label ('Белый 0,4/19')
Overhung, Allowance, Clip   the band's overhang, allowance and a boolean
```

Measured on all 713 bands: `Elem` is unique within one panel and always inside the contour's
segment count, which is what makes it a topology reference rather than a coordinate. It counts the
panel's **stored** records and not the ring's travel order: the two agree in 222 of 252 measured
panels and differ in 51, 30 of which carry bands, so a reader maps the index through the ring. A
panel with no `Butts` is unbanded.

`Cuts > Cut*` is the panel's machining list:

```
Name, Sign, Elem (−1 in all 580 records of the corpus), Thickness (0 in 574)
Contour, Trajectory          the cut's profile and the run it is carried along
Front                        a boolean (unproven)
Params { typ, name, sign, depth, width, offset, offset2, angle, radius }   optional, 182 records
```

A cut is a **profile carried along a run**, and that is what its two blobs state. Measured over 580
records (the owner's 57 samples and the downloaded sets alike, `plan/notes/I6.md`):

- `Contour` is a closed profile in the plane perpendicular to the run, or an open one;
- `Trajectory` is the run itself — a line, an arc or a whole circle — drawn in the panel's own frame;
- the profile's two axes are `x`, the signed distance across the run **positive to the left of the
  travel direction**, and `y`, the position across the board's thickness from face B (`0`) to face A
  (`Thick`). The frame is right-handed, `(left normal, +Z, run)`, which is what fixes `y` to the
  panel's own thickness axis and makes a run stored the other way round a profile mirrored in `x`.

So one record can be any of the operations a workshop names separately, and only the geometry tells
them apart: a profile that opens at the run line and spans part of the thickness is a slot cut into
an end (the classic 4 × 8 back-sheet kerf reads 10 mm in from the edge, 4 wide, 8 deep from a
face); one closed to the run line and open at one face is a channel cut into that face; a triangular
profile whose full thickness stands on the run line is a mitre of the end. `Params.typ` names a
few of them — `2` a groove, `5` a countersink (`Зенковка`, 165 records, a cone about a hole), `7` a
rounding — and 398 records carry no bag at all, so the bag is a shop's label and not the operation.

A `4006` is a **cutting tool object in the model tree**, not machining of a board: measured, its
parent is a `1005` block whose material is «Вырез», its `GrooveParams { Contour, Trajectory }` is the
tool's profile and path, and none of the 52 measured ones stands under a `4002` panel. Its `Mat`
names the cut's material.

`Plastics > Plastic*` is a panel's **surface layers**, each `Mat` with a `Thick`, a `Side` and its own
texture direction and angle: a finish laid on the board rather than a board. Our 57 samples never
state one, so the grammar is a third-party reader's reading and not a measurement, and the import
ignores the table; a version that states it would need the panel's thickness to stop being the whole
of its material.

## The mounting information

Three things state how a fitting is fixed, and the owner's decision of 2026-12-12 settles what an
import does with each:

1. **`Holes > Hole*` on a component** — a drilling line:
   `X`, `Y`, `Z` (the point), `DirX/Y/Z` (the axis, a unit vector), `Radius`, `Depth`, and
   `DrillMode` (`1` or `2`). The values are in the component's frame; the instance's placement puts
   them in the world. `DrillMode` is not proven: mode 1 includes 16 and 18 mm depths (board
   thicknesses) and mode 2 includes 1 mm, so it is neither "through" nor "blind" as a reader would
   guess.
2. **A `Hole` may also carry a `Contour`** — a pattern on the plane through the hole's point, normal
   to its axis: each circle is a drilled point, and a closed chain of lines and arcs is a slot. Eight
   holes in the samples carry one (the biggest: 24 circles and 4 slots in 40 records, all with the
   hole's own `Radius 3.25` and `Depth 2.5`). **The file names no basis for that plane.** Measured
   on the two patterns that carry circles: the component is a 500 mm drawer slide whose box is
   x −504…−4, y −37…9, the hole's point is (−10, −12, 0) along `+Z`, and the circles run x 0…−283,
   y 12 or 0. Read in the component's own XY they stand 24 mm off the hole's line; read with `y`
   flipped they land on it. The corpus neither contradicts the flip nor proves it, so the points are
   not drilled.
3. **A `3000` object** — a drill cylinder in the model. It repeats the same numbers (`X`/`Y`/`Z`,
   `DirX/Y/Z`, `Radius`, `Depth`, `DrillMode`) through its `Trans`, and a boolean tree may subtract
   it from the body (`1004` with the cylinder as the tool — a shape the 57 samples do not hold: all
   25 of their `3000` stand as roots, so the rule is written for a file we have not measured).

**The owner's ruling, 2026-12-12: a drilling is imported as a drilling line; a cylinder that denotes
a drilling is never imported as a body.** So a `Hole` becomes one drilling segment (a point, an
axis, a diameter and a depth), a `3000` object contributes the same line and no geometry, and a
boolean step whose tool is such a cylinder contributes nothing but its operands. The mounting
pattern's circles are **not** drilled: the file states no basis for their plane, so they are counted
and named and only the hole's own line lands (§4.9). Its closed chains are contours on the part, and
whether they are cut is a panel-machining decision, not a drilling one.

The two records can state the same hole (a `.f3d` fitting carries both), and they can state
different ones: in `Полкодержатель, арт 141.f3d` the component's holes run along −Y while the model's
drill bodies run along −Z. A reader dedupes only on equal point, axis, radius and depth, and
otherwise keeps both. Measured over the corpus: 1 832 holes in 32 files, of which 472 belong to a
component no instance places and therefore have no frame in the world; radii 0.5 … 17.5 mm, depths
1 … 80 mm, every axis a unit vector, no depth of zero. A third-party reader of the same files
attaches a hole to every panel whose box its segment `point + axis × depth` crosses, with a 0.05 mm
tolerance —the same derivation the document performs, over all panels rather than the first along
the ray.

## The constructive tree of a hardware document

A `.f3d` states its fitting as a binary tree: a `1004` holds exactly two operands — a third-party
reader names the kinds and the 57 samples agree, 25 steps in 7 files — and the tree is left-nested,
`((A op B) op C)`, with a leaf as the right operand of every step. The step's own `Trans` carries the
frame its operands stand in, and its name agrees with its operation («Вычитание телN» is a difference,
«Объединение телN» a union). The left spine's first leaf is a `2004` extrusion in 19 of the 25 steps
and a `2002` revolution in the other 6; a right operand is a `2004` in 22 steps and a `2002` in 3.

Two shapes a reader meets and cannot hold as one profile:

- **a profile of several pieces.** One extrusion in the collection states three disjoint rings
  (`Двойной_держатель_для_навески_SCARPI_4.f3d`, `#131`), which is a body of three solids and not one
  ring with holes;
- **a revolution under a step.** The five revolutions are profiles of a turned part, and the document
  this reader feeds has an extrusion and boolean steps as its features and no revolution at all.

## Materials, the catalogue and the library set

A material is a string in the object (`'ДСП 18\rДСП 18'`, `'Кромка ПВХ, 19/0,4 мм…\r1745'`), and
the `\r` separates what a person reads from the code the base sells. The scene's header lists the
material names, and the XML nomenclature base (`Database > Materials > Material*` with `Article`,
`Name`, `Group_Name` as a slash-separated catalogue path, `Unit_Measure`, `Price`, `Thickness`,
`Color`, `Texture`, `NoAvailable` and more) is the record behind the code. The article inside the
document — `Header.Article.Code`, a component's `Name` after `\r`, a `Mat` after `\r` — is the only
join: the file name carries `(article) name` in 98 of 6 811 files.

A downloaded set is a folder tree of models under the program's `Фрагменты` section, the XML base,
and — in one of the owner's four sets — a `.config` descriptor of parametric fittings:
`Fasteners > Group* > {Class, Name, Fastener*}`, one `Fastener` naming `D H Y A1 A2 D1 D2 D3 H1 H2
H3 X1 X2 X3 Y1`, its `Name`, its `Elements` (the parts, `name\rcode`, separated by `0x0b`), its
`Path` and `Class`. The numbers are mounting spacings — a hinge cup's 35 mm diameter, its 13.5 mm
depth, the 48 mm hole spacing, the 32 mm system — not geometry.

## What a reader may rely on, and what is not known

Proven on the owner's 57 samples: the container, the name dictionary and the typed tree; the header,
the document skeleton, the component list and the triangle blob; the object kinds and their fields;
the contour algebra and its rings; the panel, its thickness, its banding and its machining; the
mounting as drilling lines and patterns; the boolean tree; the material strings and their article;
the library set and the XML base.

Not known: the station frame a `2001` sweep places its section in; what `FileType` 4 is (22 `.fr3d` files state it) and why three hardware documents state
none at all; the meaning of `Type` 6000, `FrontFace`, `Kind`, `BazisFlags`, `DrillMode`, `DatumMode`,
`LDistance`, `ParamType`/`ParamOffset`, `HardwareKey`, `BuildAccuracy`, `ArtPos`, `Des`,
`Estimate`, `RotationList`; where a fragment's base point is stored (no field proves one); whether
`LDistance` is that point; what a `TriData` matrix that is not the identity means (none in the live
tree measured); the basis of a drilling pattern's plane; the extension of a project file; whether a
bent panel can be a flat panel; and whether `.f3d` bodies are the CSG tree or the `FurnList` meshes
when both are present (in `Полкодержатель` they are the same shape stated twice, and the models'
CSG leaves are profiles while the component carries a baked mesh). The `Edges` blob is framed by a
third-party reader as a `u32` record count followed by records of five kinds, which is a lead and not
a measurement: nothing in our tree reads it, and its points are the snap targets that reader draws.

A reader refuses a type it does not frame, keeps a value it cannot interpret as bytes, and never
fills a gap with a guess.
