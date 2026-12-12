# 0283. A Basis document is turned into the document's frame once, at its root

- Status: Accepted; governs `crates/import/src/basis/scene.rs`
- Date: 2026-12-14

## Context

Basis-Mebelshchik and Z3L disagree about which axis is up, and nothing in a file says so: the
program's own reference states a right-handed Cartesian system and leaves the axis unnamed
(`docs/research/basis/UNITS.ru.md` §3). The reader that landed the first scene copied the numbers as
they stood, so an imported cabinet arrived lying on its back.

Two facts settle the frame, and neither of them is the reference's silence:

- **the program's own axes, measured.** In the owner's cabinet the shelves' thickness lies along `Y`,
  the piece is 2 310 mm tall along `Y`, its depth runs along `Z`, and the back sheet stands at the low
  `Z` with the fronts at the high one — so it is **Y-up with `+Z` towards its viewer**;
- **the document's axes, written down.** `+Z` is up, a product's front is `+Y`, and the reader's own
  `docs/domain/products.md` fixes the rest: *the front view looks from `+Y` towards `-Y` with `+Z`
  up*, so the side a person in front of the piece sees on their left is `+X`.

## Decision

**One half turn about the axis through `+Y` and `+Z`, applied once, to a root's placement.**

```text
file   (x, y, z)  →  document  (-x, z, y)
  file +X (the maker's right)  →  -X, so the maker's left stays their left
  file +Y (up)                 →  +Z, so up stays up
  file +Z (towards the viewer) →  +Y, so the front stays the front
```

The program draws its origin marker at the left, bottom and far corner of the bounding box
(`UNITS.ru.md` §1), which is what makes its viewer's left `-X` and gives the turn its sign: without
the `x` negation the piece would read mirrored against the left-hand rule the document already
states.

The turn is applied to a **root** and to nothing below it. A node's placement is relative to its
parent, so a child's numbers are its parent's axes and the parent already carries the frame; turning
each placement would rotate a cabinet's own parts against each other. A panel's contour stays in the
panel's local plane, and its anchored zero corner is composed in the parent's frame, which is
untouched — so the compensation that keeps the world corner where the file drew it needs no second
conversion.

## Consequences

- A piece stands, faces the front view, and is not mirrored: its shelves' thickness lands on `+Z`, its
  depth on `Y`, its width on `X`.
- The mapping is where the file's own datum survives untouched: the owner's cabinet stands below
  `z = 0` because its file puts the origin above the piece (`Y` runs −2 328…−18). That is the
  program's movable origin (`UNITS.ru.md` §3), not the turn, and lifting a piece to the floor is a
  decision nobody has taken.
- The same door already turns a glTF (`ADR 0264`) and for the same reason: a file's units and axes
  are converted once, at the reader, so one model does not mean two sizes depending on who opened it.
  What differs between the two formats is the *rotation*, not the rule — and the glTF turn's own note
  ("its front faces `+Y`") is worth re-checking against `products.md` the next time a supplier's model
  is judged by eye.
- A reader of another program's file now owes two measurements before writing numbers: which axis its
  parts stand on, and which way its own viewer looks. Both were taken here on one cabinet
  (`plan/notes/I3.md`), and a second sample that disagrees is a defect of this decision, not a
  variant to branch on.

## Alternatives

- **Copy the numbers as they stand** (what the first import did): the piece lies on its back and the
  person's first act is to rotate it by hand, which is a wrong answer for a format we claim to read.
- **Turn every placement instead of the roots**: correct only for a flat tree; with parents it turns
  each part against its neighbour.
- **Keep the `x` sign and put the front at `-Y`** (`(x, y, z) → (x, -z, y)`, the glTF turn): also a
  rotation, also stands the piece, and it faces the piece away from the front view — the maker then
  sees a mirrored cabinet and a back where the doors are.
