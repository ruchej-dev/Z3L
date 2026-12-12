# The Basis-Mebelshchik furniture file

What a `.fr3d` file holds, as measured on one sample — and what this build does **not** know yet. The
grammar below was measured on one file from the owner's collection,
`(K016.001_.101) Навесы + рейка (612-05 2M).fr3d` (51 728 bytes), with the standalone reader in
`docs/research/fr3d/fr3d_export.py`. That folder holds the evidence and the Russian account; this
file is the source of truth for a future reader. The `.fr3d` itself is not checked in: it is a
commercial library item, not a project fixture.

The program is not a dependency, not a format we write, and nothing here is copied from its
sources: the numbers are observations of its output, and the parts whose meaning is not proven are
marked as unknown rather than guessed.

A fragment is one of seven document types the program saves, and the others decide what an import
has to read before it reaches geometry: `../basis-file.md` lists them and names what is still
unknown about each. This file folds into that one when task I1 re-measures the rest.

## Why it matters

A workshop that built its furniture in Basis-Mebelshchik owns `.fr3d` files: hinges, runners and
accessories as small three-dimensional assemblies with a name, an article, a material, holes and
placements. Neither the program nor its library is available to re-export one, so a reader is the
only way a Z3L session starts from the shop's own hardware. The triangle meshes and their placements
are proven enough to import; the parametric layer around them is not.

## Container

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
The index of a name in the dictionary is the `field id` used by the tree. A reader must use the
names, not the sample's indices: a different file may carry a different dictionary.

The sample has two blocks: block 0 is raw and holds a `Header` (24 names including the empty
one); block 1 is zlib and holds a `Document` (94 names).

## Field tree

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
| `0x09` | 8 bytes | signed 64-bit integer (looks like .NET DateTime ticks) |

The sample's `Header` tree ends exactly at the second block marker, and the `Document` tree ends
exactly at the end of the decompressed body. The reader checks both.

## The document

The sample's `Document` has ten fields, and a reader meets these names:

- `VersionMajor = 23`, `VersionMinor = 15`;
- `FurnList` — the component library. Each child is named after its `FastID` (for example
  `F412541729`) and carries `Name`, `FastID`, `MinX…MaxZ`, and either a `TriData` mesh, a `Holes`
  pattern, or both;
- `Model` — the assembly, a tree of `Obj` nodes under `Objs`;
- `ModelParams`, `Camera`, `HardwareKey`, `AppVersion`, `DateTimeLastSaved`.

An `Obj` carries `Type`, `Name`, `ID`, `Color`, `BazisFlags`, `Trans`, `Params`, and depending on
its kind `FastID`, `Mat`, `MtWidth`, `Thickness`, `Contour`, `GrooveParams`, `Holes`, `Objs`. The
sample's `Type` values are 1001 (a dimension container), 1005 (the rail group), 2004 (a rail
panel/profile), 3001 (a component instance), 4006 (a cutout) and 8100 (a notch list). What each
value *means* beyond the sample is not proven; a reader that needs the meaning must say so rather
than infer it from the number.

`Trans` is the local placement:

```
X, Y, Z          millimetres
Rx, Ry, Rz, Rw   unit quaternion, (x, y, z, w)
```

A world placement is the composition `parent ∘ local`; the document root is the identity. This is
the placement a reader bakes into the vertices of an instance.

## TriData

```
u32 version = 1
u32 name_chars + UTF-16LE     // material name, e.g. "Сталь\rmet Still"
16 × f64                      // 4×4 matrix (identity in the sample)
u8  flag                      // 0 in the sample
u32 triangle_count
triangle_count × 112 bytes
```

One triangle is 28 × f32:

| floats | meaning |
|---|---|
| 0–8 | three vertex positions `(x, y, z)` |
| 9–17 | three vertex normals |
| 18–20 | the face normal |
| 21–26 | three UV pairs |
| 27 | one float whose meaning is unproven (0 in the sample) |

`triangle_count × 112` must equal the blob length. The sample's four meshes and their declared
bounds:

| component | triangles | `MinX…MaxZ` (mm) |
|---|---:|---|
| hinge П | 504 | x −20…60, y −50.458…0, z 0…17.8 |
| hinge Л | 504 | x −60…20, y −50.458…0, z 0…17.8 |
| cap Л | 296 | x −63…0, y −52…0, z 0…25 |
| cap П | 280 | x 0…63, y −52…0, z 0…25 |

The positions are millimetres. A reader converts to `units::Length` once, at its own boundary.

## Contour

A 2-D outline, in the form the rail and the cutout use:

```
u32 count
count × (u8 type + 4 × f64)   // 33 bytes: (x1, y1) -> (x2, y2)
count × u32                    // trailing table; 0xFFFFFFFF in these contours
```

`type = 0x10` is a line segment. The rail's 12 segments stitch into one closed profile; the
cutout's four segments are a rectangle. The profile's coordinates are in the object's local XY
plane; the rail's `Thickness` (100 mm in the sample) is the extrusion along local Z, but the
direction of that extrusion is an interpretation of the sample, not a measured rule.

## What is not read

- `Edges` — the blob starts with an edge count (294 in the sample, equal to `RotEdgeIndex`) and
  holds records that look like edges, but their grammar is not proven.
- The notch list of the «просечки» object (2258 bytes, 54 records) uses a different contour
  variant with arcs/extra bytes. The 33-byte form above does not fit it.
- The meaning of `Type`, `BazisFlags`, `Params`, `ModelParams`, `Elastic`, `ClipPlanes` and the
  camera fields.
- The last float of a triangle.
- The row/column convention of the `TriData` 4×4 matrix: the sample's matrix is identity, so it
  cannot be measured from this file.
- Any other version of `.fr3d`, and any file with object kinds the sample does not carry.

A reader must refuse a value whose meaning is not proven, or keep it as bytes, rather than invent
a substitute. The sample's tree is evidence (`docs/research/fr3d/sample-tree.txt`), not a map.

## What an importer could own

The mesh-only shape is small and matches `crates/import`: one `ImportedMesh` per component, the
component's `Trans` baked into its vertices, the material name carried or mapped, and the holes
offered as markers. The whole-assembly shape needs the `Type`/`Contour`/`GrooveParams` decisions
above, and is a larger task. Neither is built: `docs/research/fr3d/IMPORT_FROM_BASIS.ru.md` §10
records the open questions and the clean-room boundary.
