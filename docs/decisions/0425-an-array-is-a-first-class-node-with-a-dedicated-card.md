# 0425. An array is a first-class node with a dedicated card

- Status: Accepted; supersedes 0381's container decision and U222's tool-only editing; amends 0392's controller wording
- Date: 2026-12-25

## Context

ADR 0381 made a parametric array a plain container carrying an `array` system property, and U222
moved every setting into the standalone Array tool. A person could not tell an array from a group in
the tree or inspector, could not edit its counts or spacing outside the armed tool, and dissolved it
with a *Bake array* action. The owner asked for a first-class array object with parameters always
visible and editable and a *Convert to objects* action; the object must still draw, pick, bound,
export and undo as real member nodes.

## Decision

- **Own node kind.** `Node::Array(ArrayNode)` (`crates/model/src/array.rs`) is the array's own node
  kind. `ArrayNode` wraps the inner `Container` that carries identity, placement, pivot, properties
  and the real children (the source followed by the repeated members) plus the typed `ArrayRecord`
  (source, counts, spacing, copies/linked mode, source snapshot) as its own field rather than a
  property. The serialized tree writes `{"array": {"container": …, "record": …}}`, so the schema
  moves to 65 (Y96 independently moved it to 64 for light settings; both land together in one
  current schema); the old loader and the `array` property validation are deleted (ADR 0096) and the
  golden and checked-in recipe scenes are regenerated.
- **Members stay real nodes.** The source and members remain children of the array's inner container
  so the frame walk, picking, bounds, diagnostics, export and undo keep reading ordinary nodes. The
  linked geometry-instance contract of ADR 0392 is unchanged, with `scene_build` resolving the
  controller from `Node::Array`.
- **Always-editable card.** `crates/ui/src/array_card.rs` is the array's own inspector card: source
  identity, Count X/Y/Z, Spacing X/Y/Z and Copies/Linked through shared `Scrub` fields in one edit
  scope per gesture (`node.array.set`, one undo entry each). The scene tree draws the array as one
  `Array` row with its own badge and does not list its internal source/members as ordinary group
  children; the inspector header names the kind `Array` with the array glyph. The standalone Array
  tool keeps creating arrays and can still edit/convert an armed array.
- **Convert to objects.** `node.array.bake` is replaced by `node.array.convert_to_objects` (label
  *Convert to objects*): it flattens the array node into its ordinary members at unchanged world
  placements and drops the record; one undo restores the array object. `node.ungroup` does not treat
  an array as an ordinary group.
- **Queries and inventory.** `StructuralKind::Array` (`array`) names the kind in reports and tree
  filters; inventory rows `node.array.set` and `node.array.convert_to_objects` carry card and tool
  card places over `ActsOn::Array`; the array creation row keeps ribbon, tool card and palette.
- **No new context-menu row.** Settings and conversion live on the array card, so the node menu's
  exact sets are unchanged.

## Consequences

- An array is edited from its own card whenever selected; counts, spacing and mode update the members
  in one revision and undo entry per gesture, copies and linked semantics are unchanged.
- Source files from schema 64 and earlier no longer open; the golden, recipe scenes and fixtures are
  written at schema 65 with an array node carrying its record and children beside the light
  settings Y96 added.
- The inner-container wrapper duplicates the container's accessors in `Node`; tree walks accept the
  array as a container-like parent while the interface presents it as its own leaf-like object.
