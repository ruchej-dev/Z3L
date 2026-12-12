# The Basis-Mebelshchik files: types, units and the frame

What the program itself says its documents are, and what a reader of them may rely on. The grammar
of one of those documents — the hardware fragment `.fr3d` — is measured and written in
`../fr3d-file.md`; it folds into this file when I1 re-measures the rest. The Russian account with
the measurements and the open questions is in `docs/research/basis/`.

The program is not a dependency and not a format we write. Nothing here is copied from its
documentation or its sources: the list below is the program's own statement of the document types
it saves, relayed by the owner on 2026-12-12, in our words and with our descriptions. A value whose
meaning is not proven is marked as unknown rather than guessed.

## Why it matters

A workshop that builds in Basis-Mebelshchik owns files in these types, and the ones an import has to
read are the hardware sets (furniture is ordered, downloaded and installed as a set of library
documents), the models of the products themselves and the project that names a whole order. A
hardware document is not only triangles: it carries the mounting information — a fragment has a
**base point**, and a fitting's model usually carries the holes that let the program install it
automatically — which is what makes the difference between an imported mesh and a fitting that can
be placed, drilled and priced (ADR 0149).

## The document types

| Document | What it holds | Extension |
|---|---|---|
| Model | the three-dimensional image of a product | `.b3d` |
| Hardware | three-dimensional images of face fittings and fasteners; a model usually carries the holes that allow the fitting to be installed automatically | `.f3d` |
| Drawing | the flat image of a product with its title block, frame and decoration; a sheet may keep tables of operations and bills of materials | `.ldw` |
| Fragment | three-dimensional objects with a base point on the object or the group | `.fr3d` |
| Fragment 2D | flat graphical objects with a base point | `.frw` |
| Document library | a structured group of one module's documents | `.bln` |
| Project | the composition of the set of products an order holds, and the paths to the files that carry those products' documents (models, drawings and so on) | the list gives none |

Three readings of that table decide the work order of I1:

- **A fragment is not a scene.** `.fr3d` describes an object or a group with a base point — the
  anchor the fitting is placed by — so the file states where it goes as well as what it looks like.
- **A hardware document carries its own mounting.** `.f3d` is a fitting plus the holes it is
  installed through, which is the parametric layer a bare mesh loses.
- **A project names an order and points at files.** It holds no geometry of its own; a reader that
  opens one has to resolve the paths it states, which is a different refusal from a missing mesh.

### What an import reads, and what it does not

The owner's decision of 2026-12-12 settles the scope: the import reads the **model**, the
**hardware** and the **fragment**. A drawing and a 2D fragment are not part of an import — a
workshop's drawings are ours to produce, and a `.frw` is a drawing object — and a document library
is probably not needed either: a set arrives as the documents themselves, and the grouping a
workshop wants is our catalogue package (ADR 0148), which already holds records, their models and
their files. Whether a **project** file is in scope is still open: it carries no geometry, only the
composition of an order and the paths to its products.

## One container, four document types

Every hardware fragment, hardware document and product model the owner's libraries hold — 4 037
`.fr3d`, 2 774 `.f3d` and 2 `.b3d` — begins with the same eight bytes: `BZ85` followed by the block
marker `01 00 00 ff`. The type of document is stated **inside** it: `Header.Article.FileType` is
`1` for a model, `2` for hardware and `3` for a fragment, measured across all three families. An
extension is a file manager's hint, so a reader takes the field and never the name.

The parametric descriptor `.config` is the same block without the `BZ85` magic: the file starts at
the block marker, uncompressed, one block. The name dictionary of a header holds 15 to 25 names and
the document block holds 83 to 107, so a reader walks the dictionary and never the field numbers.

The libraries carry three version families — a header version 12 with a document 10.12 (nearly
all fragments and hardware documents), a header 15 with a document 23.15, and a scene's header 11
with a document 25.11 — and no rule may be keyed to any of them: the reader frames what it is
handed, the way task K26 forced for the `.k3` files.

## A downloaded library set

A workshop installs hardware by downloading a set and copying it into the program, so a set is a
thing with a shape. The owner supplied four of them (2026-12-12, 6 825 files, 149 MB, kept in the
gitignored `local/basis/sets/`), and every one holds three parts:

- **a folder tree of models** under the program's `Фрагменты` section, whose directories *are* the
  catalogue a shop browses — `петли SALICE/ПЕТЛИ`, `[ уст. площадки ]/крестовая/SERIES 200`,
  `[схемы наложения]/петля накладная`;
- **a nomenclature base in XML**, imported through `Файл → Импорт номенклатуры из XML`;
- **a parametric descriptor `.config`**, imported through `Выбор фурнитуры, фрагментов и схем →
  Импорт` — only the SALICE hinge set carries one.

The sets also ship a video tour and, once, an imported STEP geometry (`.C3D`); neither is part of
the format a reader needs.

## The nomenclature base in XML

UTF-8 with a byte-order mark, one root `Database > Materials > Material*`. A record carries
`Article`, `Name`, `Group_Name`, `Unit_Measure`, `Price`, `Coef`, `Length`, `Width`, `Thickness`,
`Sign`, `Overhang`, `Color`, `Texture`, `Class` and a longer tail of optional fields (`IsTape`,
`Weight`, `Comment`, `NoAvailable`, `Color_RGB`, `Color_HEX`, `Alt_Price`, `Type_Group_Material`
and so on). The five sets' bases hold 3 095, 543, 71, 79, 28, 81 and 30 records.

Two things matter. `Group_Name` is a **slash-separated catalogue path** (`МДМ/05
Петли/SALICE/площадки/крестовые/стандарт под саморез`), which is the tree a shop buys from. And
the base states no path to a model: a record and a model are joined by the article **inside** the
document — `Header.Article.Code` and each `Document.FurnList` element's `Name` as `'name\rarticle'`
— never by the file name, which carries `(article) name` in only 98 of 6 811 files. 274 of the 274
sampled hardware documents with a `Code` matched a record in the Grass base.

## The parametric descriptor

`Fasteners > Group* > {Class, Name, Fastener*}`, and one `Fastener` is a named fitting with its
numbers:

```
D H Y   A1 A2   D1 D2 D3   H1 H2 H3   X1 X2 X3   Y1
Name      'SILENTIA+ петля с довод накл (90/110) +пл-ка H4 евровинт'
Elements  'the hinge\rC7A6AE9\x0bthe mounting plate\rC…'
Path      'Петли SALICE'    Class 4    Color 536870911
```

The numbers are mounting spacings, not geometry: `D 35` is a hinge cup's diameter, `H 13.5` its
depth, `Y 21.5` its setback, `A1 48` the cup's hole spacing, `A2 32` the 32 mm system of the
mounting plate. `Elements` names the parts the fitting is assembled from, each as its display name,
`\r`, its article, the parts separated by `0x0b`. This is the meta-information that turns a mesh
into a fitting a shop can place, bore and price.

## What a product model states

Measured on two scenes. `Model > Obj*`, and an object says what it is by `Type`:

- **`4002` — a panel**: `Trans` in millimetres with a quaternion, `Mat` as `'name\rarticle'`,
  `Thick`, `TexDir`/`TexAngle`, `Contour` — the outline in the panel's own plane — and
  `Butts > Butt { Mat, Thick, Elem, Sign, Overhung, Allowance, Clip }`, one banding per edge,
  `Elem` naming the edge by its number.
- **`1001` — «Габаритная рамка»**, the bounding frame H2 could only see as a number.
- **`1005` — a block**: a placed group with its own `Objs` and a `JointLength`, which is how a
  parametric fitting sits in a product.

The panel's `Contour` uses the same records H2 measured — `u32 count`, then `count × (u8 type +
4 × f64)`, 33 bytes each — but **without** the trailing `count × u32` array the rail carried, so
the blob has two forms and the tail is not to be assumed.

## Units, precision and the frame

The program measures lengths in millimetres by default and angles in degrees with fractions, and it
presents at most four decimal places, a number the workshop's own settings can change. Its
coordinate system is a right-handed Cartesian one, whose origin sits by default at the left, bottom,
far corner of the model's bounding box; the **ЛСК** button moves that origin, and object coordinates
are read from wherever the origin currently is.

Two consequences for a reader, both of which have to be decided once rather than per file:

- **The fourth decimal is finer than our unit.** One ten-thousandth of a millimetre is 0.1 µm and
  one ten-thousandth of a degree is 0.1 millidegree, while `units::Length` and `units::Degrees` are
  whole micrometres and whole millidegrees. A file value finer than that is either rounded under a
  stated rule or refused — never dropped silently.
- **The origin is state, not a constant.** Because the numbers count from a movable origin, a
  reader has to know whether the file stores the shift; if it does not, an imported product has a
  size and no place, and saying so is the honest outcome. The bounding-box corner is how the origin
  is *drawn*, not how it is stored, so it cannot stand in for the shift.

## What a reader may rely on today

One container for four document types and the type stated inside it; the field tree, the triangle
meshes, the placements and the contour of a fragment; the panel, its banding and the block of a
product model; the nomenclature base's grammar and the article that joins it to a document; the
parametric descriptor's tree and the meaning of its number set. Every one of those is measured on
the owner's libraries, and the research that measured it is in `docs/research/basis/`.

Everything above the table of types — the units, the four decimal places, the movable origin — is
the program's statement rather than a measurement, and a `.ldw`, `.frw`, `.bln` or project file has
never been opened.

## What is not known

- The extension of a project file: the program's own list of types does not name one, so whether a
  project is imported at all is a question for the owner.
- Where the origin shift is stored, if at all: the reference says coordinates count from the current
  origin and that the origin moves, so the file either keeps the shift or keeps numbers in a frame
  nothing names.
- Which axis is up. The reference says a right-handed Cartesian frame and nothing about the axes;
  the one measured sample fits a Z-up reading, which is one file, not the program's statement.
- Whether `f3d` states its holes in the container, the tree and the payload the `.fr3d` sample
  showed, or in a structure of its own. What a fragment and a scene are has been read; what a
  hardware document carries beyond its thumbnail, its article and its model has not.
- How the descriptor's numbers become bores and coordinates: the table of spacings is known, its
  attachment to the geometry is not, and that attachment is the whole of a full import.
- The meaning of `DatumMode`, `BuildAccuracy`, `LDistance`, `HardwareKey`, `ParamOffset`, `ArtPos`,
  `Des`, `TexDir`, `TexAngle`, `Estimate` and `RotationList`, and the encoding of
  `DateTimeLastSaved`.
- Whether the `\r` and `0x0b` separators seen beside names and articles are grammar or convention.
- What the `.C3D` container is, and whether a shop's `[схемы наложения]` documents are a placement
  rule for a fitting or only pictures of one.
- Whether the four-decimal precision appears in practice: a value finer than 0.1 µm has not been
  seen yet, and the rounding rule is the reader's to state either way.
- Where a fragment's base point is stored. A document's header carries `DatumMode` and
  `LDistance.Min`/`LDistance.Max` — a "datum" and a distance is exactly what a base point would be
  called — but the values were not proven, and `LDistance` reads `0` in the samples opened so far.
