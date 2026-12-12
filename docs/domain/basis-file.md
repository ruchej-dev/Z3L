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

Only the container, the field tree, the triangle meshes, the contour and the placements of one
`.fr3d` sample, as recorded in `../fr3d-file.md`. Everything above the table — the types, the units,
the four decimal places and the movable origin — is the program's statement, not a measurement: no
sample of `.b3d` or `.f3d` has been read yet, and neither has a project file.

## What is not known

- The extension of a project file: the program's own list of types does not name one, so whether a
  project is imported at all is a question for the owner.
- Where the origin shift is stored, if at all: the reference says coordinates count from the current
  origin and that the origin moves, so the file either keeps the shift or keeps numbers in a frame
  nothing names.
- Which axis is up. The reference says a right-handed Cartesian frame and nothing about the axes;
  the one measured sample fits a Z-up reading, which is one file, not the program's statement.
- Whether `f3d` states its holes in the container, the tree and the payload the `.fr3d` sample
  showed, or in a structure of its own.
- Where a fragment's base point is stored: no separate field was found in the measured sample, and
  the root of its object tree is an object, not a point.
- How a set of library documents is laid out on disk when a workshop downloads one, if a document
  library is not read: which files a set holds and what orders them.
