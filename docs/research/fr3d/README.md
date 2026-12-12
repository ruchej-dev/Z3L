# Basis-Mebelshchik `.fr3d` research, kept as evidence

The reverse-engineering of the Basis-Mebelshchik furniture file, measured on one file the owner
supplied: `(K016.001_.101) Навесы + рейка (612-05 2M).fr3d` (51 728 bytes). **None of this is built,
imported or shipped by Z3L**: it is the record of how the file was read, for the session that has to
implement an importer or re-derive a number.

The source of truth for what a future reader may rely on is `docs/domain/basis-file.md`, where the
`.fr3d` grammar measured here is folded. The Russian account, with the measurements, the export
instructions and the open questions, is `IMPORT_FROM_BASIS.ru.md`. Where they disagree, the domain
file wins.

The `.fr3d` itself is **not** checked in. It is a commercial library item from the owner's
collection, not a project fixture; the reader takes the owner's file as an argument. The evidence
kept here is the script, the sample's field tree and the generated summary.

| File | What it is |
|---|---|
| `IMPORT_FROM_BASIS.ru.md` | the full research note (Russian), headed «Импорт из Базис-Мебельщик» |
| `fr3d_export.py` | the standalone reader/exporter: container, tree, `TriData`, `Contour`, OBJ/MTL |
| `sample-tree.txt` | the sample's whole field tree: names, values, blob sizes |
| `sample-summary.json` | the sample's components, what the exporter wrote and what it skipped |
| `sample-preview.png` | a matplotlib render of the assembled sample, for orientation only |

Two warnings for whoever reads them:

- The offsets and object layouts in `sample-tree.txt` are expectations for **this one file**, never
  a reader's map. The grammar is in `docs/domain/basis-file.md`; the sample is evidence.
- The 54-record contour of the «просечки» object and the `Edges` blob are **not** decoded. The
  research says so in the places where they appear, and the exporter skips them rather than guessing.
