# 0291. An imported body's history is one command, and its steps are frozen values

- Status: Accepted; adds `object.constructive.create` and governs what a reader of another program's
  file may put in the document. It follows [0197](0197-a-boolean-step-freezes-its-cutter.md), which
  made a step a value, and [0262](0262-a-scene-is-one-container-file.md)/[0263](0263-a-mesh-is-an-asset-the-scene-names.md),
  which store a supplier's triangles as one asset
- Date: 2026-12-16

## Context

A Basis hardware document states its fitting as a constructive tree: an extrusion per profile and a
`1004` step per operation, each step naming the shape it cuts with (I5, `docs/domain/basis-file.md`).
The document already had the payload for that history — `Constructive` is a path, its holes and an
ordered list of `Feature`s, and a `Feature::Boolean` carries the cutter as a `ToolBody` value — but
no command stored one.

`object.extrude.create` takes a contour and one height, so it loses a profile's holes;
`object.boolean.set` names the cutter by **node id** and, unless the cutter is marked a tool, spends
that node. A file states no cutter node: the second operand of a step is a shape at a placement, and
creating it only to spend it would put a node in the tree for a moment, need a second command per
step, and leave the result dependent on the order of dispatches rather than on the plan.

## Decision

**One command stores a whole history from a payload: `object.constructive.create`.**

- Its parameters are plain typed values, not a serialized `model` payload: the outer ring, the holes,
  the extrusion height, and per step the operation, the cutter's name, its placement and either a
  swept profile or a baked mesh. That is the shape `object.mesh.create` already has for a supplier's
  triangles, so no parameter struct has to publish a document type and every field is in the schema a
  caller reads.
- The command builds the body with the document's own validation — `Constructive::extrude_profile`,
  `push_boolean` and the extrusion-cap check — so a payload a drawing could not produce is refused by
  the same rules, and it creates one object in one revision.
- **The steps are frozen, never referenced.** A step's cutter is a value: the import creates no node
  for it, no node is spent, and a later edit to any other object changes nothing (0197).
- The command is reachable through the API alone, the way the mesh create beside it is: a file
  operation is the shell's, and no surface builds a history the file already froze.

## Consequences

- A reader plans the whole file before the first node exists and the shell applies one command per
  object, so a `.f3d` fitting is one body, one undo entry and one name.
- A shape `Constructive` cannot state is refused and named rather than approximated: a tree whose
  left spine starts from a revolution, and a profile of several disjoint pieces. A `2002` revolution
  a step *cuts with* is baked to a mesh, since the document has no revolution feature, and the report
  says so.
- A maker who wants to edit a revolution's profile, or to hold a body of several pieces, needs a
  feature the document does not have; that is a new task and a new decision, not a second command.
