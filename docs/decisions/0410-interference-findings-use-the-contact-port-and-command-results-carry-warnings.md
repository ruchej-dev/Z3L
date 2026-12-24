# 0410. Interference findings use the contact/shape port and command results carry warnings

- Status: Accepted. Supersedes ADR 0162's refusal of `node.placement.set` and
  `node.placement.set_many` on an overlap and amends ADR 0191's finding set.
- Date: 2026-12-23

## Context

A workshop needs one geometric check across panels, bodies, hardware and fasteners: a panel that
overlaps another panel, a hinge body inside an unmachined panel, or two fasteners at the same place.
The tree already has a contact port (`geom::contact` with `contact-parry`) and a shape provider that
builds a panel's true body through the kernel, but the inspector reported only a box-level pair of
product parts and `node.placement.set`/`set_many` refused an overlap outright. The owner asked for
manual placement, resize, create and insertion to land with non-blocking warnings that name the
objects and their location, visible to the UI, CLI and MCP assistant, while structurally invalid
operations still refuse. The owner accepted the defaults of U248 Q1-Q6: warnings land; panels,
panels-bodies, panel-hardware, hardware-hardware and fastener pairs are checked scene-wide; declared
machining and bores permit hardware; unresolved geometry falls back to a coarse box marked
approximate; location is a world box, centre, depth, normal and capped contact points; the command
result carries warning severity while the inspector reports real penetration as an error; the status
bar and the Findings panel show them with no modal.

## Decision

- **One pair-detail query on the existing contact port.** `Solid::contact_detail` returns a
  `ContactDetail`: the world shared box (the intersection of the two bodies' world boxes), its centre,
  the penetration depth and normal, and at most `MAX_CONTACT_POINTS` world contact points. The parry
  adapter answers it from its contact query, falling back to the box reading for a crossing pair its
  distance query cannot separate. No exact boolean volume is promised and there is no second collision
  engine.
- **Shapes come from the existing provider, with a box fast path.** `ShapeProvider::panel_shape_with`
  passes the catalogue's cutter radii so a milling record is cut into a panel's body; a plain
  rectangular panel stays an exact box without touching the kernel. `model::shape_of_node_with_cutters`
  exposes the same answer to the engine. The interference pass builds placed bodies for top-level
  panels, mesh/primitive/constructive bodies, the resolved part documents of instances and their
  nested instances (bounded by the resolver's depth and budget) and the model copies of fastener rows
  and joints. A shape a provider cannot build falls back to its world box and `location.approximate`
  says so. Cutouts, grooves, millings and contact-cutline cutouts are part of the panel body where the
  provider builds it, and a declared cutout, groove, milling, derived bore or cutline permits a
  hardware body inside that volume.
- **Scene-wide pass with a broad phase.** `engine::interference` sweeps bodies on their world X span,
  tests the Y/Z boxes, skips the same group, tool-marked bodies and contacts at or below the
  document's micrometre (`CONTACT_MM`), then asks the contact port for a real depth. It reports
  `body_overlap` for panels, bodies and two overlapping product envelopes (one envelope strictly
  inside another stays legal nesting), `hardware_inside_panel` for hardware crossing a panel outside
  declared machining, and `hardware_overlap` for hardware or fastener pairs. A product envelope keeps
  the existing `envelope_out` rule. The same pass runs scene-wide in `inspect` and, limited to
  changed node ids, after a command.
- **Findings carry objects and location without losing existing keys.** `Finding::wire` keeps
  `code`, `severity`, `nodes`, `text` and `suggested_commands` and adds `objects` (id, name, class,
  kind) and `location` (`min_mm`, `max_mm`, `center_mm`, `depth_mm`, `normal`, `points_mm`,
  `approximate`). Inspect reports real penetration as Error; command outcomes always report Warning.
- **Manual edits land with warnings.** `node.placement.set`, `node.placement.set_many`,
  `panel.resize`, `panel.create`, `catalogue.insert` and instance/geometry moves no longer refuse an
  overlap. They mutate once, produce warning findings in `CommandOutcome`, aggregate them in
  `BatchReport`, and stay `effect: landed`, `failed: false` with one undo entry and no rollback. The
  drag tools' contact stop and `Project::resting_conflict` remain the preview/drag rule; structural
  validation, class gates and impossible geometry still refuse. MCP answers add a top-level
  `warnings` array and per-step warnings; `inspect` reports warnings once in its single `findings`
  list (X174 dropped the duplicated `warnings` mirror); the CLI run prints warning lines and
  `inspect` includes the same fields; the assistant summary counts them.
- **No modal; a visible check action.** The status bar shows a compact warning summary, and the U243
  Findings panel rows show object names, ids and the world location. A visible unchecked header
  `Check scene` action (`scene.check`, `Ctrl+Shift+K`, inventory ACTIONS/KEYS) and a button in the
  Findings panel run `resolve_instances` + `inspect`, open the assistant's Findings surface, select and
  highlight the first finding's nodes, and register their targets in the per-frame UI target registry.
  The check writes no document state and moves no revision.

## Consequences

- ADR 0162's overlap refusal is superseded for the two placement commands: the document stays
  editable and the user sees what the edit caused instead of losing the typed number. The drag preview
  still stops at contact and the test function remains the drag/rule reading.
- `inspect` now covers every scene body rather than only parts of enveloped products; a room shell or
  an unresolved instance that cannot be shaped is conservative and says `approximate`.
- A panel with no shape provider and a constructive body with a hole are not reported from their
  coarse boxes (the box cannot describe the cut and would invent a collision); the real shape through
  `ShapeProvider` is the answer. Over-cap meshes and unresolved instances still warn with
  `approximate: true`.
- The check is geometric only: exact shared volume, installation kinematics, full handle clearance
  semantics and assembly-sequence checks remain out of scope.
- Every door shares one derivation: the UI, CLI and MCP read `Session::inspect` and the same finding
  wire, so they cannot disagree about whether a pair overlaps.

## References

- `crates/geom/src/contact.rs` — `ContactDetail`, `Solid::contact_detail`, `MAX_CONTACT_POINTS`.
- `crates/contact-parry/src/lib.rs` — the detail query and its box fallback.
- `crates/model/src/project/contact_shape.rs` — `ShapeProvider::panel_shape_with`,
  `shape_of_node_with_cutters`, plain-panel box fast path.
- `crates/mesh/src/lib.rs` — `panel_shape_with`.
- `crates/engine/src/interference.rs` — bodies, broad phase, declared-machining allowance, warnings.
- `crates/engine/src/inspect.rs` — `FindingObject`, `FindingLocation`, `HardwareInsidePanel`,
  `HardwareOverlap`, `inspect_with`.
- `crates/engine/src/commands.rs`, `crates/engine/src/session.rs`, `crates/engine/src/batch.rs` —
  `CommandOutcome::warnings`, changed-id post-check, `BatchReport::warnings`.
- `crates/mcp/src/report.rs`, `crates/mcp/src/server.rs`, `app/src/cli/inspect.rs`,
  `app/src/cli/recipe.rs`, `crates/mcp/src/chat.rs` — warning wire and CLI/assistant output.
- `app/src/header.rs`, `app/src/chat.rs`, `app/src/status_bar.rs`, `app/src/main.rs`,
  `app/src/shortcuts.rs`, `crates/ui/src/inventory.rs`, `crates/ui/src/targets.rs` — status chip,
  Findings rows/location, Check scene action and targets.
- ADR [0162](0162-a-placement-may-not-put-a-part-inside-another-part.md),
  [0191](0191-the-inspectors-first-seven-findings.md),
  [0179](0179-a-body-is-measured-by-its-own-surface.md),
  [0407](0407-ui-target-registry-is-a-bounded-per-frame-view-state-snapshot.md).
- Research: `plan/notes/U248.md`; task note `plan/notes/U249.md`.
