# 0288. A seam is joined to its nearest partner, within the file's own rounding

- Status: Accepted; changes the seam rule of the K3 reader
- Date: 2026-12-12
- Governs `crates/import/src/k3/body.rs`, `docs/domain/k3-file.md`

## Context

Two records of one K3 part state which record answers each of their external sides, and the reader
welds a pair only where the references are mutual and the corners agree. K27 found the rule refused
the owner's 8.0 kitchen at its first block: mesh 88 names mesh 125 on a side, and no side of 125
answered within the tolerance the code held, one micrometre.

Measured on `81_1.k3` (28 395 796 B) and on the fixtures:

- The kitchen's seams are **rounded**, not exact: the widest pair of matching corners stands
  4.997e-4 mm apart on a corner 119 mm out, and the error is absolute rather than a share of the
  coordinate, so it is the transforms behind the corner that are rounded, not the storage.
- The wardrobe, the room, the cabinet and the 7.4 samples are exact to 1e-13 mm — nothing there
  needs a wider tolerance.
- A record can answer the same neighbour on **two sides a micrometre apart**: two records of the
  kitchen's block hold contacts at y = -57.8642 and y = -57.8652 mm, and either answers the other
  within a micrometre. The old rule refused that as "two partners", which is a real drawing, not a
  fault.
- The nearest wrong candidate lies 1e-3 mm from a true pair and the nearest true pair 5e-4 mm from its
  partner, so a fixed tolerance would have to sit in a factor-of-two window between them.

## Decision

**The nearest partner wins, and the tolerance is a floor plus a share of the corner's own
coordinates.**

- A candidate's distance is the widest of the three axes over both ends of the side, i.e. what the old
  `agrees` test asked of each end.
- The tolerance is `1.0e-6 + 5.0e-6 × max|coordinate|` millimetres: a micrometre, plus five parts in a
  million of how far out the corner stands. At the kitchen's 119 mm corner that is 1.6e-3 mm — three
  times its worst rounding and far below any two corners of one drawing.
- Among the candidates inside the tolerance the closest is welded, so a record answering the same
  neighbour twice is not a refusal.
- A reference whose partner is missing altogether is still a refusal, with the byte the source record
  starts at: the tolerance decides *which* side answers, never whether the file's reference is read.

## Consequences

- The 8.0 kitchen's blocks weld and its tree converts; the wardrobe's, the room's, the cabinet's and
  the 7.4 samples' recorded numbers do not move, because their seams are exact and the nearest
  candidate was already the only one.
- A seam is no longer refused for having two geometric partners. What a file states is believed, and
  geometry only chooses among the sides that answer — which is the same division the class registry
  draws between identity and measurement.
- The rule is proportional to the coordinates, so a project drawn kilometres from the origin keeps
  working; the floor covers a corner near the origin, where the share is nothing.

## Related

- [0271](0271-the-prior-art-corpus-is-checked-in-and-never-shipped.md) — the documentation this
  measurement reads for behaviour and cites, never copies.
- [0264](0264-an-imported-model-is-baked-at-the-door.md) — the weld happens once, at the door, and the
  document keeps the surface it produces.
