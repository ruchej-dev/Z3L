# 0263. A mesh is an asset the scene names, held once and written on its own

- Status: Accepted; supersedes the mesh-payload clause of 0262 (`Geometry::Mesh` keeps its model
  shape), and governs `model::MeshAsset`, `model::AssetHash` and the container's mesh payload
- Date: 2026-11-28

## Context

ADR 0262 made the file name an asset and left the document carrying the mesh: `Geometry::Mesh(Mesh)`
inline in memory, with the writer lifting each mesh out into an entry and the reader putting it back.
The owner's rule (2026-11-28) says the other half: **an object imported from any format is stored as
an asset, and the document holds the hash to it.** The inline shape fails that rule in a way a person
feels: a scene that places one imported hinge in twenty doors holds twenty copies of the hinge's mesh
in memory, and only the save deduplicates them. It also makes the digest a file-layer accident
recomputed by whoever writes, rather than the mesh's own identity.

The first version of the container stored a mesh asset as the document's JSON slice. That is the
payload of a serializer, not of the model: its bytes depend on key order and number formatting, so
the digest of a mesh was really the digest of `serde_json`'s output, and a mesh edit had to build a
JSON value to name itself.

## Decision

**A baked mesh is an asset, and its name is the digest of the model's own payload bytes.**

- `model::Mesh::asset_bytes` is the canonical payload: a seven-byte magic, a version, the two counts,
  then every position as three little-endian `i64` micrometres and every face as its `u32` indices.
  One mesh has exactly one spelling, so the SHA-256 of those bytes is an identity rather than an
  encoding artefact. `Mesh::from_asset_bytes` reads it with the mesh's own limits, checked against
  the payload's length before any allocation.
- `model::AssetHash` is that digest: 32 bytes in memory, 64 lowercase hexadecimal characters when
  written. It is `Copy`, ordered and hashable, because it is compared and copied far more often than
  it is printed.
- `model::MeshAsset` is the payload once, shared: a name and an `Arc<Mesh>`. `Geometry::Mesh` holds
  one, so twenty nodes that carry one hinge hold one hinge; equality is the name; the document's
  serialized value carries the name and the payload side by side so a `serde` round trip of a
  `Project` is one value, and the scene writer drops the payload and leaves the name.
- **An edit is copy on write.** `Geometry::set_mesh` and a `move_mesh_vertices` command build a new
  asset instead of mutating the shared payload, so a node that shared its mesh keeps it byte for byte
  and a content-addressed asset can never change under a node that still names it. Undo snapshots
  clone the tree, which clones the `Arc`s, so a mesh is not copied per undo entry.
- **The file stores the store, not the tree.** The writer collects the assets the document names
  (`Project::mesh_assets`), writes each payload once as `assets/<digest>`, and leaves
  `{"kind": "mesh", "asset": "<digest>"}` in `scene.json`. The loader decodes each entry, gives the
  payload back to the document and lets `MeshAsset` verify that the name is the digest of what it
  received. An asset no node names is not written.
- **The container layout moves to 2.** The entry table is unchanged; an asset's payload form is not,
  so a file written by the previous build is refused by its layout number rather than by a decoder
  that would guess (ADR 0096). The document's schema stays 41: the file's `document` already named
  the asset, and its shape did not change.

## Consequences

- A scene is one file whose bodies cannot be lost, swapped or duplicated: one hinge mesh is one entry
  and one `Arc`, however many doors place it.
- A mesh edit costs a copy of the mesh plus one digest; a save costs one digest per mesh, not per
  node. Neither is on the frame path.
- An imported model (H1) needs no new payload kind: it becomes a `Geometry::Mesh` and the store takes
  care of identity, deduplication and the file.
- A future asset kind — a picture, a shared library — is another entry under the same name rule, or
  another decision; the mesh's payload form is now the model's, not the file's.
- The document still holds the payload, shared and immutable, rather than only its name. That is the
  price of a geometry accessor that does not need the project to answer `as_mesh`; a strict
  name-only store would make every geometry reader project-aware, and this record chooses the
  shared-payload form for that reason.

## Related

- [0262](0262-a-scene-is-one-container-file.md) — the container, its entry table and its atomic
  write; this record changes the payload inside the asset entry and the document's reference.
- [0037](0037-a-geometry-object-is-a-mesh-or-a-feature-history.md) — a baked mesh is document data.
- [0096](0096-before-the-first-release-the-format-has-no-past.md) — why the layout moves without a
  reader for the old one.
- [`docs/domain/scene-file.md`](../domain/scene-file.md) — the format this record describes.
