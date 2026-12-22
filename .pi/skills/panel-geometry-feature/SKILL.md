---
name: panel-geometry-feature
description: "Add or change a kernel-backed panel geometry feature in Z3L end to end: model record and validation, project and engine commands with undo, param cutter plan, mesh cache inputs, UI card, docs and tests. Includes the measured TruckKernel envelope of safe booleans, contour/ring limits and the evidence-first rule. Use when adding a panel feature (profile, bevel, cutout, groove, bow, corner), fixing a geometry refusal or wiring a panel card row."
license: MIT
compatibility: pi
metadata:
  audience: agents
  workflow: panel-geometry-feature
---

# A panel feature is a derivation through every layer

## Execution contract — read before changing geometry

1. Read `project-knowledge`, the current panel model, command registry, map row and relevant ADR. This skill's paths and limits may drift.
2. Define the feature's target, units, conflicts and refusal behavior before coding. If the shop meaning is ambiguous, ask the owner and leave the tree unchanged.
3. Prove the smallest kernel/param case with a real kernel before wiring project, cache, command and UI layers.
4. Add every shape-changing input to the cache key; test both changed-field rebuild and unchanged reuse.
5. Validate success, invalid input, undo/redo, export/wire and visible UI behavior. Do not mark a feature complete from a mesh screenshot alone.

A panel geometry feature travels one way: `model` stores and validates the record, `param` compiles
it into a cutter/solid plan, `mesh` caches by the record's inputs, `engine` dispatches one undo
entry, `ui` edits it, and the order/wire layers carry it. Skipping a layer leaves a field that
loads without rendering or a card that writes a record the kernel cannot build.

## 1. Order the work by the cost of being wrong

Before touching any file, settle the shape that, if wrong, discards everything after it: the record
type and its validation rules, the target reference, the units, and the kernel envelope. Verify
that decision with the cheapest gate available — a small kernel/param test using a real
`TruckKernel` — **before** propagating it to project commands, mesh cache, engine, UI and docs
(AGENTS.md §1.5: one compile before propagation).

Ask the owner instead of guessing when the semantics are ambiguous: what a feature means on a
banded edge, a contour ring, a cutout target, a partial span; whether a new field is needed.
Name what the code measures today, offer two or three shapes with their cost, and leave the tree
untouched until the answer arrives (AGENTS.md §8).

## 2. The pipeline, in layer order

1. **Model record and validation** — `crates/model/src/panel_features.rs` (types such as
   `EdgeProfile`, `ProfileTarget`, radii/shift/offset/length/finish; `EdgeRef` in `crates/model/src/panel/machining.rs`) and
   `crates/model/src/panel/mod.rs` (`validate_profiles` / `validate_bevels`, conflicts with banding
   or bevels, target existence, spans, counts). Read the current constants (`MAX_PANEL_PROFILES`,
   radius limits) instead of trusting a remembered number; add typed errors per refusal.
   `crates/model/src/panel/contour.rs` carries what a rectangle-to-contour conversion bakes.
2. **Project mutation** — `crates/model/src/project/panel_cmds.rs` holds the document mutation
   that returns the new revision; the record-level rules stay in the model.
3. **Param cutter plan** — `crates/param/src/machining.rs` compiles each operation into
   `OpEffect`s; `crates/param/src/solid.rs` builds `PlanStep::new(BooleanOp, tool)` (Difference/Union); `crates/param/src/lib.rs`
   owns the panel body (profile mesh builders, booleans, cutout tools). The panel cache's hole
   inputs and profile inputs must include every new field.
4. **Mesh cache inputs** — `crates/mesh/src/lib.rs`: the panel cache key must compare the new
   record field, so changing a radius/span rebuilds only that panel; add a cache test that changes
   it and asserts a rebuild.
5. **Engine command and validation** — `crates/engine/src/panel_cmds/panel.rs` registers the
   stable command id, parameters, `enabled` check and `run`; one command is one revision and one
   undo entry (e.g. a profile set also trims the edge banding record on that source in the same
   revision). Add inventory rows and `crates/engine/src/guide.rs` text where a caller reads it.
6. **UI card** — `crates/ui/src/panel_card.rs` draws the rows and dispatches the command by id;
   `crates/ui/src/inventory.rs` keeps the capability inventory. Read `.pi/skills/ui-design/SKILL.md`,
   `.pi/skills/place-capability/SKILL.md` and (for a gesture or preview) `.pi/skills/design-operation/SKILL.md`
   before editing, and run the pre-flight and post-flight audit in
   `.pi/skills/ui-design/references/audit.md` around the card change.
7. **Wire, export, import, docs, tests** — scene wire and validation in model/project, the order
   package table when the field is a cut-list fact (see `.pi/skills/workshop-output/SKILL.md`), the K3 operation parser when an import carries
   it, `docs/domain/panels.md`, an ADR in `docs/decisions/README.md` when the decision is not
   reversible, `plan/map.md`, `CHANGELOG.md`.

## 3. The kernel envelope: measure before promising

The geometry kernel is `truck` behind `crates/kernel/src/lib.rs` and `crates/kernel-truck/src/lib.rs`.
A shape the kernel refuses can pass model validation but must fail the geometry check in the default
`run --dry-run` (do not use `--no-check` to force it); every new cutter must be proved with a **real** `TruckKernel` body and a
measured volume (`kernel.measure(...).volume`) in a narrow test before the pipeline is wired.

Measured in N38 (`plan/notes/N38.md`; re-measure on the current build because later tasks changed
the path — X159 moved plain rectangles to an analytic mesh, N39 expanded the record, N40 accepted
contour rings):

- A **concave spandrel profile** was refused as a non-simple wire; **convex tangent prisms subtracted
  cleanly**. Prefer convex, overshot tools over exact-fit concave cutters.
- **Coplanar faces** and **overlapping adjacent cuts** are the common failure: overshoot a cutter past
  the face it cuts, avoid sharing a plane with the body, and test adjacent edges/features explicitly.
- One/two tangent prisms worked on a rectangle; **3–4 adjacent tangent prisms failed**
  (`shell is not oriented and closed`), and multiple profiles failed when corner cutters overlapped.
  N38's safe envelope was two tangents on at most two non-adjacent rectangle edges; X159/N40 later
  replaced that path with the analytic profile mesh (16 quarter-arc chords per edge) and accepted
  adjacent edges and rings. Treat the envelope as measured fact, not a permanent promise.
- A **contour ring** failed for every tested ring segment in N38 and the profile was refused before
  evaluation; N40 later proved a whole-contour ring roundover with a measured rim volume. Do not
  revive or bury a refusal without a fresh kernel test.
- A **cutout/insert profile target** can be recorded, validated and exported but is refused by name
  at evaluation (`ProfileTargetUnsupported`) until a kernel/mesh path carries it — keep the refusal
  typed and tested rather than silently dropping geometry.
- **Loaded files are hostile**: validate radius bounds, count limits, spans and target existence
  before allocating or building; guard division by zero, NaN/inf and over-deep contours; a file that
  names an impossible shape is a readable error, never a panic or a blank panel.

`references/kernel-envelope.md` lists the N38 measurements and the checks to rerun.

## 4. Tests and checks

- **Model**: round-trip, units, every typed refusal (too large radius, band on a profiled edge,
  bevel conflict, missing target, partial whole-contour overlap), and count bounds.
- **Param/kernel**: a real `TruckKernel` body builds and its volume matches an analytic estimate;
  a changed radius changes the volume; band trim removes the band body on that edge and keeps the
  others; a profiled panel still takes a cutout step through the kernel.
- **Normal-width and boundary shapes**: rectangle, contour ring, bowed/shaped outline, partial span,
  adjacent edges — the failures in N38 came from only testing the easy rectangle.
- **Mesh cache**: changing the record field rebuilds that panel and nothing else; unchanged inputs
  reuse the cached mesh.
- **Decor**: side/end faces of a profile/curved face map the picture continuously (no one-line
  smear); the test uses a striped or portrait decor and checks the frame UV (see
  `crates/scene/src/decor.rs`).
- **Engine**: one command is one revision and one undo entry; undo/redo restores both the feature
  and any trimmed banding record.
- **UI**: a drawing test asserts the row dispatches the command id and shows the refusal sentence.
- **Gate**: `cargo clippy -p <crate> --all-targets` and the crate tests before propagation, then
  `cargo xtask ci` and `cargo xtask plan` when the task closes.

## 5. Common mistakes

- Wiring UI before the kernel test proved the shape.
- Leaving the new field out of the mesh cache inputs (stale mesh after an edit).
- Copying a limit or a safe-envelope number from a note instead of reading the model constant and
  re-measuring on this build.
- Refusing a shape in the model without a test, or accepting one the kernel refuses only at render.
- Updating `docs/domain/panels.md` without the ADR, or the ADR without `plan/map.md` and CHANGELOG.
