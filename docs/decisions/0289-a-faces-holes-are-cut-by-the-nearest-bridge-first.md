# 0289. A face's holes are cut by the nearest bridge first, and left to right when that cannot see

- Status: Accepted; adds a second bridging rule to the K3 reader's triangulation
- Date: 2026-12-12
- Governs `crates/import/src/k3/face.rs`, `docs/domain/k3-file.md`

## Context

A face of a K3 record is flat contours — an outer ring and its holes — and ear clipping takes one
simple ring, so each hole is cut into the ring through a zero-width channel. The rule that cut every
measured face spliced the ring through the hole's rightmost-upper vertex to the nearest ring vertex
it could see, with the channel checked against the ring and against **every** hole still to come.

K28 found the face that rule cannot cut: the 8.0 kitchen's back, 880 × 2090 mm, with eight holes in
a 2 × 4 grid 30 mm apart. Each hole's extreme corner sees only its neighbours' rows and columns, so
no channel is clear and the file is refused ("a hole has no visible vertex on its face's outer
contour").

Measured while looking for a rule that works:

- Every face of the 7.4, 7.6 and 8.0 wardrobe samples is cut by the nearest-visible rule; the
  fixtures' triangle and face counts must not move.
- Taking the holes **left to right** and each from its **leftmost** vertex to a ring vertex on its
  left needs no view of the holes still to come: a hole's channel runs away from them, and
  everything to its left is already part of the ring. That is the invariant the standard hole
  elimination rests on, and it cuts the kitchen's grid.
- The two rules agree on every fixture face, and the wardrobe has a face the left-to-right rule does
  not cut where the nearest one does — so neither rule contains the other.
- Per-face heuristics that moved the *mouth* or reserved ring vertices each moved the refusal to
  another face instead of removing it.

## Decision

**One face is cut by the first of two documented rules that succeeds, in this order.**

1. **Nearest.** Holes in storage order; each from its rightmost-upper vertex to the nearest ring
   vertex that sees it, the channel checked against the ring and the remaining holes. This is the
   measured rule and it stays first, so every face it cuts today is cut the same way.
2. **Leftmost.** Holes sorted by their leftmost point; each from its leftmost vertex to the nearest
   ring vertex no further right, the channel checked against the ring and its own hole only. The
   remaining holes are not looked at, because the ordering makes them unreachable.

Both are tried on a copy of the outer ring, so a failed attempt changes nothing. A face neither can
cut is still a refusal naming the byte the record starts at.

## Consequences

- The kitchen converts: 7 931 nodes and 127 boards, and its eight-hole back is now an ordinary face.
- The fixtures' recorded numbers do not move, because rule 1 is tried first and succeeds on all of
  them; their faces are not re-cut by rule 2.
- Two rules are two things to keep true. The face that proves rule 2 (a grid of holes) and the face
  that proves rule 1 (the wardrobe's two-contour face) are both tests, so a change to either is
  caught rather than discovered later on the owner's file.
- A face that both rules refuse names the record's byte. The old message said the hole had no
  visible vertex on the contour, which was true of one rule and not of the other; the sentence is
  now the same for both.

## Related

- [0288](0288-a-seam-is-joined-to-its-nearest-partner.md) — the other rule this file changed: what a
  seam is joined to, where this one is what a face is cut by.
- [0271](0271-the-prior-art-corpus-is-checked-in-and-never-shipped.md) — the corpus read for the
  shop's behaviour, never copied into the program.
