# 0274. A drilling's bores are named by role, and each runs on its own ray

- Status: Accepted; supersedes the bores' naming clause of 0272; governs
  `crates/model/src/drilling.rs`, `crates/model/src/project/drilling_cmds.rs`,
  `crates/engine/src/drilling_cmds.rs`, `crates/ui/src/drilling.rs`, `crates/ui/src/drilling_card.rs`,
  `app/src/drilling_paint.rs` and the two ribbon cells of the common panel
- Date: 2026-12-09

## Context

ADR 0272 settled a drilling as a segment in the document and named its two bores by **position**: the
near bore for the panel the axis enters first, the far one for the panel it reaches next, because "a
role can lie". K10 then landed with that shape, and the owner corrected it on 2026-12-08 after using
it:

- a hole cannot start inside a panel, so the mouth lies on a surface and the line runs into the
  material;
- a line must be selectable and movable in the viewport, not only in the tree;
- a line exists without drilling: a press on «Сверлить» draws the cylinders, «Удалить сверловку»
  takes them away, and the lines stay;
- the card names the bores as a shop does — «основное» and «ответное» — and the start is the point
  both are measured from: the main bore runs forward along the line, the response backwards.

The corpus says the same in its own words (`Сверловка`, `Расстановка крепежа и сверловки`): a
drilling is a segment whose start and direction fix the axis; its card names a main bore («как
правило, в торце прикрепляемой панели») and a response one («в пласти смежной панели»); the holes are
a second step, applied by «Сверловка изделия» and removed by «Удалить всю сверловку» while the
fastening stands; an ordinary segment becomes a drilling line; and a line is hovered, edited and moved
as an object of its own.

The node ADR 0272 wrote could hold none of the last three facts: it had no length, no applied state
and no body to pick, and its card named the bores by an order the geometry could break.

## Decision

**The two bores are named by their role, each is measured on its own ray from one start, and the
applied state is the line's own switch.**

- **The main bore** (`far` in the file) runs forward along the segment's local `+Z` from the start and
  takes the **first panel the axis meets**. **The response bore** (`near`) runs backwards from the same
  start and takes the **first panel behind it**. A panel that is not first on either ray receives
  nothing. The field names stay as the file has them: the layout does not move, and this record is
  what makes the two slots the roles (schema 46).
- **The card prints the main bore first and the response second**, because the main one is the hole
  the maker is aiming at; a bore that is not wanted is absent, and a line naming neither is refused.
- **The line has a length of its own**, born as long as the main bore is deep. The card links the two
  until either is typed, so one hole per line stays one number and a line that later carries a row of
  holes has its own number already.
- **A line carries `drilled`.** Off, the axis still crosses the panels, no hole is derived and the
  viewport draws the line and its mouth dot with no cylinder; on, the holes and the cylinders are the
  derivation's answer. The switch is document data, so it is one undo entry.
- **`drilling.apply` and `drilling.remove` are the two buttons of the common panel.** The set is the
  caller's: the selected lines or, with nothing selected, every line of the open product. Each press
  is one undo entry, and removing leaves every line and its numbers standing for the next pass.
- **The line is drawn as an overlay polyline with the dot at its start and picked at the polyline
  radius**, so it is selected and moved by the ordinary placement commands. The picture is built when
  the frame is rebuilt, never on a frame, and it moves with a drag's preview.
- **Rejected: deciding a bore's panel by the kind of crossing — an end or a face.** It was the first
  shape of this work. It asks the derivation to infer intent from geometry, and it leaves two of the
  three crossings a shop makes — two faces, two ends — with no answer. The owner made the start shared
  and the arrow the fact: one rule for both bores, which cannot disagree with what the person drew.
- **Rejected: a global «Сверлить» over the whole document.** A line left from an experiment would
  drill by a press nobody aimed at it, so the scope is the selection or the open product.

## Consequences

- A line drawn the other way swaps the panels its roles land in. That is the rule, not a defect: the
  arrow is the fact, and the gesture that authors a line (U132) points it into the panel the main bore
  is for.
- A main or response bore whose ray meets no panel is refused by name and nothing is written. A line
  whose machining is off is never measured, so a line in the air is stored while the piece is being
  settled and «Сверлить» refuses it then, naming the bore.
- The inspector lists the holes in the order the axis crosses the panels, the main one first, and it
  reads the derivation rather than the card, so a line whose panels moved away answers fewer rows
  instead of a stale one.
- The two buttons are ribbon cells beside the drill; the apply reuses the drill's drawing because it
  is the same act, and the remove carries a struck one (ADR 0117 permits one shared drawing for the
  same act, and the pair reads as a switch).
- Supersedes the "the bores name their place, not their role" clause of ADR 0272, and with it the
  `NoPanelBehindTheFirst` refusal that clause implied: each ray answers on its own.
- The scene file's schema is 46 and a file written by an earlier build no longer opens (ADR 0096).
