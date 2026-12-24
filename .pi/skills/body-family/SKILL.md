---
name: body-family
description: "Add or change a document body family — bent panel, profile linear member, plinth or a new K3-shaped entity — end to end across model, param, kernel, mesh cache, engine commands, UI creation control, wire, order export and import. Use when a new shape becomes document data, or when extending bent panels, furniture profiles or plinths."
license: MIT
compatibility: pi
metadata:
  audience: agents
  workflow: body-family
---

# A body family is one entity through every layer

## Execution contract — read before editing

1. Start with `project-knowledge`; read `AGENTS.md`, the matching map row, class and ADR. Treat code and schemas in the checkout as authority, not this skill's examples.
2. Decide whether this is a new document entity or an operation on an existing family. If unclear, stop and ask; do not create a new kind by default.
3. Trace one field end to end: model → param/kernel → mesh key → project/engine command → UI → wire/import/export. Do not skip a layer because a similar feature exists.
4. Before broad edits, implement the smallest model/kernel proof and run its focused test. Propagate only after it passes.
5. Never invent a field, limit, class, command id or path. Search the current registry/source and copy a neighbouring implementation only after confirming its semantics.
6. Finish with focused tests, `cargo xtask ci`, plan/map and changelog updates required by the repository. Report commands actually run and any unverified layer.

A body family is document data first and geometry second: the model owns the record and its
validation, `param` turns it into a mesh through the one kernel port, the mesh cache keys every field
that changes the shape, `engine` exposes one-command-per-edit undo, the interface creates and edits
it, and export/import speak the same entity. Never add a shape as baked geometry or as a UI-only
case. Read `AGENTS.md` §4 (golden rules), `plan/map.md` for the row and `docs/domain/classes.md` for
the class the shape plays.

## 1. Existing families to copy from

| Family | Entity | Model anchor | Geometry and commands | Class | ADR |
|---|---|---|---|---|---|
| Bent panel | `Panel` with optional `BentForm` (`bend`) | `crates/model/src/panel/bend.rs`, `crates/model/src/panel/mod.rs` | `crates/param/src/bend.rs` (`deform_bent_mesh`, a post-deform of the flat body); `panel.create` optional `bend`, `panel.bend.set`, `panel.bend.clear` | `10.16` | 0390; `docs/domain/panels.md` §6.2 |
| Furniture profile | `Geometry::Profile(ProfileMember)` | `crates/model/src/profile_member.rs` | `crates/param/src/profile_member.rs` (`build_profile_member_mesh` onto `kernel::sweep_mesh`); `object.profile.create`, `.guide.set`, `.section.set`, `.contour.set`, `.orientation.set`, `.ends.set` | `20.02`–`20.08` | 0349, 0353, 0354 |
| Plinth | a panel or a profile built together (`PlinthKind`) | `crates/model/src/plinth.rs`, `crates/model/src/project/plinth_cmds.rs` | no new body: `plinth_runs` measures contact lines, `object.plinth.create`, `object.plinth.type.set` | `20.02` | 0355 |

Do not invent a new node kind when the shape is an operation on an existing family (bent panel is a
`Panel` with a bend; a plinth is a panel or a profile). Do not copy a number or a limit from this
skill: read the model constants and re-measure on the current build.

## 2. Layer order and the decision to settle first

Before touching code, settle the record shape, its units, its class and how the mesh is derived; a
wrong record or a bad kernel assumption discards every later layer (AGENTS.md §1.5). Ask the owner
when the domain meaning is ambiguous (AGENTS.md §8); name what the tree measures now and the cost of
each shape.

1. **Model record and validation.** Put the record in its own module beside its neighbours
   (`crates/model/src/profile_member.rs`, `crates/model/src/plinth.rs`,
   `crates/model/src/panel/bend.rs`): lengths `Length` (micrometres), angles `Degrees`
   (millidegrees), no bare millimetres or floats, typed `thiserror` errors per refusal, `TryFrom`
   wire validation so a hostile file fails on load with a readable sentence. Register the class in
   `crates/model/src/class.rs` and `docs/domain/classes.md` if it is new. A scene schema change bumps
   the layout and deletes the old loader (ADR 0096); never keep a migration before `1.0`.
2. **Project mutation.** Add the mutation in `crates/model/src/project/` (for example
   `panel_cmds.rs` or `plinth_cmds.rs`): validate the whole candidate record against the document,
   then write once and return the new revision. Session dispatch owns the one undo entry.
3. **Param and kernel.** `crates/param/src/` compiles the record into a mesh or a kernel plan; keep
   one definition for viewport, mesh cache and export. Reuse the shared primitives — an extrusion,
   the sweep `kernel::sweep_mesh`, a boolean — rather than writing a second guide or tessellator
   (`crates/kernel/src/lib.rs` is the port; only `crates/kernel-truck/src/lib.rs` sees `truck`). Prove
   the actual evaluator in a narrow `param` test before wiring callers: measured box/volume with a
   real `TruckKernel` for kernel-backed bodies; analytic sweep/deform tests for those paths; kernel refusals are typed, never a panic or silent empty body. For a deformed body
   (bent panel), clip stations before mapping and cap station counts (`crates/param/src/bend.rs`).
4. **Mesh cache.** Add the payload and every shape-changing field to the cache key in
   `crates/mesh/src/lib.rs`: `PanelInputs::capture` for panel records (bend is already there),
   `Payload` and the equality match for object geometries (`Geometry::Profile`). Read the resolved
   inputs — thickness, band profile, cutter radius — through the same closures the evaluation uses;
   add a test that changes one field and rebuilds only that node.
5. **Engine commands and guide.** Add `crates/engine/src/<area>_cmds.rs` (or extend
   `crates/engine/src/panel_cmds/panel.rs`): typed params deriving `Serialize`, `Deserialize` and
   `JsonSchema`, `enabled` pure, `run` total, one revision and one undo entry, a named refusal for
   missing ids/materials/classes. Register the spec in `crates/engine/src/commands.rs` and export the
   params from `crates/engine/src/lib.rs`; update `crates/engine/src/guide.rs` when a caller must
   learn the convention. Keep `engine` free of `wgpu`/`egui`.
6. **UI creation and editing.** A new body ships with its creation control (AGENTS.md §1.3): a ribbon
   cell (`crates/ui/src/toolbars/spec.rs`, `crates/ui/src/editor/creation.rs` and `ribbon.rs`), an
   inventory row (`crates/ui/src/inventory.rs`, read `.pi/skills/place-capability/SKILL.md`) and an
   icon under `assets/icons/` when it is a ribbon cell. Editing lives on the ordinary card: panel
   card `crates/ui/src/panel_card.rs` for a panel feature (the bend section in Dimensions), object
   card `crates/ui/src/object_card.rs` and `crates/ui/src/plinth_row.rs` for a profile/plinth. Read
   `.pi/skills/ui-design/SKILL.md` and run its pre-flight and post-flight audit before and after; a
   gesture or preview also reads `.pi/skills/design-operation/SKILL.md`. The card dispatches by
   command id and draws refusals in the theme inks.
7. **Wire, query, export, import, docs.** Check `crates/engine/src/read.rs` and
   `crates/engine/src/inspect.rs` for query/diagnostic coverage, `crates/export/src/rows.rs` for the
   order-package row, and `crates/import/src/` when a K3 or Basis file carries the shape. Write the
   domain section (e.g. `docs/domain/panels.md` §6.2), the ADR in `docs/decisions/README.md` when the
   decision is not reversible, the `plan/map.md` row, and a CHANGELOG line if a person sees it. Run `cargo xtask kb --write` after registry/map/ADR additions.

## 3. K3-Mebel prior art (behaviour only)

Consult the checked-in corpus (`cargo xtask k3 --page "<title>"`; clean room AGENTS.md §4.6) and
cite the page in the task note; never copy wording, artwork or data:

- Bent panels: «Гнутые панели», «Параметры (закладка параметров мебельной панели)», «Привязки» —
  two forms, a wall (two straight runs and an arc) and a chord arc (chord and sagitta), with symmetry,
  concavity and bend axis. ADR 0390 records our shape.
- Profiles: «Профили», «Параметры профиля», «Параметры гнутого длинномера» — a section contour,
  its placement (mirror X/Y, turn, offset), a straight or quarter-arc bent guide with signed radius,
  end trims and cut planes. ADR 0349 and 0354 record our shape.
- Plinths: «Построение цоколя», «Параметры профильных длинномеров» — panel heights 100/120/150 mm
  or a plastic profile, along facade lower edges or free between two points, optionally bent with a
  radius. ADR 0355 records our shape.

## 4. Tests and gate

- **Model**: serde round-trip and wire refusal for every invalid field, unit limits, class row.
- **Param/kernel**: the actual evaluator (real kernel when used) with measured box/volume, a changed field changing the
  measure, an end cut/deform touching every vertex, and an invalid shape refused before allocation.
- **Mesh cache**: changing the new field rebuilds that node only; unchanged inputs reuse it.
- **Engine**: success changes only intended data; one revision and one undo entry; undo/redo
  restores the prior document; missing target and out-of-range values give readable errors.
- **UI**: a headless drawing test asserts the card row and create cell dispatch the command id and
  show refusals; run the ui-rules and interface audit.
- **Gate**: narrow `cargo clippy -p <crate> --all-targets` and crate tests before propagation, then
  `cargo xtask ci`; check `cargo xtask plan` when a row changed. Record the measured findings,
  decisions and K3 citations in `plan/notes/<ID>.md`.

## 5. Common mistakes

- Baking an imported or computed shape into a mesh node instead of adding the entity.
- Storing f32 millimetres in the record or using millidegrees as degrees.
- A second sweep or guide implementation beside `kernel::sweep_mesh`.
- Forgetting the mesh cache key, so an edit changes one field and the old mesh stays.
- A create command with an `Api`-only inventory row or no creation control.
- Adding an ADR/domain row without updating the map, or updating the map with a dead path.
