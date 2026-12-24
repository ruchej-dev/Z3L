# Scene file

Status: design specification. This document defines the file that holds a scene: its envelope, its
versions, what it stores and what it deliberately omits, how it is written and read, and how it
relates to an order. Panel geometry, materials and the document model are described in their own
documents.

Related documents:

- [Scene document](document.md) — the document this file carries, its schema and migrations.
- [Geometry objects](geometry.md) — objects with a baked mesh, a parametric primitive or a feature history.
- [Nomenclature directory](nomenclature.md) — the external directory the file does not store.

Related decisions: [0005](../decisions/0005-material-catalogue.md),
[0029](../decisions/0029-view-state-belongs-to-the-session.md),
[0031](../decisions/0031-external-resources-keep-their-own-system-of-record.md),
[0032](../decisions/0032-an-order-keeps-its-versions-as-folders.md),
[0036](../decisions/0036-cameras-and-lights-are-scene-objects.md) and
[0037](../decisions/0037-a-geometry-object-is-a-mesh-or-a-feature-history.md) and
[0262](../decisions/0262-a-scene-is-one-container-file.md).

## 1. Terms

- **Scene** — everything the editor shows and saves: objects, camera objects, light objects, the
  active camera and scene settings. A scene does not know whether it is part of an order.
- **Scene file** — a saved scene: one binary container holding the envelope and the meshes the
  document owns.
- **Container** — the file's bytes: a header, an entry table and the entries it names.
- **Entry** — one named byte stream in a container. `scene.json` is the envelope; `assets/<digest>`
  is a mesh.
- **Asset** — a baked mesh stored once and named by the SHA-256 of its own bytes.
- **Document** — the part of the scene that commands change, undo covers and `Revision` counts: the
  serialized `Project`.
- **Envelope** — the JSON entry that owns the format version and protects top-level sections it does
  not understand.
- **Format version** — the version of the envelope and its container framing.
- **Schema** — the version of the document's own layout, carried inside the document.
- **Session** — runtime state of an open editor; it is not saved.

## 2. The file is one container around the document

A scene file is a binary container with the extension `.z3l`:

```text
+0   magic      8 bytes  "Z3LSCENE"
+8   layout     1 byte   the container layout version, 2
+9   entries    4 bytes  u32, little-endian
+13  table      per entry: u16 name length, the name as UTF-8, u64 offset, u64 length
     blobs      the entries themselves, in table order, to the end of the file
```

- The table describes the file exactly: offsets are absolute, the blobs follow one another without a
  gap, and the last one ends at the end of the file. A foreign or truncated file is a readable
  refusal at the first check it fails.
- A name is either `scene.json` or `assets/<digest>`, where the digest is the SHA-256 of the entry's
  own bytes in lowercase hexadecimal. An asset whose bytes do not hash to its name is a corrupt
  container, and a name that is neither is refused.
- There is no compression, no alignment and no native endianness: the same file opens on Windows,
  Linux and macOS, and reading it needs no C code.

The `scene.json` entry is the envelope:

```json
{
  "document": {
    "active_camera": 17,
    "next_id": 120,
    "revision": 42,
    "root": {},
    "schema_version": 41
  },
  "format": "furniture.scene",
  "format_version": 2,
  "settings": { "overlay_lap": 14000, "panel": { "board": "1-9", "edge": "1-101", "finish": 4 } }
}
```

- `format` is the constant `furniture.scene`. A file without it is not a scene file, and the reader
  says so instead of guessing.
- `format_version` versions the framing: the container, the envelope keys, the document key and the
  top-level layout.
- `settings` holds the factory's numbers the piece was built with: `overlay_lap`, the lap an
  overlay front takes past the opening in micrometres ([0240](../decisions/0240-a-lap-is-the-boards-own-number.md)),
  and the optional `panel` factory material defaults `{ board, edge, finish }` a newly created panel
  takes ([0391](../decisions/0391-panel-factory-defaults-live-in-the-scene-and-fallback-tones-follow-the-node-id.md)).
  An empty `panel` set is omitted from the file; a scene opened without the section answers unset
  defaults. They are the *scene's* and not the workspace's: the theme and the language belong to a
  person, a lap and a factory board belong to the furniture, and a command reads them from the scene
  it writes. The key is additive: a build that does not know it keeps it in the preserved sections,
  so `format_version` does not move for it. A file written before the section existed answers the
  build's default ([`DEFAULT_OVERLAY_LAP`](../../crates/project/src/lib.rs)), which is the gap the
  workshop's standards file (O2) closes.
- `materials` holds the scene's own render-material records, when it carries any: a JSON list of
  records in the shape `library.json` writes, which stand in front of the workshop library for that
  scene alone (U194). The key is additive and preserved by a build that does not know it, so
  `format_version` does not move for it; a scene without the section wears the workshop library as
  before, and a recipe writes the section from a `{"material": {…}}` line.
- `document` holds the document exactly as the model defines it. It is the only document payload the
  file has; cameras and lights are nodes inside it, not a second section
  ([0036](../decisions/0036-cameras-and-lights-are-scene-objects.md)).
- JSON keys are written sorted, so the same document always yields the same envelope bytes.
- A baked mesh's geometry names the asset that holds it — `{"kind": "mesh", "asset": "<digest>"}` —
  and never carries its vertices: the payload is the `assets/<digest>` entry, the model's own binary
  form, named by its digest ([0263](../decisions/0263-a-mesh-is-an-asset-the-scene-names.md)).
- The three numbers are independent: a change to the container bumps `layout`; a change to the
  envelope bumps `format_version`; a change to the document layout bumps `schema`.
- `project` implements the container, the envelope and the atomic writer; check its golden under
  `crates/project/tests/golden/` when a schema bump lands
  ([ADR 0038](../decisions/0038-the-scene-file-lives-in-its-own-crate.md),
  [ADR 0262](../decisions/0262-a-scene-is-one-container-file.md)).

## 3. What the file stores

- the node tree: containers, panels, geometry objects, camera objects and light objects;
- each node's placement (its origin), stored `pivot_local` offset and typed properties, including its furniture type;
- panels: nominal size, material reference with `last_known_thickness`, banding with its fallbacks,
  machining;
- geometry objects: a baked mesh, the parameters of a primitive or the ordered features of a
  constructive object ([0037](../decisions/0037-a-geometry-object-is-a-mesh-or-a-feature-history.md),
  [0054](../decisions/0054-a-primitive-keeps-the-parameters-that-built-it.md));
- the baked meshes themselves, each stored once in the container's `assets/` and named by the digest
  of its own bytes, so two nodes that carry one mesh share one entry and a copied scene keeps its
  bodies. The payload is the model's binary form — a magic, a version, the two counts, then every
  position as three `i64` micrometres and every face as its `u32` indices — so one mesh has exactly
  one spelling and its digest does not depend on a serializer;
- camera and light parameters, and the active camera;
- the scene lighting environment (none, a physical sky or an HDRI map), whose HDRI record stores a
  path string: an ordinary file path as written, or `builtin:<file>.hdr` naming one of the bundled
  standard maps embedded in the program ([0393](../decisions/0393-bundled-standard-hdri-maps-use-a-builtin-path.md));
- scene settings: the factory's numbers (the overlay lap and the panel material defaults) and,
  later, world ambient and render settings;
- the document schema, revision and id allocator;
- the format version.

## 4. What the file never stores

- **anything about an order** — number, customer, version, status, prices, deadlines. The order
  program owns them ([0031](../decisions/0031-external-resources-keep-their-own-system-of-record.md),
  [0032](../decisions/0032-an-order-keeps-its-versions-as-folders.md)); a scene inside an order
  version folder is an ordinary scene file;
- the material catalogue ([0005](../decisions/0005-material-catalogue.md));
- derived geometry: the evaluated mesh of a constructive object, tessellation, bounds, caches — a
  *baked* mesh is document data and is stored, a derived one never is;
- diagnostics and problem states;
- the undo and redo history;
- selection, hover, open containers, viewport navigation, grid, shading, projection and the work
  plane;
- window layout, panel sizes, the list of recently opened files;
- credentials, endpoints, conversations and any assistant state. Chat transcripts are local sidecars under the OS data directory (ADR 0402, ADR 0413): one directory per session with `meta.json` and append-only `transcript.jsonl`, never inside a scene, the repository, settings or a log; restored wire history keeps attachment and tool-picture `image_url` data URLs so a saved chat can replay them, bounded by the per-message attachment limits. Chat image attachments live
  in the turn and its request: the prompt allows up to four PNG, JPEG or WebP files of at most 8 MiB
  each and 4096 pixels a side, sent to an OpenAI-compatible endpoint as base64 `image_url` data URLs;
  the agent-process (ACP) backend refuses attachments plainly, and a model or endpoint that cannot
  read images answers with its own refusal. Nothing of an image enters the scene file, undo history,
  repository or log (J38, J54).

## 5. Loading

1. Read the container: the magic, the layout number and the entry table, before any blob is sliced.
2. Refuse a foreign file, an unsupported layout, a table that names bytes the file does not hold, a
   name that is neither the envelope nor an asset, and a truncated or padded file, with a readable
   error.
3. Parse the `scene.json` entry and check the envelope: a missing or different `format`, and a
   `format_version` newer than this build, are readable errors.
4. Refuse a document `schema` that is not the current one (section 7). The document's own reader
   makes this check before it parses a single field, so the envelope and any other door into a
   document answer with the same sentence.
5. Resolve the mesh assets: each `{"kind": "mesh", "asset": "<digest>"}` is given the payload of the
   entry that names it, decoded by the model's own reader. A reference the file does not carry,
   bytes that do not hash to their name, and a mesh written inline are readable refusals, never a
   body that silently disappears.
6. Validate the document: ids, placements, `pivot_local` offsets, finite values, mesh and feature
   limits.
7. Resolve materials and banding against the catalogue; a missing material is a diagnostic, never a
   load failure ([document.md](document.md) §4–5).
8. Build the session: the document, its camera and light nodes, the built-in defaults for anything
   absent.
9. Build diagnostics and the scene.

Rules:

- a scene with no camera and no light loads normally and uses the built-in defaults;
- a camera or light node with an out-of-range parameter — a non-finite target, a zero field of view —
  loads with that parameter reset to the built-in default and a diagnostic; one bad lamp never makes
  the file unreadable;
- an unknown field inside `document` is a readable error, not a silent drop (`AGENTS.md` §4.5);
- unknown **top-level** sections of the envelope are preserved verbatim and written back unchanged,
  so an older build does not destroy data a newer build added.

## 6. Saving

- Writing is atomic: the new bytes go to `<name>.z3l.tmp` in the target directory, are flushed, and
  are renamed over `<name>.z3l`. A failure at any point leaves the previous file intact; the file is
  never truncated before the new content exists.
- Every baked mesh the document names is written as an asset named by the digest of its own bytes,
  and the document keeps only the name. Two nodes that carry one mesh write one entry; an asset no
  node names any more is not written.
- Only the container, the envelope and the document are written. Derived geometry is not recomputed
  into the file; `last_known_*` fallbacks are refreshed from the catalogue when a material resolves
  ([document.md](document.md) §8).
- Saving marks the session's saved content. The document is dirty when its user-visible content
  differs from that snapshot — the revision counter and the id allocator are ignored, so undoing back
  to the saved state clears the marker. Editing a viewport or a selection never makes it dirty.
- Save replaces the current file; Save As creates a new one and makes it current.
- Every failure — a missing directory, a permission, a full disk, a serialization error — reaches
  the user as a message with the path and the cause. No panic and no silent failure.

## 7. Versioning and migrations

**Before `1.0` the document has no past**
([0096](../decisions/0096-before-the-first-release-the-format-has-no-past.md)). A schema bump changes
the layout and deletes the old loader in the same change: there is no migration pass, no alias for a
field an earlier layout used and no golden file for an older schema. The tree carries none of them —
one loader, one golden, one error.

- Bump `document.schema` when the document layout changes; bump `format_version` when the envelope
  or the container framing changes; bump the container's `layout` when the header, the entry table
  or an asset's payload form changes.
- A `schema` that is not the current one — older or newer — is one readable error that names both
  numbers. It is never a partial load and never a second code path.
- The number is read before the body is parsed: the document is read into a value, the number is
  checked, and only then is the tree typed. Read afterwards, a body from an older layout fails
  inside the first field that moved — `missing field 'tool'` names neither the file's build nor its
  version — and every schema bump makes that answer worse. A body that carries the current number
  and is still broken answers with the field that is missing, because its layout is genuinely wrong.
- One golden file per current schema proves that the writer and the reader agree with each other. A
  schema move regenerates it and deletes the previous one; older goldens are not kept. It is a
  container, so the golden also proves the layout, the table and the asset of a shared mesh.
- The checked-in recipe fixtures under `app/tests/recipes/` are regenerated in the same way:
  `cargo test -p app --test scenarios -- --ignored regenerate_the_recipe_scenes`.
- Unknown top-level sections survive a load and save cycle, so a newer build's extra data is not
  destroyed by an older one.
- The version-by-version history of pre-release schemas is not documented and not kept; `git log`
  holds it.

## 8. The scene and an order

- The order program manages the order: number, customer, status, and its versions as numbered
  folders ([0032](../decisions/0032-an-order-keeps-its-versions-as-folders.md)). It opens and saves
  scene files like any other program.
- A version folder contains one or more scene files plus the files produced for that version. The
  scene file itself has no order fields, so it can be copied, archived or opened without the order
  program.
- A standalone scene — a hardware model or a plain 3D object — is the same file with no camera and
  no light nodes. There is no second format and no scene "kind" field.
- Templates are application settings, not file data: "New scene" and "New hardware object" differ in
  the objects they create, and the saved result is an ordinary scene file.
- If a file ever needs to point back at its order, the link belongs to the order's index or a
  sidecar, never to the scene.

## 9. Tests

At minimum:

- the golden file for the current schema loads and re-saves to the same bytes;
- a truncated container, a foreign file, an entry table that claims bytes the file does not hold and
  a name that is neither the envelope nor an asset are readable refusals;
- a mesh is one asset no matter how many nodes carry it, an asset the document does not name is not
  written, and a missing or altered asset is a refusal naming the digest;
- a mesh asset's bytes round-trip the mesh, and a payload that is cut short, carries another version
  or another magic, or has trailing bytes is a readable refusal;
- a round trip of a scene with a container, a panel, a geometry object, a camera and a light;
- an unknown top-level section survives a load and save cycle;
- an unknown field inside `document` is a readable error;
- a `format_version` newer than this build and a `schema` other than the current one — older or
  newer — are readable errors;
- a saved file contains no catalogue, no derived mesh, no diagnostic and no undo history;
- a failed write leaves the previous file intact;
- a scene with no camera and no light loads and renders with the built-in defaults;
- saving and loading twice produces the same document and the same diagnostics.

## 10. Open questions

- Autosave and crash recovery: how often, where the copy lives, and how a recovered file is offered.
- Whether the envelope gains a `generator` field with the application version, for bug reports.
- Whether an asset ever needs a form the container cannot hold — a compressed blob, a picture, a
  shared library — and if so, whether that is a new entry kind or a package beside the file.
