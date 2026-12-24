# 0409. Zero is an ordinary value, and clearing a field releases its fixation

- Status: Accepted; supersedes the zero-release clause of 0126, 0131, 0169 and 0242, and extends the
  field release of 0103 and 0261
- Date: 2026-12-23

## Context

Typed fields overloaded `0` as "give the value back to the pointer": `Distances::place` unpinned the
face on a typed zero, `FieldSet` unlocked its parameter on a typed zero, and the fill row treated a
typed count of zero as "let the hand name it". That made a flush 0 mm gap, coordinate 0, and a zero
along-contour collapse impossible to enter: typing 0 snapped back to the current pointer value. The
lock glyph was also drawn only for an Enter lock, and clicking it re-locked the face.

Releasing a fixation is a different act from entering a number. It needs its own gesture, and the
same gesture everywhere a field holds a typed value.

## Decision

**Zero is an ordinary number everywhere, and release is a separate, uniform act.**

- Typing `0` commits and pins/locks it like any other value: a fill gap of 0 puts the face flush on
  its wall, a row end or carried move delta of 0 stops at 0, a sketch or contour parameter of 0 locks
  at 0, and a zero along-contour length records the collapse. The fill row count keeps its range
  `1..=9999` and has no zero sentinel.
- Clearing a field to empty and confirming it with Enter or blur releases what that field holds:
  a field/end/parameter returns to the live pointer or hand. A rigid part releases both faces and
  locks together; a row releases only that end; a `FieldSet` releases only that plate's parameter;
  the row count returns to the hand.
- The shared numeric field reports an empty confirmed edit as a release only for a field that owns
  a fixation; other fields keep refusing empty text as an invalid number.
- A row with a typed pin shows the lock glyph beside it, not only one with an Enter lock. Clicking
  the glyph releases the pin or lock instead of re-locking it (pointer only, so Enter in the
  neighbouring field never activates it).
- Enter on an emptied distance field confirms the release and does not re-lock the face on the
  same frame. Escape keeps its existing order: release the typed fixation first, leave the tool on
  the next press (0261).

## Consequences

- Flush gaps, zero coordinates and zero contour lengths are enterable and hold against the pointer.
- One release grammar serves distances, carried moves, sketch/contour plates and the row count, and
  Escape remains the keyboard way to release every lock before leaving.
- A typed value and its release are distinguishable in tests and in the interface: the lock glyph
  shows whenever a face is pinned or locked, and the empty field is the release path.

## References

- `crates/ui/src/scrub.rs` — `Scrub::release_empty`, `FieldOutcome::cleared`.
- `crates/ui/src/distance.rs` — `Distances::place`, `Distances::release`, `DistanceFields`.
- `crates/ui/src/point_fields.rs` — `FieldSet::show`, `FieldAction::released`.
- `crates/ui/src/tool_card.rs` — `ToolOutcome::release`, `row_ui` lock glyph.
- `app/src/document.rs` — `update_row`, `apply_tool_outcome` count release.
- Plan: X171.
