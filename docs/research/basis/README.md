# Basis-Mebelshchik formats, kept as evidence

The research of the program's own documents, for the session that has to build an importer (task
I1). **None of this is built, imported or shipped by Z3L**: it is the record of what the program
states about itself and what was measured in the files, so no session re-derives a number.

The source of truth for what a reader may rely on is `docs/domain/basis-file.md` (English). This
folder holds the measurements, the Russian account, the scripts and the open questions; where they
disagree, the domain file wins. The `.fr3d` grammar measured under H2 is folded into it; the H2
folder stays as the record of that research.

The samples are **not** checked in. They are paid library items from the owner's collection, and
they sit in the gitignored `local/basis/` (`fr3d/`, `f3d/`, `b3d/`, `sets/`, with `INDEX.txt` and
`SETS.txt` naming each file's bytes and digest). A script here takes any sample as an argument.

| File | What it is |
|---|---|
| `basis_read.py` | the reader: container, name dictionary, typed tree, header, document, objects, meshes, contours and the mounting, for any of the three document kinds |
| `OBJECTS.ru.md` | the 57 samples measured: the object kinds, the contour algebra, the multi-material mesh, panels, banding, machining and the owner's drilling decision |
| `LIBRARY_SET.ru.md` | a downloaded set measured: its three parts, the XML nomenclature base, the `.config` numbering, the scene's panels and blocks, and the four document types in one container |
| `DOCUMENT_TYPES.ru.md` | the document types and extensions the program lists, and which of them an import reads |
| `UNITS.ru.md` | millimetres, four decimal places and the movable origin: the two numbers finer than our units, and why the frame is state |
| `THIRD_PARTY_VIEWER.ru.md` | what a third-party browser viewer of the same files states about the grammar — the 64-byte trailer, the triangle's edge flags, the `−1` array fields, the hole-to-panel intersection — and which of it was re-measured here |
| `../fr3d/` | the `.fr3d` research done under H2: the H2 reader/exporter, the sample's tree and summary |

The sets themselves are in `local/basis/sets/` and their inventory with hashes is
`local/basis/SETS.txt`; the video tours and the H2 export artifacts are not copied.

Reading a file with the script:

```sh
python3 docs/research/basis/basis_read.py local/basis/b3d/шкаф.b3d --scene
python3 docs/research/basis/basis_read.py local/basis/f3d/Полкодержатель,\ арт\ 141.f3d --mount
python3 docs/research/basis/basis_read.py local/basis/fr3d/Навес\ для\ шкафа\ CH05\ \(компл.\).fr3d --tree
```

Two warnings for whoever reads them:

- The program's document-type list is a statement about the program, not a measurement of a file,
  and the meaning of a field the domain file marks unknown is a guess unless it is measured.
- Nothing in this folder may be quoted into the program, its data files, its tests or its interface
  text (AGENTS.md §4.6).
