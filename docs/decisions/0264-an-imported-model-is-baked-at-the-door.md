# 0264. An imported model is baked at the door, in the document's units and its up axis

- Status: Accepted; governs `crates/import`, `object.mesh.create` and the shell's *Import model…* row
- Date: 2026-11-28

## Context

A supplier ships a hinge as a triangle model — an STL from the factory's CAD, a binary glTF from a
designer's viewer — and a part document has to carry it as one object so a door can show the hinge
it is built with (ADR 0149). Nothing in the tree could read one, and the two formats disagree with
the document about everything a number means:

- **the unit.** An STL is written in millimetres by the workshop's convention, and the format has no
  field to say so; a glTF is metres by specification.
- **the up axis.** glTF is Y-up; the document is Z-up, and a panel's frame is its own.
- **the placement.** A glTF places a mesh by its node's transform — a matrix, or a translation, a
  rotation and a scale — and it may draw one mesh from several nodes.
- **the shape.** An STL is a soup of independent triangles; a glTF may draw points, lines, strips and
  fans, and its vertices may be shared through an index buffer or not.

A reader that left any of these to its callers would spread one conversion across the shell, the
command and every later reader, and would make the *same file* mean two sizes depending on where it
was opened.

## Decision

**The import is a door, and what comes through it is the document's own mesh in the document's own
numbers.**

- **Units are converted once, at the reader, and the result is micrometres.** An STL vertex is read
  as an `f32` — the width a binary facet stores — and converted to micrometres; a glTF vertex is an
  `f32` of metres converted the same way. An ASCII STL and a binary STL of one model therefore
  produce one mesh, byte for byte, which is what makes a supplier's two exports one hinge.
- **The up axis is turned once.** A glTF point `(x, y, z)` becomes `(x, -z, y)`: the file's own `+Y`
  becomes the document's `+Z`, its `+Z` becomes `-Y`, and the handedness is kept, so an imported
  hinge stands the way a panel does and its front faces `+Y`.
- **The file's graph is baked, not kept.** A node's world transform is applied to the vertices it
  draws, and one node that draws a mesh becomes one object in the scene. Two nodes that draw one
  glTF mesh become two objects with their own vertices, because the document's placement is the
  object's and not the file's graph; the copy is what `model::MeshAsset`'s copy-on-write identity
  already means (ADR 0263).
- **Only triangles become a body.** A primitive that draws points, lines, a strip or a fan is a
  refusal naming the mode, never a silently half-drawn model: a body is a surface, and half of one is
  a lie about what the file holds.
- **The document never keeps a path.** A reader turns bytes into `model::Mesh`; the file's own
  location is gone the moment it is read. The shell reads the bytes and hands them over, the scene
  stores the mesh as an asset inside its container (ADR 0262, ADR 0263), and a copied scene carries
  its hinges.
- **A hostile file is a sentence.** Every count is checked against the file's own length before a
  vector is allocated, every coordinate is bounded by the document's own drawing ceiling, the node
  graph is depth- and cycle-guarded, and a buffer the file keeps outside itself is refused by its
  own address.

## Consequences

- A hinge authored once is imported once and stored once: twenty doors that place it share one
  asset, and the scene writers, the order package and the render read an ordinary mesh object.
- The import is one `object.mesh.create` per mesh in **one edit scope**, so a `.glb` of a hinge's
  three parts is one undo entry rather than three.
- The units are a decision the file cannot make for itself: a model exported in centimetres, or a
  glTF whose author meant millimetres, arrives at the wrong size. Both are visible the moment the
  object appears, and undo takes the import back; a per-import scale factor would need a number in
  the interface with no source of truth — that is the shape to design when a real file needs it.
- A `.glb` that keeps its geometry in a `.bin` beside it is refused, because a scene owns its
  assets. Re-exporting it as one file is the supplier's step, and the refusal says so by naming the
  address it would have had to read.
- Re-reading the same file twice makes two objects with one shared asset: identity is the bytes, so
  the second import costs no storage.
- A future format — OBJ, 3MF, a STEP solid — is another reader behind the same door and the same
  command, or another decision if it needs a different payload.

## Related

- [0262](0262-a-scene-is-one-container-file.md) — the container an imported mesh is stored in.
- [0263](0263-a-mesh-is-an-asset-the-scene-names.md) — the asset the import becomes, and why a
  second shape is a copy.
- [0149](0149-a-catalogue-part-is-a-document-and-the-scene-holds-an-instance.md) — the part
  document a hinge is meant to be authored in.
- [0003](0003-length-is-integer-micrometres.md) — the unit the conversion lands in.
