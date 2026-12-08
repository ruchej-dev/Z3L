# 0272. A drilling is a segment in the document, and its bores are named by where they land

- Status: Accepted; the bores' naming is superseded by 0274; governs `crates/model/src/drilling.rs`,
  `crates/model/src/project/drilling_cmds.rs`, `crates/model/src/panel/hole.rs` and
  `docs/domain/technology.md` §4
- Date: 2026-12-08

## Context

Our document derived a hole from a drilling object that crossed a panel, and the only thing that could
cause one was hardware the catalogue held (O10). So a shop could not drill «по месту», could not place
one bore by hand, and the manual drilling of an imported K3 project had nothing to become (K9). K3 has
no free-standing hole either: the maker draws a **segment** whose first point is the hole's centre and
sets the drilling's parameters on it, and the axis is the segment's direction (`Сверловка` in the prior
art corpus, `docs/domain/k3-file.md` › Drilling as K3 authors it).

ADR 0269 fixed where a bore's numbers come from — the directory carries none, the kernel performs the
cut — but left the place a person authors one outside the document. The owner settled what that place
is on 2026-12-07 and what the two bores are called on 2026-12-08.

## Decision

**A drilling is a node: a placed segment whose local `+Z` is the axis, carrying two bores.**

- **What is stored.** The segment's frame and the numbers of its bores: a diameter and a depth each. A
  depth is `Blind(Length)` or `Through`, and `Through` states no number at all, because the depth of a
  bore the material bounds is that material's own thickness — a 16 mm shelf and an 18 mm side on one
  axis drill their own depths. A bore that is not wanted is absent rather than zero; a segment naming
  neither is refused.
- **The axis is the frame.** A segment has no geometry of its own, so its placement's rotation *is*
  its axis: the document keeps one way to store a rigid frame (ADR 0024) and no second spelling of a
  direction.
- **The bores name their place, not their role.** The **near** bore belongs to the panel the axis
  enters first and the **far** bore to the panel the axis reaches next. K3 calls them «основное» and
  «ответное», and for a confirmat its main bore is the one in the end face behind the neighbour's
  plast — so a card that kept the words would have to explain an order the geometry breaks. Position
  is a fact the author can check against the model; a role is a name that can lie.
- **The hole is still derived, never stored** (ADR 0150 stands). `Project::holes` orders the panels
  along the axis and hands each of the first two a `Drilling`; `derive_holes` clips it against the
  panel's material exactly as before, and a `Through` bore's reach is the material it crosses.
- **A blind depth is measured from the material, not from the mouth.** The position point may stand in
  the air, so a resolved blind bore's reach is the distance from the mouth to the material plus the
  depth the author typed.
- **The drill is not stored on the segment.** The tool reaches the geometry only as a blind bore's
  point angle, and where that comes from is O37/O38/O39's business, not this record's.

## Consequences

- The interface of a drilling is the segment's own card: two bores with a diameter and a depth each,
  and the "through" switch that spares the author the number.
- A segment is one object, one card and one undo entry, so a row of holes is authored as repeated
  segments rather than as K3's line of holes with its per-hole commands.
- A segment's axis that crosses no panel derives nothing, and the command that authors one refuses it
  with a sentence naming the segment; a stored segment whose panels have since moved is a diagnostic,
  never a silent nothing.
- The drawn hole is still not painted (`plan/debt.md` `[mesh]`), and this record does not change that:
  it decides where a drilling comes from, not how a hole looks.
- The document's layout gains a node kind, so the scene file carries schema 43 and a file written by an
  earlier build no longer opens (ADR 0096).
- Refines the consequence of ADR 0269 about where a bore's numbers come from — a document's segment,
  never a record's article numbers — and keeps its decision that the directory carries no drilling.
- Does not reopen ADR 0269 for the fastener case: a fastener still does not drill by itself, the line
  inside its model drills, and the fastener's own switch gates it (O39).
