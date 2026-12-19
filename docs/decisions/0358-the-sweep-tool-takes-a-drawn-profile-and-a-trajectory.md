# 0358. The sweep tool takes a drawn profile and a trajectory path

- Status: Accepted; replaces the tool and card rule of
  [0353](0353-a-sweep-carries-a-section-along-a-3d-guide-with-a-rotation-minimising-frame.md)
- Date: 2026-12-20

## Context

0353 built the sweep feature and its commands, but the `model.create.sweep` cell dropped a hard-coded
flame body on the work plane: it asked for no profile and no trajectory, rebuilt a mesh wireframe on
the UI thread every frame, and left the created body with no card fields to edit. The owner asked for
the 3ds Max gesture — choose a closed profile drawing and a trajectory path, see the swept body,
commit it — and for a hint on every step.

## Decision

- **Two drawings as operands.** `object.sweep.from_paths { profile, trajectory, name }` reads a
  closed path drawing as the section contour and an open path drawing as the guide. The guide's
  stations are the trajectory's segments read in the profile's frame: a line leg is one station and
  an arc leg is a station carrying the arc's midpoint as `via`, all with the section as drawn
  (scale 1000, no twist), capped at both ends and a zero tangent angle. The body is born in the
  profile's container and frame — the profile's placement is the result's placement — and both
  drawings are consumed in one undo entry; a tool-marked drawing is kept, as in a contour boolean.
- **A named refusal, not a silent body.** An open profile, a closed trajectory, the same node as
  both operands, a non-path node, a guide that crosses itself or leaves the 16-station budget are
  `SweepPathsError` sentences before the document changes. `SweepPathsPlan` computes the same body
  the command stores, so a preview and the ✓ cannot disagree.
- **The mode picks, it does not place.** `model.create.sweep` arms a two-step mode whose picks are
  the selection: a closed drawn path is the profile, an open drawn path is the trajectory, and a
  pick of the other kind never clears the one already held. A selection that already holds a
  drawing prefills that operand when the cell is pressed. The body replaces the profile drawing
  through `Session::set_preview_geometry` while the mode runs; Enter/✓ dispatches the one command,
  Escape/✕ clears the overlay and writes nothing.
- **A hint on every step.** The arm owns the step's words and the status bar reads them
  (`SweepStepProfile`, `SweepStepPath`, `SweepStepReady`), each naming the next pick and the keys it
  takes; the tool card appears once a body builds and names both picked drawings; a refusal's
  sentence is the bar's error line.
- **A card for the stored body.** The object card gains a Sweep section editing the tangent angle,
  each end's closure and one scale (%) and twist (°) row per station through
  `object.sweep.orientation.set`, `.ends.set`, `.scale.set` and `.twist.set`, each one undo entry;
  the contour stays the body's own editable profile.

## Consequences

- The hard-coded flame draft, its pointer ghost and the `object.sweep.create` ribbon/palette place
  are gone; `object.sweep.create` stays as the explicit-data API form of the same body and is an
  `Api` row in `plan/debt.md`.
- A trajectory drawn as a path object is planar in its own placement, which covers a straight line,
  an arc and a polyline in any scene plane; a non-planar 3D trajectory would need a 3D drawing
  object, which this change does not add.
- Editing the source drawings after the commit does not re-derive the stored sweep: the feature
  keeps copies (ADR 0353). Live references to the source drawings remain a possible later decision.
