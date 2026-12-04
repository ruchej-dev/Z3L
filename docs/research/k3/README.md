# K3 research, kept as evidence

The reverse-engineering of the K3-Mebel project file, kept so the tree does not depend on a folder
outside it. **None of this is built, imported or run by Z3L**: it is a record of how the file's
grammar was measured, for the session that has to re-derive an offset or question a number.

The source of truth for what we read is `docs/domain/k3-file.md`; the reader is
`crates/import/src/k3/`; the fixtures it is tested against are
`crates/import/tests/fixtures/k3/`. Where a document here disagrees with those, they win.

| File | What it is |
|---|---|
| `K3_IMPORT_FULL.ru.md` | the merged specification dated 2026-12-04 (Russian), including the parametric panel layer |
| `K3_FORMAT_SPECIFICATION_RU.md` | the first package's specification (Russian), revision 2.0 |
| `k3_core.py` | the Python parser the merged specification describes |
| `k3_import_blender.py` | a Blender importer over `k3_core.py`: hierarchy, parametric panels, panel names |
| `parse214.py` | the attribute layer for the cabinet sample: named chunks, element names and sizes, section 2/3/5 readers |
| `k3_scene_export.py`, `test_k3_export.py` | the first package's converter and its regression test |
| `notes/` | the measurements each document was written from, including one superseded hypothesis |

Two warnings for whoever reads them:

- `notes/face_buffer.md` records the **wrong** framing of the face buffer (`(edge, a, face, b)` and
  8-byte face records). It is superseded by the oriented-side reading in `K3_FORMAT_SPECIFICATION_RU.md`
  §5 and `docs/domain/k3-file.md`; it is kept because it shows what the wrong model cost.
- The sample-specific offsets, face counts and part layouts in `notes/` are expected values for
  those three files, never a reader's map.
