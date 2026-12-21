# 0326. A material library archive is a stored ZIP of the package layout

- Status: Accepted; implements ADR 0321's optional archive form and U199
- Date: 2026-12-18

## Context

ADR 0321 fixed one library layout — a folder with `library.json` and a shared `textures/` — and
allowed an optional archive of the same layout without a second hidden format. A workshop shares a
library by copying the folder or by handing over one file; an archive must stay plainly readable
and must not add a dependency or a compressed container the program cannot inspect.

## Decision

- **One archive is one stored ZIP: `library.json` plus the referenced `textures/...` entries.** No
  compression, no custom index, no manifest beside the manifest. Entries are the same relative
  paths a folder package holds, so extracting an archive produces exactly the folder package, and
  zipping a folder package with any standard tool produces the same archive. CRC32 guards each
  entry and import verifies it before extraction.
- **Import accepts stored entries only, bounded and path-safe.** Archive size (128 MiB), entry
  count (4096) and entry-name length are capped; only `library.json` and safe relative
  `textures/...` paths are extracted (no `..`, no absolute path, no backslash); compressed or
  encrypted entries are refused with a sentence naming the method. Extraction validates the whole
  library and decodes every referenced picture with the same reader as the workshop folder; a
  failure removes what was extracted.
- **Save-as and export write a conflicting target nowhere.** Both refuse an existing
  `library.json`/archive or conflicting picture path, copy packs through temporary siblings, and
  write the library last. Import extracts into a fresh folder under the workspace `imported/`
  directory and connects it as an ordinary read-only external library (`libraries.json`), so the
  same reader and read-only rules apply; a refusal writes and leaves no connection.

## Consequences

- No dependency is added; the ZIP writer/reader is ordinary Rust in `materials::package`.
- A folder package and its archive are interchangeable: unzipping by hand gives a connectable
  library folder, and exporting a folder package produces a standard ZIP that other programs open.
- Compressed archives are not imported (the sentence names the compression method); a workshop can
  unpack and re-zip stored, or simply connect the folder.

## Related

- [0321](0321-a-material-library-is-a-portable-folder-package.md) — the folder package layout and
  the optional archive form.
- [0306](0306-a-workshop-material-library-upgrades-explicitly.md) — explicit upgrade with kept
  backup; edits keep `library.json.bak`.
