# 0381. An array is a container with a typed record and real members

- Status: Superseded by 0424 for the container decision; record and member rules remain history
- Date: 2026-12-21

## Context

`node.duplicate` makes one independent copy at a time and has no count, spacing, direction or link
mode. The owner asked for a parametric array of chairs, lamps, shelves and panels: a count and pitch
per axis, either independent copies or members that follow a source edit, with a live card, validated
limits, one undo entry and a bake that materialises the members.

The document has one container kind (`crates/model/src/container.rs`) and real nodes are what the
frame walk, picking, bounds, the tree, the order package and undo already read. A derived-only array
would have to grow a second expansion in every one of those consumers and would leave its members
without ids; a new node kind would touch every exhaustive `Node` match for behaviour that is a group.

## Decision

- **Controller and record.** An array is an ordinary container carrying one validated `ArrayRecord`
  (`crates/model/src/array.rs`) in the reserved system property `array`: the source id, counts on the
  controller's `x/y/z` axes, spacing `[Length; 3]`, `copies | linked` mode and a snapshot of the
  source node as it stood when the members were last synchronised. The controller takes the source's
  placement and the source child stands at identity, so the controller's frame is the array's
  direction frame. Its children are the source followed by the repeated members in grid order (`x`
  fastest, then `y`, then `z`); those are ordinary nodes, so render, pick, bounds, the scene tree and
  undo need no second walk (N48).
- **Limits.** Counts are `[u32; 3]`, each at least one; their checked product is at most
  `MAX_ARRAY_MEMBERS = 512` before any id or node is allocated. Spacing components are signed
  `Length` values within `MAX_ARRAY_SPACING` (the 1 km scene bound), and a member placement past the
  placement bound is refused before the tree moves. A source that is the root, an array controller or
  inside an array is refused; a refused operation consumes no id and moves no revision.
- **Commands.** `node.array.create` wraps a node, `node.array.set` edits counts, spacing and mode in
  one revision and one undo entry, and `node.array.bake` removes the controller and leaves its source
  and members as ordinary siblings without changing their world placements. A copies-mode edit keeps
  each existing member's own content and name and only moves it to its new grid point; new members are
  cloned from the source and extras are removed. Switching to linked mode refreshes every member.
- **Linked members.** `Project::sync_arrays` runs after each command in `Session` without bumping the
  revision: when a linked array's source node differs from its stored snapshot, the members are
  re-cloned from the source (preserving each member id, name and placement) and the snapshot is
  updated in the same revision and undo entry. Copies-mode arrays skip that sync, so a source edit
  never reaches them.
- **Interface (amended by U222).** The interface moved from the placement card to the standalone
  Array tool (Model tab ribbon cell `model.arrays.array`, `crates/ui/src/editor/array.rs` and the
  tool card/inspector `ToolView`); the commands, record and defaults below are unchanged. The
  original description is kept: the Array section of the placement card draws
  *Create array* on a non-root node outside an array — defaults 2 × 1 × 1 with the source's local
  extents as pitch, 100 mm where an extent is empty — and, on a controller, Counts X/Y/Z, Spacing X/Y/Z,
  a visible Copies / Linked choice and *Bake array*. Fields are the shared `Scrub` with a live commit
  in one edit scope; creating selects the controller. The three commands have inventory rows
  (`node.array.create` on Card and Palette, `node.array.set` and `node.array.bake` on Card); no new
  context-menu row, key or icon is added, because creation is the node's own card action and a more
  crowded menu would not replace a trip.
- **Storage.** The record lives in the generic typed-property bag, so no serialized tree layout
  changes and `Project::CURRENT_SCHEMA_VERSION` stays 59; the `array` key is validated on every write
  and load, and a copied controller remaps the record's source id to its copied source.

## Consequences

- A maker builds a 2 × 3 array of a chair or a row of shelves from the placement card or the palette,
  edits counts and spacing live, switches copies to linked without a second feature, and bakes the
  result into ordinary nodes; one undo restores every step.
- The frame draws and picks every member as a real node, and the array's bounds are the union of its
  children without a special case.
- The controller's record duplicates the source once as its sync snapshot while linked arrays exist;
  that is the price of detecting a real source edit without rewriting members on every unrelated
  command, and baking drops it with the controller.
- An array controller owns its children; adding an unrelated child inside it (the container card's
  *Add child* arm) makes that node a member on the next edit. The tree still shows the controller as
  an ordinary group until it is baked.
