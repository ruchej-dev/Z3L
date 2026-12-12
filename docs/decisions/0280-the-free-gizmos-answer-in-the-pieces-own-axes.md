# 0280. The free gizmos answer in the piece's own axes, and one switch chooses the frame

- Status: Accepted; amends 0027, whose world rings become one of this switch's two frames
- Date: 2026-12-12
- Governs `crates/ui/src/transform.rs`, `crates/ui/src/settings.rs`, `crates/ui/src/inventory.rs`,
  `crates/ui/src/node_actions.rs`, `crates/ui/src/scene_tree.rs`, `crates/ui/src/editor/`,
  `crates/text/src/messages.rs`, `app/src/gizmo_math.rs`, `app/src/translate_gizmo.rs`,
  `app/src/rotate_gizmo.rs`, `app/src/view_cluster.rs`, `app/src/document.rs`, `app/src/main.rs`,
  `app/src/shortcuts.rs`, `app/src/header.rs`

## Context

The owner, 2026-12-11: *as in Blender, the transform gizmo must answer in the object's own axes.* A
cube turned by N degrees kept world-aligned handles, so a maker who wanted to slide it along its own
face had no handle for that direction and no way to say which frame they meant. ADR 0027 had fixed
the turn's rings to the world on purpose — a stable, legible frame — and named a local-axis mode as
the way back; `model::MoveAxis` is a world axis, so the change had to decide how far the frame
reaches.

Measured before the first edit (`plan/notes/U152.md`):

1. The document already stores the frame the maker means: a `Placement` is a translation and a unit
   quaternion, `Project::world_placement` composes the chain, so a body's axes are derived and
   nothing new is written to the document.
2. `MoveRule` is world by construction: its `axes` is a `[bool; 3]` table, its snapping is the world
   coordinate planes, its floor is world Z = 0 and its cuts are one distance per world axis slot, so
   it cannot hold a rotated direction. The free move's rule is a no-op (no obstacles, no snaps, no
   floor), so the free move costs the model nothing.
3. `RotateRule::limit` already takes a world `DVec3`, so the object turn *could* follow a local axis;
   the switch's reach is therefore a product decision, not a kernel one.
4. The window's header band of five mode words already fills the narrowest window in Russian
   (290.5 pt of the 300 it is allowed), so a sixth cell does not fit there.

## Decision

**One window value, two frames, and it reaches the two free gestures only.**

- `Orientation { Global, Local }` is window view state named in `ui::transform` beside
  `TransformMode`, held as `Shell::orientation`, remembered per workspace in
  `Settings::gizmo.orientation` (the settings file is the workspace's memory). It writes no
  document, no revision and no undo entry (ADR 0113).
- **Local** is the anchor's world rotation — the node the gizmo stands on, the last movable node of
  the selection — so a multi-selection travels along the primary's axes and a drag along a local
  axis proposes a world delta along it, which `commit_translation` converts per target. The frame is
  captured when a drag starts, so a switch pressed under the hand cannot bend the gesture.
- **The free move and the free turn follow the switch.** The object move and the object turn keep
  the world's axes, because their rule answers one distance per world axis slot; the picker is not
  drawn for them, and a row that would change nothing is not offered. Teaching the rule rotated
  directions changes the axes, the snap planes, the floor and the contact test together, and is a
  task of its own.
- **The switch is a labelled dropdown** — «Оси: Локальные ▾» — drawn by the viewport cluster, its
  list naming both frames with the one in force marked; `Shift+Q` toggles it, and the node menu
  carries the two values with a tick so a person who never learned the key still sees which frame
  is armed.
- The distance fields and the capture line follow the same frame: a turned piece's gap is measured
  along its own face, and the line drawn across a captured surface lies in that face's plane.

## Consequences

- A turned body can be slid along its own faces and turned about its own axes, which is what the
  owner asked for; a maker who wants the old behaviour keeps it on `Global`, which is the default.
- The exact-distance fields of a turned body measure the world box's support along the local axis —
  the same box reading the rule uses for a furniture piece (ADR 0165) — so the two faces stand on
  the box's support points and not on the body's own corner geometry.
- The vertex gizmo keeps the world's handles: it edits the document's geometry in the document's
  frame, and its handles are shared with the transform gizmo through `HandleSpec`, whose frame now
  defaults to the world for it.
- The rings under an armed free turn are the piece's own, so ADR 0027's "the rings never follow the
  node's rotation" holds for `Global` and for the two object tools only.
- The picker moves with the five modes when U153 moves them into the bottom bar; it is drawn today
  in the same floating row, to the left of the navigation buttons.

## Related

- [0027](0027-the-rotate-gizmo-uses-world-aligned-rings.md) — the world rings, now one of the two
  frames.
- [0088](0088-the-pivot-is-a-stored-offset-and-the-origin-is-implicit.md) — the pivot the gizmo
  stands on is stored, and a turn about it adjusts the translation.
- [0113](0113-the-transform-mode-is-a-window-value.md) — the mode's own record: view state, one
  value, no undo entry.
- [0147](0147-the-two-move-tools-are-two-tools.md) — the free and the measured move are two tools.
