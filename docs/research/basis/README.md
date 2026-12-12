# Basis-Mebelshchik formats, kept as evidence

The research of the program's own documents, for the session that has to build an importer (task
I1). **None of this is built, imported or shipped by Z3L**: it is the record of what the program
states about itself and what was measured in the files, so no session re-derives a number.

The source of truth for what a reader may rely on is `docs/domain/basis-file.md` (English). This
folder holds the measurements, the Russian account, the scripts and the open questions; where they
disagree, the domain file wins.

The samples are **not** checked in. They are paid library items from the owner's collection, and
they sit in the gitignored `local/basis/` (`fr3d/`, `f3d/`, `b3d/`, with `INDEX.txt` naming each
file's bytes and sha256). A script here takes any sample as an argument.

| File | What it is |
|---|---|
| `LIBRARY_SET.ru.md` | a downloaded set measured: its three parts, the XML nomenclature base, the `.config` numbering, the scene's panels and blocks, and the four document types in one container |
| `DOCUMENT_TYPES.ru.md` | the document types and extensions the program lists, and which of them an import reads |
| `UNITS.ru.md` | millimetres, four decimal places and the movable origin: the two numbers finer than our units, and why the frame is state |
| `../fr3d/` | the `.fr3d` research done under H2: the reader script, the sample's tree and summary |

The sets themselves are in `local/basis/sets/` and their inventory with hashes is
`local/basis/SETS.txt`; the video tours and the H2 export artifacts are not copied.

Two warnings for whoever reads them:

- The program's document-type list is a statement about the program, not a measurement of a file.
  Only `.fr3d` has been measured, on one sample.
- Nothing in this folder may be quoted into the program, its data files, its tests or its interface
  text (AGENTS.md §4.6).
