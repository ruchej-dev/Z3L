# 0278. A carried piece's inspector shows its own placement, and the move's gaps are mirrored nowhere

- Status: Accepted; drops the mirror 0119 gave a hand carrying a piece, and the two gap rows 0161
  put in the inspector for it
- Date: 2026-12-11
- Governs `app/src/document.rs`, `app/src/translate_gizmo.rs`, `crates/ui/src/editor/cards.rs`,
  `crates/ui/src/placement_card.rs`, `crates/ui/src/distance.rs`, `crates/ui/src/tool_card.rs`

## Context

ADR 0119 gave every armed tool two surfaces: a card at the hand and the same rows in the inspector.
ADR 0161 and ADR 0242 then moved a measured gap out of the card and onto the arrow that measures it,
and left the inspector's two rows as the typed path and as the place the words live. That was one
number with one meaning and two homes, and for the furniture move the second home was the wrong one.

The owner, 2026-12-11: *moving a furniture panel puts two fields, lower gap and upper gap, into the
right card, which is useless, while the coordinates and the angles are what should change; and the
default step of a move is a fraction of a millimetre, not the one millimetre asked for before.*

Three things were measured before the first edit:

1. The move's rows were the only rows `Document::tool_view` ever built for a gesture that carries a
   piece. Every other tool that reaches that section types a number into a card that stands at the
   pointer: a box's height, a pull's rise, a niche's two airs.
2. The document does not move while a piece is carried — the drag previews and the release writes one
   command — so a placement card reading the document printed the coordinates the piece was taken at,
   not the ones under the hand. A live field therefore needed the placement the drag *would* write,
   which the translate gizmo computes every frame anyway.
3. The placement card's scrub took half a millimetre per point of travel and printed three decimals,
   so a one-millimetre nudge was two points of hand and the field read `100.125`.

## Decision

**The inspector mirrors a tool that types a number, and a hand carrying a piece is mirrored by
nothing.**

- `Document::tool_view` answers no view for a move. The move's two gaps keep their plates in the
  middle of their arrows, which is where they are measured (ADR 0242), and no surface repeats them.
  The other tools that reach the inspector's tool section are unchanged.
- **The inspector shows the piece's own placement, live.** While a drag runs — the move's or a turn's
  — the shell asks its gizmo for the placement the release would dispatch and hands it to the
  inspector card; the card shows that placement and an edit is written from it, so the number on
  screen is the number a field edits. The card keeps reading the document on every other frame, which is how it notices an undo or
  a gizmo that moved the node underneath it.
- **One point of a coordinate's scrub is one millimetre, printed whole.** A place in the workshop is
  a whole number, and a fraction per point made a carried piece creep. The fraction is not lost:
  typing `12.5` into the field still lands where it was measured, and the document still holds
  micrometres. An angle keeps its fraction of a degree — a board turned by hand is rarely turned by a
  whole one, and a millidegree is what the document stores.

## Consequences

- A maker carrying a board reads its X, Y, Z and angles while carrying it, and the numbers change as
  the hand moves; the two gaps are read on their own arrows and nowhere else, so there is no second
  copy to disagree with them.
- The gap's word, its lock glyph, its «По центру» and its refusal stay on the plate that measures it
  (the refusal also reaches the status bar), so dropping the rows costs no way to type a gap.
- An axis that points at the eye draws no run, and with the mirror gone its two gaps have no surface
  at all: the maker types the coordinate instead. That is accepted — the placement card carries the
  piece's own numbers, and a gap between a face and a wall the eye cannot see is a distance the
  arrow cannot state either.
- A coordinate typed as a fraction prints as the whole millimetre it rounds to, while the document
  keeps the fraction; a drag lands on the same number it printed, so the field never shows a value
  the hand did not set.
- The turn reads back the same way: a ring drag shows the angles the release will store, so the two
  gizmos that preview a placement are one rule rather than two.
- Revisit if a carried piece must show a measured gap it cannot draw — that is the drawing surface's
  grammar, not this card's.

## Related

- [0119](0119-the-armed-tool-shows-its-parameters-at-the-pointer.md) — the mirror this record narrows
  to tools that type a number.
- [0161](0161-a-carried-pieces-gaps-are-dimensioned-in-the-scene.md) — the scene's own dimension, and
  the two inspector rows this record drops.
- [0242](0242-a-gaps-field-stands-on-its-arrow-and-an-armed-tools-choices-are-its-own-menu.md) — the
  plate in the middle of its arrow.
- [0092](0092-a-field-is-a-number-with-its-unit-outside.md) — the field whose step and decimals this
  record sets.
