# 0262. A scene is one container file, and a baked mesh is an asset inside it

- Status: Accepted; governs the scene file's framing (`crates/project`) and the schema rule of ADR
  0096. The mesh payload and the document's reference are superseded by
  [0263](0263-a-mesh-is-an-asset-the-scene-names.md)
- Date: 2026-11-28

## Context

A scene was one UTF-8 JSON text: an envelope, the document, and every baked mesh written inline as
its vertex positions and faces. Two facts made that untenable.

**A mesh belongs to the scene and cannot travel outside it.** The owner's rule for the file layer is
one file for a scene and a folder for a package. A mesh written to a sibling file, or referenced by a
path, would lose its owner the moment someone copies the scene — the file a person moves would draw
a cabinet with the imported hinges missing, and nothing would say why. Hardware models arrive as
triangle meshes (H1), so a scene of a hundred doors with a hundred hinges would carry the same hinge
mesh a hundred times in text.

**A text envelope cannot carry bytes without inflating them.** Vertex data as decimal JSON costs
roughly ten bytes a coordinate and must be parsed before it can be used. A container can hold the
same payload verbatim and be refused at the first byte if it is not one of ours.

Two open questions of `docs/domain/scene-file.md` §10 named this: whether the file moves to a binary
form, and whether assets — textures and imported meshes — get a section or stay outside.

## Decision

**A saved scene is one binary container file** with the extension `.z3l`:

```text
+0   magic      8 bytes  "Z3LSCENE"
+8   layout     1 byte   the container layout version, 1
+9   entries    4 bytes  u32, little-endian
+13  table      per entry: u16 name length, the name as UTF-8, u64 offset, u64 length
     blobs      the entries themselves, in table order, to the end of the file
```

- **Two kinds of entry.** `scene.json` is the envelope exactly as it was — `format`,
  `format_version`, `document`, `settings` and the preserved top-level sections. `assets/<digest>` is
  one byte stream named by the SHA-256 of its own bytes in lowercase hexadecimal.
- **The table describes the file exactly.** Offsets are absolute, the blobs tile the remainder with
  no gap and no trailing byte, and a name must be either `scene.json` or an asset digest. A file cut
  short, padded, overlapping or foreign is a readable refusal at the first check it fails, and the
  parse reads the whole table before it allocates anything from it.
- **A baked mesh is an asset, and the document names it.** `Geometry::Mesh` keeps its model shape —
  a real `model::Mesh` with positions and faces in memory — and its *file* form is
  `{"kind": "mesh", "asset": "<digest>"}`. Writing lifts every mesh out of the document into an
  asset, so two nodes that carry one mesh write one entry; reading resolves each reference back into
  a mesh and refuses a reference the container does not carry, bytes that do not hash to their name,
  or a mesh written inline. *(Superseded by 0263: the payload is the model's own bytes and the
  document holds the mesh once, shared.)*
- **No compression and no alignment.** The format does not depend on a compression crate, on native
  endianness or on a platform allocator, so the same file opens on Windows, Linux and macOS and the
  build stays free of C code.
- **The framing version moves to 2, and the document's schema to 41.** The container is a framing
  change; the mesh's file form is a document-layout change. Both are bumps under ADR 0096: the old
  loader is deleted, there is no migration, and one golden file is regenerated.

## Consequences

- A scene that carries meshes is one file a person can copy, archive or mail, and the meshes it
  draws can never be lost or swapped under it.
- The envelope's bytes change with the document's key order: the writer serializes through a JSON
  value, whose map is sorted, so `scene.json` is canonical rather than in struct order. Nothing reads
  the order; a diff of two saves is still a diff of the document.
- An asset entry that no node references is dropped on the next save. That is the one place the
  container is not a verbatim copy, and it is safe because the schema check refuses a file whose
  document this build cannot fully understand.
- A reader of the file needs the container layout to look inside. `crates/project/src/container.rs`
  is public for that reason, and the scene tests build corrupt containers through it.
- Scene files written before this change stop opening, as every pre-`1.0` format change does; the
  changelog says so in its own line.
- A future compression or an entry of another kind is a container layout bump, not a quiet widening
  of this one.

## Related

- [0038](0038-the-scene-file-lives-in-its-own-crate.md) — the scene file owns its envelope; this
  record adds the framing below it.
- [0096](0096-before-the-first-release-the-format-has-no-past.md) — the rule that lets both version
  numbers move without a loader for the old layout.
- [0037](0037-a-geometry-object-is-a-mesh-or-a-feature-history.md) — a baked mesh is document data,
  which is why it is stored with the scene rather than with a cache.
- [`docs/domain/scene-file.md`](../domain/scene-file.md) — the format this record describes.
