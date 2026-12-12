# The Basis-Mebelshchik document types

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
- **A library is a set of documents, not a file.** The thing a workshop downloads and imports is a
  `.bln` group, so the reader has to name its layout before it can name a single document inside it.
- **A project names an order and points at files.** It holds no geometry of its own; a reader that
  opens one has to resolve the paths it states, which is a different refusal from a missing mesh.

## What a reader may rely on today

Only the container, the field tree, the triangle meshes, the contour and the placements of one
`.fr3d` sample, as recorded in `../fr3d-file.md`. The document-type list above is the program's
statement, not a measurement: no sample of `.b3d`, `.f3d`, `.ldw`, `.frw`, `.bln` or a project file
has been read yet.

## What is not known

- The extension of a project file: the program's own list of types does not name one.
- How a `.bln` library indexes the documents it groups: a list of names, a tree, or one container.
- Whether `f3d` states its holes in the container, the tree and the payload the `.fr3d` sample
  showed, or in a structure of its own.
- Where a fragment's base point is stored: no separate field was found in the measured sample, and
  the root of its object tree is an object, not a point.
- Whether a drawing `.ldw` belongs to an import at all, or to a drawing task of its own.
