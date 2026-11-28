# 0261. Escape is the tool's key until a number was typed, and the panel tool offers Finish

- Status: Accepted; refines 0103
- Date: 2026-11-28

## Context

ADR [0103](0103-one-probe-serves-the-niche-the-distances-and-the-move.md) gave the exact-distance
fields their own Escape: a typed distance is a promise, so the key returns that direction to the
pointer and the armed tool stays armed. The field that owns the key is the one nearest the pointer,
and it takes the keyboard as soon as the pointer names a void — before anything was typed.

The panel cell is a creation tool that stays armed after a click, so leaving it is a state of its
own. It was reachable only by a second Escape, and the second press was not reliable: a hand that
moved re-gave the keyboard to the plate, and the next Escape was the field's again. Reported as
impossible to leave the mode at once (X143).

## Decision

**A plate that merely took the keyboard is not a promise.** The exact-distance field owns Escape only
while the measurement holds a number the maker typed or locked — a pin or a lock, which the pointer
never sets [`Distances::has_number`]. With nothing typed, the first Escape is the tool's: the fill
leaves, and the preview numbers and the ghost go with it, because neither reached the document.

**A typed number keeps ADR 0103's order.** The first Escape returns that direction to the pointer;
the second leaves the tool, and that second press holds whether or not the hand moved in between,
because the released measurement no longer owns the key. A typed distance is still the maker's work
and is not thrown away by the key that means "give me the mouse back".

**The operation's menu names the same exit.** The fill's context menu draws «Закончить» / *Finish* as
its last row, in a section of its own [`NodeAction::FinishFill`]: a maker who is done with the void
should not have to find the cell that armed it, and a right click already opens the operation's own
choices. The row and the key run one path and write nothing.

## Consequences

- The panel tool is left in one press when nothing was typed, and in two when a number was, on
  purpose. The difference is the number, not the plate's mood.
- The move gesture is untouched: a carried piece's Escape still returns its gap to the pointer while
  the piece stays in hand, because ADR 0103's release-first order is what a drag needs.
- The panel tool's Escape drops the row it was planning, including typed airs and a typed count. They
  were a preview, so nothing is lost that undo would have restored; the mode is one gesture, not a
  document edit.
- The distance field is still the one owner of a typed gap and the one place that decides what
  Escape gives back. The shell only asks it whether a number stands.

## References

- ADR [0103](0103-one-probe-serves-the-niche-the-distances-and-the-move.md) — the fields, the pin
  and the lock.
- ADR [0092](0092-a-field-is-a-number-with-its-unit-outside.md) — the shared typed number.
- ADR [0126](0126-the-point-being-placed-shows-its-numbers-at-the-cursor.md) — the point fields'
  own order: Escape drops the locks before the tool.
- `crates/ui/src/distance.rs` — `Distances::has_number`, `DistanceFields::end`;
  `app/src/document.rs` — `handle_keys`, `show_context_menu`; `crates/ui/src/node_actions.rs` —
  `fill_entries`, `NodeAction::FinishFill`.
- Plan: X143.
