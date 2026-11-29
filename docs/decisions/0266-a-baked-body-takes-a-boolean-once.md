# 0266. A baked body takes a boolean once, and the result is the body

- Status: Accepted; governs `crates/param/src/solve.rs`, `object.boolean.set`, the armed boolean and
  the shell's kernel service
- Date: 2026-11-28

## Context

The owner's rule for M7 is a pair: a boolean is **forbidden over a panel** — a board is an outline,
banding and machining, not a solid — and **allowed over a primitive and a mesh alike**, because an
imported hinge is the application's own body and not a foreign attachment. The tree said otherwise:

- `is_solid_body` in `crates/engine/src/object_cmds.rs` and `is_body` in
  `crates/ui/src/editor/boolean.rs` accepted `Constructive` and `Primitive` only, so pressing
  Subtract on an imported hinge wrote nothing, and a hinge picked as the cutter left the arm waiting
  for a body that would never be picked.
- The kernel port could build a body only by extruding a `Profile` or by walking a plan, and a mesh
  has no feature list to walk. Nothing in the tree could put a triangle surface into a boolean.
- The kernel is a stateful engine the shell owns. A `Project` cannot carry it, so a command could
  not apply an operation without a service being handed to it — the shape the session already uses
  for the contact adapter (ADR 0179).

A baked body also has no place to keep a step. A drawn body appends to its feature list and a
primitive appends to its step list (ADR 0197, ADR 0208); a mesh is a payload, and its asset is
document data written into the scene container (ADR 0262, ADR 0263).

## Decision

**A baked mesh is a body, and a boolean against it is applied once — the result becomes the body.**

- **The three gates agree on what a body is.** `is_solid_body`, `is_body` and `ToolBody` accept a
  drawn body, a primitive and a baked mesh. A panel is refused by all three, and the refusal is a
  sentence that names bodies and meshes rather than a cell that appears to work. The arm's own
  sentence names the three kinds for the same reason.
- **On the target side the operation is evaluated once.** `object.boolean.set` asks the session's
  kernel service for the result and `Project::replace_mesh_body` stores it as a new `MeshAsset` in
  one revision, with the cutter spent in that same revision — so the cut is one undo entry, exactly
  as a step on a drawn body is. The document keeps the baked payload and **no history**: a scene
  reopened by another build holds the cut body and nothing to replay, and no schema number moves.
  Copy on write is what `MeshAsset` already means, so a second node that shared the mesh keeps the
  one it had.
- **On the tool side a mesh is frozen into the step.** `BooleanTool`'s body gains a
  `ToolBody::Mesh` variant, so a mesh cuts a drawn body, a primitive or another mesh, and the step
  names the shape as it was rather than the node that held it (ADR 0197).
- **The kernel is a service the session holds, not a value the document carries.** `param` gains
  `MeshBoolean` — the same shape as the contact adapter: installed once by the shell, `Send + Sync`,
  answering through `&self`. `NoMeshBoolean` is the default and refuses in a sentence, so a headless
  session or a client without a kernel reports why nothing happened instead of storing an empty
  body. The shell installs the engine-backed one in `app/src/mesh_boolean.rs`.
- **No new method on the kernel port.** The Shape that framed this task proposed
  `Kernel::body_from_mesh`; the tree already had the door it needed. `PlanBuilder::mesh` takes a
  `MeshBody`, and `param::primitive::mesh_body` is the one place that turns the document's polygons
  into the kernel's triangles in millimetres — it was written for primitives with a step and it is
  the same conversion. A second entry to the same body would have been a method with one caller.
- **The result is stored at ten micrometres.** `RESULT_DEFLECTION_MM` is finer than the frame's
  display deflection because the result is geometry a person keeps: a body stored from the display's
  tolerance would carry that error into every later boolean.
- **A shell still open after the weld is a typed refusal.** The reader welds a facet soup under the
  workspace's *File import* tolerance and reports how many corners it joined; when the shell is
  still open the kernel refuses and names the count of open edges. A body that silently became
  nothing is worse than a rule that says why nothing was done.

## Consequences

- A supplier's hinge imports, is cut by a drawn body and cuts one, and each operation is one undo
  entry. A panel stands beside it, untouched, whatever is pressed.
- A cut body has **no parameter to edit and nothing to remove**: `object.boolean.remove` has no step
  to name on it, the card shows no step row for it, and the only way back is undo or an earlier
  save. That is the price of storing the result rather than a history, and it is the same state a
  collapsed body is already in (ADR 0037).
- The step list the task's Shape placed in the session was **not built**. Undo and redo are the
  document's and already take one cut back at a time, and the preview computes its body live through
  the same service, so a session-side list would have been a second copy of the truth with no
  reader — the card draws steps from the geometry and a mesh has none. A readout of what a cut body
  once was needs the list and a place to draw it; that is a decision of its own, not a clause of
  this one.
- Repeated cuts cost storage, not accuracy: each result is a new asset, and the previous one leaves
  with the undo entry as it always does.
- Nothing derives per frame: the cut body is document data, so the evaluation cache and the frame
  path never see it (ADR 0265).
- The command needs the shell's kernel. A session without one refuses in words, and the agent's
  channel reaches the same door because the shell installs the same service (`mcp` owns no kernel).
- A future exporter that wants a cut mesh's history has to read it from the scene's undo log or
  re-derive it; storing a history for a mesh would be a new payload and a new decision.

## Related

- [0197](0197-a-body-boolean-is-a-step-that-names-its-tool.md) — the step a drawn body keeps, and
  the tool a step freezes.
- [0208](0208-a-primitive-is-a-body-a-boolean-cuts.md) — the primitive's own step list.
- [0264](0264-an-imported-model-is-baked-at-the-door.md) — the door a mesh comes through.
- [0263](0263-a-mesh-is-an-asset-the-scene-names.md) — the asset a cut result becomes.
- [0179](0179-the-contact-port-lives-with-the-geometry-foundation.md) — the service shape the
  kernel borrows here.
- [0037](0037-a-geometry-object-is-a-mesh-or-a-feature-history.md) — a baked mesh is document data,
  and a collapse loses the history the same way.
