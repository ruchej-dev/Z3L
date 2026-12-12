# 0279. A move and a turn land on the workspace's step, and Alt gives the exact hand

- Status: Accepted; the 1 mm grid leaves the document's rule and becomes a workspace step, and the
  free move is no longer unsnapped by definition
- Date: 2026-12-11
- Governs `crates/ui/src/settings.rs`, `crates/text/src/messages.rs`,
  `crates/model/src/project/move_query.rs`, `app/src/gizmo_math.rs`, `app/src/translate_gizmo.rs`,
  `app/src/rotate_gizmo.rs`, `app/src/document.rs`

## Context

The owner, 2026-12-11: *at rotating the panel the turn angle is fractional, although the settings
have a 1 degree setting, i.e. the setting has no effect.* Three things were measured before the first
edit:

1. The setting the owner found — Settings › View, «Шаг кольца крена» (`roll_step_degrees`, default
   1°) — is read only by the corner orientation widget, and its answer rolls the **view**: the row
   sits beside the gizmo's handle length and ring radius, so nothing on screen said it turns the
   camera and not the piece.
2. The object move rounded its travel to one millimetre inside the document's rule (`GRID_MM`), while
   the free move had no grid at all, and the free turn and the object turn both took the pointer's
   angle to the millidegree. So the same requirement — what a hand lands on — was a constant in one
   place, an absence in another, and nowhere a value a workshop could set.
3. Alt was already the "ignore the snaps" modifier of every drawing tool, so the exact hand had a
   convention to join rather than one to invent.

The owner then settled the shape: both steps act on every move and every turn, a zero means no step
(i.e. the hand's own fraction), and a key has to give the exact hand back for a precise place.

## Decision

**One step for a move and one for a turn, both the workspace's, both lifted by Alt.**

- Settings › Snapping carries «Шаг смещения» in millimetres and «Шаг угла поворота» in degrees, 0…1000
  and 0…90, **0 meaning no step**. A fresh workspace asks for 1 mm and 1°, which is the behaviour the
  editor already had (the object move's millimetre, and a maker's whole degree on a drawing).
- **The step is the gesture's, not the document's.** The gizmo takes the step first and then asks the
  rule about the place it landed on, so a surface that captures the drag still wins over the grid: a
  step never pulls a piece off the neighbour it met. `MoveRule` no longer rounds anything; the
  hard-wired `GRID_MM` and its helper are gone, and the rule answers the distance it was asked
  about when nothing captures it.
- **Both move tools obey it**, the pointer's own and the one the document measures, and so do both
  turns. The free move stops being unsnapped by definition (amending ADR 0180): a step is what a hand
  lands on, not a property of one tool, and a maker who wants the pointer's own distance sets the row
  to zero or holds Alt.
- **A turn keeps the hand's raw angle and quantises it every frame**, so the pointer's travel
  accumulates between steps instead of being lost at each one, and the whole delta lands on a local
  axis at once. A rule that cuts the turn short of a step is still the answer: the wall wins.
- **Alt held lifts both steps for the gesture.** The modifier is read every frame, not captured with
  the drag, because a maker carries a piece, feels it click, and holds Alt to place it exactly. Both
  Settings rows say so in their hint, which is where a maker looks for what a number means; the status
  bar has no line of its own for it yet (`plan/debt.md` `[ui]`).
- **A typed or dragged number in the inspector is never stepped.** The maker's own number is exact
  (ADR 0103, ADR 0146), and the card shows the value the document holds, which is the stepped one
  after a gesture and the typed one after an edit.

## Consequences

- A drag lands on the number a drawing reads: whole millimetres and whole degrees, out of the box,
  and anything finer on purpose — a zero row, or Alt for one gesture.
- A capture beats the step, so a piece still meets a face flush; the step only decides where a hand
  lands when nothing stops it.
- The 1 mm grid is no longer a promise of the document: `MoveRule::limit` answers the distance it is
  asked about, and a caller that is not a gesture gets exactly what it proposed (the model's own
  tests now say so).
- A workspace file written before the rows existed reads 1 mm and 1°, so no existing workshop sees a
  different editor after the upgrade; a value outside the range is clamped rather than refused.
- The roll-ring row stays what it is — a view rotation — and now stands beside a row that turns the
  piece, so the confusion that started this record has an answer on screen.
- Revisit if a workshop wants a different step per tool (a coarse one for a carcass, a fine one for a
  front): that is a second row and a second value, not a different rule.

## Related

- [0102](0102-a-furniture-entity-is-a-surface.md) — the move rule this takes the grid out of.
- [0146](0146-snapping-is-a-workspace-setting-and-the-coordinate-planes-stand-in-for-walls.md) — the
  workspace's snap settings the two rows join.
- [0180](0180-control-belongs-to-the-object-tool.md) — the free move, which no longer snaps to nothing.
- [0092](0092-a-field-is-a-number-with-its-unit-outside.md) — the field the two rows are typed into,
  and the exact number a maker types.
- [0278](0278-a-carried-piece-shows-its-own-placement.md) — the placement card that shows the landed
  number.
