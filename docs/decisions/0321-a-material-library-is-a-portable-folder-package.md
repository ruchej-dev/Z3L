# 0321. A material library is a portable folder package with shared textures

- Status: Accepted; records the owner's answer of 2026-12-18 about material library storage
- Date: 2026-12-18

## Context

The owner asked for a render material manager able to connect external libraries, disconnect them,
save a library separately, rename libraries/folders/materials and support nested categories. The
question was whether a material should be a folder of its own (`material.json` + local textures)
or whether one `library.json` with shared `textures/` remains the package.

## Decision

- **One library is one folder with `library.json` and a shared `textures/` folder.** The library
  file stays human-readable and is a manifest of the library's records; `textures/` holds the
  pictures the records name by relative path (e.g. `textures/oak.png`). A material record does not
  own a nested folder tree.
- **Textures are indexed as assets by their path in `textures/`.** The Textures tab reads and
  renames/replaces them through the library, and a rename/move rewrites the records that name it
  atomically; a separate numeric texture-id registry is not introduced now because the relative
  path keeps the file portable and readable, and the library is the sharing unit.
- **Save library as / external libraries / import use the same folder package.** Connecting an
  external library points at a folder with this layout (read-only to the workspace); Save library
  as copies/writes a self-contained folder with `library.json` + `textures/`; an archive is an
  optional packaged form of the same folder layout, imported by the same reader and never a second
  hidden format. The shell validates the manifest and pictures before writing or connecting and
  keeps the old file byte-for-byte as a backup on edits/upgrades (ADR 0096, 0306).
- **Old files upgrade explicitly.** A schema change for nested folders/types/emboss is handled by
  the explicit upgrade path that keeps the old bytes as `library.json.v<schema>.bak`; declining
  writes nothing.

## Consequences

- A workshop can share a library by copying or archiving one folder; external libraries use the
  same manifest and are stripped of write offers.
- A material alone is shared as its library (or exported in a future material export); a future
  id-based texture registry or per-material folders would need their own ADR and schema bump.
- The storage layout decides U199/U202; texture paths remain relative so moving the library folder
  keeps it working.

## Related

- [0244](0244-the-renders-materials-are-a-library-of-their-own.md) — the render material library.
- [0305](0305-the-standard-material-library-is-embedded-and-procedural-roughness-is-noise.md) —
  standard/external/workspace libraries.
- [0306](0306-a-workshop-material-library-upgrades-explicitly.md) — explicit upgrade and backup.
- [0317](0317-a-material-saves-explicitly-and-standard-records-are-overridden.md) — saving and
  folders.
- [0319](0319-render-assets-have-an-immutable-type-and-the-material-window-is-an-asset-editor.md) —
  asset editor and manager operations.
