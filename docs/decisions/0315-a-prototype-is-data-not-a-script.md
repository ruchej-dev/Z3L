# 0315. A prototype is data, not a script

- Status: Accepted; governs `docs/domain/prototypes.md`, the reserved node keys `compartment`,
  `prototype.kind` and `manual` (Q1, ADR 0034), and the `Q` prototype tasks
- Date: 2026-12-17

## Context

The owner's question: a furniture maker must be able to add a prototype, choose a type, get a piece
with default sizes, open its card, change the numbers and see the piece rebuild — and author new
prototypes without programming. k3 does this with a Python script per prototype; the owner rejected
the script, and `AGENTS.md` §2 forbids a scripting runtime in Z3L. `docs/domain/prototypes.md` holds
the design conversation of 2026-11-17: §15–§17 record the owner's confirmed corrections, §18 the
task seeds. This record states what was accepted so a task may cite it.

ADR 0215 rejected hardcoded constructions and made a construction a sequence of commands a caller
composes; the prototype is the data path a workshop authors without a code change, and recording a
prototype reference on the nodes it built was left to this work.

## Decision

- **A prototype is data in three layers** — construction (parts and what they sit on), a typed
  parameter card, and a closed rule vocabulary (parameters, derived values over named values, void
  fills, repeat rows, slots with alternatives, conditions, decision tables, checks). No script, no
  free text, no I/O, no runtime: the engine expands the record into commands, and the document keeps
  only the materialised nodes plus `prototype.id`, `prototype.version` and `prototype.parameters`.
- **Three kinds, named on the instance.** `case` builds the case planes, sections and front layout;
  `fitout` fills one section; `assembly` is a reusable sub-assembly — a drawer, a door, a basket.
  The reserved `prototype.kind` key stores the one word on the node, so a tree badge, a card group
  and a command read the role while the prototype library is missing; a missing library is a
  warning, never a load failure. The interface calls an assembly «Узел».
- **A section (секция) is a stored compartment with an authored frame.** The `compartment` flag
  marks a container; its frame is written by the parent's rebuild from the named planes and the
  split, never measured from its own content, and its children are relative to it
  (`product ∘ section ∘ child`). A niche stays the derived, measured void (ADR 0099, 0106); a
  section is not a class.
- **A prototype instance is closed.** No part inside it is hand-placed. To edit by hand the maker
  dissolves it: `prototype.dissolve { target, scope }`, one command, one revision, one undo entry,
  ids kept. The targets are `sections`, `assemblies` and `nothing`; the scopes are the whole product
  and this node. A released level keeps its container and frame, loses the prototype reference and
  is frozen — the parent's rebuild skips it and reports a mismatch as a diagnostic. A node frozen
  this way carries the reserved `manual` flag; a released section whose children are all released
  sections collapses into its parent.
- **The case is a skeleton of named planes plus one variant per slot.** A variant moves the planes
  it declares and adds or removes its own parts; it never edits another variant's parts. The plane
  and slot vocabulary is code with a test; the variants are data, shipped as `case` prototypes.
  Built-in and user prototypes share one JSON format with a version; a built-in is read-only and is
  duplicated into the user's library before editing; a job pins the versions it used.
- **One card for the product, with a selector**, generated from the parameter list and grouped by
  the prototype's parameter tree; picking a section jumps to its group. The back is a type *and* a
  material (the type decides the construction and the thickness range, the catalogue material
  supplies the stock); the load-bearing bottom and the plinth are two slots. A command reads its
  defaults from the workshop standards.
- **A node stores the three facts this needs**: `compartment` (a boolean), `prototype.kind` (one of
  `case`, `fitout`, `assembly`) and `manual` (a boolean), validated by type on write and on load and
  kept out of the order package's property table (Q1). A scene opens without the prototype library.
- **The headless channel is the verification path**: the command channel, `z3l run` and `z3l query`
  check a prototype's result numerically. The assistant chooses a prototype and fills its card; it
  never writes coordinates or a scene file.

## Consequences

- `docs/domain/prototypes.md` is the specification under this record. The four decisions §11 still
  names — where the workshop standards live, the formula surface, the split's threshold and child
  naming, and whether a fit-out's minimum width may steer the split — remain open in
  `plan/questions.md`.
- `PROJECT.md`'s "user scripts" wording is superseded: a prototype is a record, and a real script
  language would need its own decision.
- The prototype format (`§18` seed S7) and the mechanism tasks wait on the formula surface and the
  standards' home; the drawer and door constructions wait on the hardware mechanisms (ADR 0260) and
  are recorded prototypes, not classes (ADR 0268).
- A construction is not hardcoded (ADR 0215): a shop's own carcass is data, not a function.

## Related

- [0034](0034-nodes-carry-typed-properties.md) — typed node properties and the reserved prototype
  keys.
- [0094](0094-a-class-registry-gives-the-machine-its-semantics.md) — classes carry the traits; a
  section and a prototype are not classes.
- [0097](0097-a-product-is-a-container-with-an-authored-envelope.md) — the product and its envelope.
- [0099](0099-a-niche-is-the-space-a-frame-reserves.md),
  [0106](0106-a-niche-is-a-convex-cell-of-wall-planes.md) — the niche stays derived.
- [0215](0215-the-domain-is-taught-and-a-construction-is-composed.md) — a construction is composed,
  never hardcoded; the prototype reference was left to this work.
- [0260](0260-a-placement-rule-is-a-closed-table-with-declared-results.md) — a mechanism is a table
  the prototype reads its numbers from.
- [0268](0268-the-domain-is-primary-and-the-catalogue-conforms-to-it.md) — a construction its
  hardware dictates is a prototype, not a class.
- `docs/domain/prototypes.md` — the specification and §18's seeds.
- `plan/questions.md` — the four decisions still open.
